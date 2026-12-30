//! STUN (RFC 5389) client and NAT mapping behaviour probe.
//!
//! Lantern compares the public mapping returned by several independent STUN
//! servers. Equal mappings indicate endpoint-independent mapping, while
//! changing ports indicate endpoint-dependent (symmetric-style) NAT.

use crate::model::{now_ms, NetworkInfo, StunReport, StunServerResult};
use futures::future::join_all;
use rand::RngCore;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::time::timeout;

const MAGIC_COOKIE: u32 = 0x2112_A442;

pub fn default_servers() -> Vec<String> {
    vec![
        "stun.l.google.com:19302".to_string(),
        "stun.cloudflare.com:3478".to_string(),
        "stun1.l.google.com:19302".to_string(),
    ]
}

#[derive(Clone, Debug)]
pub struct StunBinding {
    pub mapped: SocketAddr,
    pub local: SocketAddr,
    pub response_from: SocketAddr,
    pub other_address: Option<SocketAddr>,
    pub rtt_ms: u64,
}

pub fn binding_request(txid: &[u8; 12]) -> [u8; 20] {
    let mut p = [0u8; 20];
    p[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    p[2..4].copy_from_slice(&0u16.to_be_bytes());
    p[4..8].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
    p[8..20].copy_from_slice(txid);
    p
}

fn decode_address(value: &[u8], txid: &[u8; 12], xor: bool) -> Option<SocketAddr> {
    if value.len() < 4 {
        return None;
    }
    let family = value[1];
    let raw_port = u16::from_be_bytes([value[2], value[3]]);
    let port = if xor { raw_port ^ 0x2112 } else { raw_port };
    match family {
        0x01 => {
            if value.len() < 8 {
                return None;
            }
            let mut octets = [value[4], value[5], value[6], value[7]];
            if xor {
                let mask = MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= mask[i];
                }
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(octets)), port))
        }
        0x02 => {
            if value.len() < 20 {
                return None;
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&value[4..20]);
            if xor {
                let mut mask = [0u8; 16];
                mask[0..4].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
                mask[4..16].copy_from_slice(txid);
                for i in 0..16 {
                    octets[i] ^= mask[i];
                }
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct ParsedStun {
    pub mapped: Option<SocketAddr>,
    pub xor_mapped: Option<SocketAddr>,
    pub other_address: Option<SocketAddr>,
}

pub fn parse_binding_response(packet: &[u8], txid: &[u8; 12]) -> Option<ParsedStun> {
    if packet.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
    if msg_type != 0x0101 {
        return None;
    }
    let length = u16::from_be_bytes([packet[2], packet[3]]) as usize;
    if packet[4..8] != MAGIC_COOKIE.to_be_bytes() || &packet[8..20] != txid {
        return None;
    }
    let end = (20 + length).min(packet.len());
    let mut pos = 20usize;
    let mut out = ParsedStun::default();
    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let attr_len = u16::from_be_bytes([packet[pos + 2], packet[pos + 3]]) as usize;
        let value_start = pos + 4;
        let value_end = value_start.saturating_add(attr_len);
        if value_end > end {
            break;
        }
        let value = &packet[value_start..value_end];
        match attr_type {
            0x0020 => out.xor_mapped = decode_address(value, txid, true),
            0x0001 => out.mapped = decode_address(value, txid, false),
            0x802C | 0x0005 => out.other_address = decode_address(value, txid, false),
            _ => {}
        }
        let padded = (attr_len + 3) & !3;
        pos = value_start.saturating_add(padded);
    }
    if out.xor_mapped.is_some() || out.mapped.is_some() {
        Some(out)
    } else {
        None
    }
}

/// Send one Binding Request to a STUN server and return the reflexive address.
pub async fn stun_binding(server: &str, timeout_ms: u64) -> Result<StunBinding, String> {
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host(server)
        .await
        .map_err(|e| format!("DNS lookup failed for {server}: {e}"))?
        .collect();
    if resolved.is_empty() {
        return Err(format!("{server} did not resolve"));
    }
    // Prefer IPv4 servers; most public STUN endpoints are dual-stack.
    let target = resolved
        .iter()
        .find(|a| a.is_ipv4())
        .copied()
        .unwrap_or(resolved[0]);
    let bind_addr: SocketAddr = if target.is_ipv4() {
        SocketAddr::from(([0, 0, 0, 0], 0))
    } else {
        SocketAddr::from(([0u16; 8], 0))
    };
    let sock = UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| e.to_string())?;
    sock.connect(target).await.map_err(|e| e.to_string())?;
    let local = sock.local_addr().map_err(|e| e.to_string())?;
    let mut txid = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut txid);
    let request = binding_request(&txid);
    let started = Instant::now();
    sock.send(&request).await.map_err(|e| e.to_string())?;
    let wait = Duration::from_millis(timeout_ms.clamp(150, 5000));
    let deadline = started + wait;
    let mut buf = vec![0u8; 1500];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| "STUN request timed out".to_string())?;
        let (n, from) = timeout(remaining, sock.recv_from(&mut buf))
            .await
            .map_err(|_| "STUN request timed out".to_string())?
            .map_err(|e| e.to_string())?;
        if let Some(parsed) = parse_binding_response(&buf[..n], &txid) {
            let mapped = parsed
                .xor_mapped
                .or(parsed.mapped)
                .ok_or_else(|| "STUN response had no mapped address".to_string())?;
            return Ok(StunBinding {
                mapped,
                local,
                response_from: from,
                other_address: parsed.other_address,
                rtt_ms: started.elapsed().as_millis() as u64,
            });
        }
    }
}

/// Probe every server concurrently and classify NAT mapping behaviour.
pub async fn stun_report(servers: &[String], timeout_ms: u64) -> StunReport {
    let servers: Vec<String> = if servers.is_empty() {
        default_servers()
    } else {
        servers.to_vec()
    };
    let jobs = servers.iter().map(|s| {
        let server = s.clone();
        async move {
            let started = Instant::now();
            match stun_binding(&server, timeout_ms).await {
                Ok(b) => StunServerResult {
                    server,
                    mapped_address: Some(b.mapped.to_string()),
                    local_address: Some(b.local.to_string()),
                    response_from: Some(b.response_from.to_string()),
                    rtt_ms: Some(started.elapsed().as_millis() as u64),
                    error: None,
                },
                Err(e) => StunServerResult {
                    server,
                    mapped_address: None,
                    local_address: None,
                    response_from: None,
                    rtt_ms: None,
                    error: Some(e),
                },
            }
        }
    });
    let results: Vec<StunServerResult> = join_all(jobs).await;
    build_report(results)
}

fn build_report(results: Vec<StunServerResult>) -> StunReport {
    let successes: Vec<(SocketAddr, SocketAddr)> = results
        .iter()
        .filter_map(|r| {
            let mapped: SocketAddr = r.mapped_address.as_deref()?.parse().ok()?;
            let local: SocketAddr = r
                .local_address
                .as_deref()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0)));
            Some((mapped, local))
        })
        .collect();

    let mapped_address = successes.first().map(|(m, _)| m.to_string());
    let local_address = successes.first().map(|(_, l)| l.to_string());
    let public_ip = successes.first().map(|(m, _)| m.ip().to_string());

    if successes.is_empty() {
        return StunReport {
            tested_at: now_ms(),
            mapped_address: None,
            local_address: None,
            public_ip: None,
            nat_type: "udp_blocked".into(),
            consistent_mapping: false,
            note: "No STUN server answered. UDP may be blocked, the host may be offline, or the STUN servers are unreachable.".into(),
            servers: results,
        };
    }

    let first = successes[0].0;
    let first_local = successes[0].1;
    let same_ip = successes.iter().all(|(m, _)| m.ip() == first.ip());
    let same_port = successes.iter().all(|(m, _)| m.port() == first.port());
    let mapped_is_local = first.ip() == first_local.ip() && !first_local.ip().is_unspecified();

    let (nat_type, consistent_mapping, note) = if mapped_is_local {
        (
            "open_internet",
            true,
            "The mapped address equals the local address. This host is reachable without NAT on this path.".to_string(),
        )
    } else if successes.len() >= 2 && same_ip && same_port {
        (
            "cone_like",
            true,
            "Every STUN server returned the same public mapping. This indicates endpoint-independent mapping (full-cone or restricted-cone family). Filtering behaviour requires an RFC 5780 server and was not tested.".to_string(),
        )
    } else if successes.len() >= 2 && same_ip && !same_port {
        (
            "symmetric_like",
            false,
            "Different destinations produced different public ports. This is typical of symmetric (endpoint-dependent) NAT. The cloud relay tunnel still works because the agent only makes outbound connections.".to_string(),
        )
    } else if successes.len() == 1 {
        (
            "unknown",
            false,
            "Only one STUN server answered, so mapping behaviour could not be compared."
                .to_string(),
        )
    } else {
        (
            "unknown",
            false,
            "STUN servers reported different public IP addresses. The host may use multiple internet paths.".to_string(),
        )
    };

    StunReport {
        tested_at: now_ms(),
        mapped_address,
        local_address,
        public_ip,
        nat_type: nat_type.into(),
        consistent_mapping,
        note,
        servers: results,
    }
}

async fn public_ip_http() -> Option<(String, String)> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(2500))
        .connect_timeout(Duration::from_millis(1500))
        .user_agent(format!("Lantern/{}", crate::model::APP_VERSION))
        .build()
        .ok()?;
    if let Ok(resp) = client.get("https://api.ipify.org?format=json").send().await {
        if let Ok(v) = resp.json::<serde_json::Value>().await {
            if let Some(ip) = v.get("ip").and_then(|x| x.as_str()) {
                if ip.parse::<IpAddr>().is_ok() {
                    return Some((ip.to_string(), "https://api.ipify.org".into()));
                }
            }
        }
    }
    if let Ok(resp) = client.get("https://ifconfig.me/ip").send().await {
        if let Ok(text) = resp.text().await {
            let ip = text.trim();
            if ip.parse::<IpAddr>().is_ok() {
                return Some((ip.to_string(), "https://ifconfig.me".into()));
            }
        }
    }
    None
}

/// Local network facts plus public IP via STUN (HTTP fallback).
pub async fn collect_network_info(include_public: bool) -> (NetworkInfo, Option<StunReport>) {
    let mut info = crate::net_info::collect_local_network_info();
    if !include_public {
        return (info, None);
    }
    let report = stun_report(&default_servers(), 1500).await;
    if let Some(ip) = &report.public_ip {
        info.public_ip = Some(ip.clone());
        info.public_ip_source = Some("STUN".into());
    } else if let Some((ip, src)) = public_ip_http().await {
        info.public_ip = Some(ip);
        info.public_ip_source = Some(src);
    }
    (info, Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xor_mapped_ipv4_response() {
        let txid = [7u8; 12];
        let mut p = Vec::new();
        p.extend_from_slice(&0x0101u16.to_be_bytes());
        p.extend_from_slice(&12u16.to_be_bytes()); // attribute length 12
        p.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        p.extend_from_slice(&txid);
        p.extend_from_slice(&0x0020u16.to_be_bytes());
        p.extend_from_slice(&8u16.to_be_bytes());
        p.push(0);
        p.push(1);
        // port 54321 ^ 0x2112
        let port: u16 = 54321 ^ 0x2112;
        p.extend_from_slice(&port.to_be_bytes());
        // 203.0.113.7 XOR magic cookie
        let ip = u32::from(Ipv4Addr::new(203, 0, 113, 7)) ^ MAGIC_COOKIE;
        p.extend_from_slice(&ip.to_be_bytes());
        let parsed = parse_binding_response(&p, &txid).expect("valid response");
        assert_eq!(parsed.xor_mapped.unwrap().to_string(), "203.0.113.7:54321");
    }

    #[test]
    fn rejects_wrong_transaction() {
        let txid = [1u8; 12];
        let p = binding_request(&txid);
        assert!(parse_binding_response(&p, &txid).is_none());
        let mut other = [2u8; 12];
        assert_ne!(txid, other);
        other[0] = 2;
        assert!(parse_binding_response(&p, &other).is_none());
    }

    #[test]
    fn classifies_symmetric_and_cone_mappings() {
        let mk = |server: &str, mapped: &str| StunServerResult {
            server: server.into(),
            mapped_address: Some(mapped.into()),
            local_address: Some("192.168.1.5:40000".into()),
            response_from: None,
            rtt_ms: Some(10),
            error: None,
        };
        let cone = build_report(vec![
            mk("a", "198.51.100.4:5000"),
            mk("b", "198.51.100.4:5000"),
        ]);
        assert_eq!(cone.nat_type, "cone_like");
        assert!(cone.consistent_mapping);

        let sym = build_report(vec![
            mk("a", "198.51.100.4:5000"),
            mk("b", "198.51.100.4:5001"),
        ]);
        assert_eq!(sym.nat_type, "symmetric_like");
        assert!(!sym.consistent_mapping);

        let open = build_report(vec![mk("a", "192.168.1.5:40000")]);
        assert_eq!(open.nat_type, "open_internet");

        let blocked = build_report(vec![StunServerResult {
            server: "x".into(),
            mapped_address: None,
            local_address: None,
            response_from: None,
            rtt_ms: None,
            error: Some("timeout".into()),
        }]);
        assert_eq!(blocked.nat_type, "udp_blocked");
    }
}
