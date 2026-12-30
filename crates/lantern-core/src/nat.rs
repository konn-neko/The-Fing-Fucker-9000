//! NAT port mapping via UPnP IGD and NAT-PMP. Used for optional direct access
//! to a self-hosted agent behind a home router.

use crate::discovery::{local_http_client, ssdp_discover, xml_tag, SsdpDevice};
use crate::model::PortMappingResult;
use crate::net_info::{default_gateway, local_ip_for, local_ipv4_interfaces};
use crate::stun::stun_binding;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::timeout;

fn normalize_proto(protocol: &str) -> &'static str {
    if protocol.eq_ignore_ascii_case("udp") {
        "UDP"
    } else {
        "TCP"
    }
}

fn soap_envelope(service_type: &str, action: &str, args: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service_type}\">{args}</u:{action}></s:Body></s:Envelope>"
    )
}

fn find_service(xml: &str) -> Option<(String, String)> {
    let lower = xml.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("<service>") {
        let start = search_from + rel + "<service>".len();
        let Some(end_rel) = lower[start..].find("</service>") else {
            break;
        };
        let block = &xml[start..start + end_rel];
        let st = xml_tag(block, "serviceType");
        let control = xml_tag(block, "controlURL");
        if let Some(st) = st {
            if st.contains("WANIPConnection") || st.contains("WANPPPConnection") {
                if let Some(control) = control {
                    return Some((st, control));
                }
            }
        }
        search_from = start + end_rel;
    }
    // Some gateways omit the <service> wrapper or use namespace prefixes.
    // Fall back to the first WAN control URL in the document.
    if let Some(idx) = lower.find("wanipconnection") {
        let tail = &xml[idx..];
        if let Some(control) = xml_tag(tail, "controlURL") {
            let st = xml_tag(tail, "serviceType")
                .unwrap_or_else(|| "urn:schemas-upnp-org:service:WANIPConnection:1".to_string());
            return Some((st, control));
        }
    }
    None
}

fn is_igd_candidate(dev: &SsdpDevice) -> bool {
    let hay = format!(
        "{} {} {} {} {}",
        dev.st.as_deref().unwrap_or(""),
        dev.usn.as_deref().unwrap_or(""),
        dev.device_type.as_deref().unwrap_or(""),
        dev.location.as_deref().unwrap_or(""),
        dev.friendly_name.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    hay.contains("internetgatewaydevice")
        || hay.contains("wanipconnection")
        || hay.contains("wanpppconnection")
        || hay.contains("wan device")
}

async fn upnp_add_mapping(
    internal_ip: Ipv4Addr,
    port: u16,
    proto: &str,
    lifetime: u32,
) -> Result<(u16, Option<String>), String> {
    let devices = ssdp_discover(2200).await;
    let candidates: Vec<SsdpDevice> = devices.into_iter().filter(is_igd_candidate).collect();
    if candidates.is_empty() {
        return Err("no UPnP Internet Gateway Device answered SSDP".into());
    }
    let client = local_http_client(2500);
    let mut last_err = String::from("no usable UPnP gateway");
    for dev in candidates.into_iter().take(4) {
        let Some(location) = dev.location.clone() else {
            continue;
        };
        let Ok(resp) = client.get(&location).send().await else {
            last_err = format!("could not fetch UPnP description from {location}");
            continue;
        };
        let xml = match resp.text().await {
            Ok(x) => x,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        let Some((service_type, control_url)) = find_service(&xml) else {
            last_err = "gateway description has no WANIPConnection/WANPPPConnection service".into();
            continue;
        };
        let base = xml_tag(&xml, "URLBase").unwrap_or_else(|| location.clone());
        let base_url = reqwest::Url::parse(&base)
            .or_else(|_| reqwest::Url::parse(&location))
            .map_err(|e| e.to_string())?;
        let control = base_url
            .join(control_url.trim())
            .map_err(|e| format!("invalid control URL: {e}"))?;

        let args = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>{proto}</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{internal_ip}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>Lantern Agent</NewPortMappingDescription><NewLeaseDuration>{lifetime}</NewLeaseDuration>"
        );
        let body = soap_envelope(&service_type, "AddPortMapping", &args);
        let resp = client
            .post(control.as_str())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", format!("\"{service_type}#AddPortMapping\""))
            .body(body)
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("UPnP AddPortMapping failed: {e}");
                continue;
            }
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let code = xml_tag(&text, "errorCode").unwrap_or_else(|| status.as_u16().to_string());
            let desc = xml_tag(&text, "errorDescription").unwrap_or_default();
            last_err = format!("UPnP gateway rejected the mapping (error {code} {desc})");
            continue;
        }
        if text.to_ascii_lowercase().contains("upnperror") {
            let code = xml_tag(&text, "errorCode").unwrap_or_else(|| "unknown".into());
            let desc = xml_tag(&text, "errorDescription").unwrap_or_default();
            last_err = format!("UPnP gateway error {code} {desc}");
            continue;
        }
        // Ask the gateway for its external IP (best effort).
        let ext_body = soap_envelope(&service_type, "GetExternalIPAddress", "");
        let mut external_ip = None;
        if let Ok(r) = client
            .post(control.as_str())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header(
                "SOAPAction",
                format!("\"{service_type}#GetExternalIPAddress\""),
            )
            .body(ext_body)
            .send()
            .await
        {
            if let Ok(t) = r.text().await {
                if let Some(ip) = xml_tag(&t, "NewExternalIPAddress") {
                    if ip.parse::<IpAddr>().is_ok() {
                        external_ip = Some(ip);
                    }
                }
            }
        }
        return Ok((port, external_ip));
    }
    Err(last_err)
}

fn natpmp_error(code: u16) -> &'static str {
    match code {
        1 => "unsupported version",
        2 => "not authorized (port mapping disabled on router)",
        3 => "network failure",
        4 => "out of resources",
        5 => "unsupported opcode",
        _ => "unknown error",
    }
}

async fn natpmp_add_mapping(
    gateway: Ipv4Addr,
    port: u16,
    proto: &str,
    lifetime: u32,
) -> Result<(u16, Option<String>), String> {
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;
    sock.connect(SocketAddr::from((gateway, 5351)))
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 64];
    // 1. External address request: version 0, opcode 0.
    sock.send(&[0u8, 0u8]).await.map_err(|e| e.to_string())?;
    let n = timeout(Duration::from_millis(900), sock.recv(&mut buf))
        .await
        .map_err(|_| "NAT-PMP gateway did not answer on UDP 5351".to_string())?
        .map_err(|e| e.to_string())?;
    if n < 8 || buf[0] != 0 || buf[1] != 128 {
        return Err("NAT-PMP gateway returned an invalid external-address response".into());
    }
    let result = u16::from_be_bytes([buf[2], buf[3]]);
    if result != 0 {
        return Err(format!("NAT-PMP error: {}", natpmp_error(result)));
    }
    let external_ip = if n >= 12 {
        Some(Ipv4Addr::new(buf[8], buf[9], buf[10], buf[11]).to_string())
    } else {
        None
    };

    // 2. TCP/UDP port mapping request.
    let op: u8 = if proto.eq_ignore_ascii_case("udp") {
        2
    } else {
        1
    };
    let mut req = [0u8; 12];
    req[0] = 0;
    req[1] = op;
    req[2..4].copy_from_slice(&0u16.to_be_bytes());
    req[4..6].copy_from_slice(&port.to_be_bytes());
    req[6..8].copy_from_slice(&port.to_be_bytes());
    req[8..12].copy_from_slice(&lifetime.to_be_bytes());
    sock.send(&req).await.map_err(|e| e.to_string())?;
    let n = timeout(Duration::from_millis(1200), sock.recv(&mut buf))
        .await
        .map_err(|_| "NAT-PMP mapping request timed out".to_string())?
        .map_err(|e| e.to_string())?;
    if n < 16 || buf[0] != 0 || buf[1] != 128 + op {
        return Err("NAT-PMP gateway returned an invalid mapping response".into());
    }
    let result = u16::from_be_bytes([buf[2], buf[3]]);
    if result != 0 {
        return Err(format!("NAT-PMP error: {}", natpmp_error(result)));
    }
    let mapped_port = u16::from_be_bytes([buf[10], buf[11]]);
    Ok((mapped_port, external_ip))
}

/// Create a port mapping on the default gateway. Tries UPnP first, then NAT-PMP.
pub async fn map_port(
    port: u16,
    protocol: &str,
    lifetime_secs: u32,
    method: &str,
) -> PortMappingResult {
    let proto = normalize_proto(protocol);
    let lifetime = lifetime_secs.clamp(60, 604_800);
    let method = method.to_ascii_lowercase();
    let (gateway, _iface) = default_gateway();
    let internal_ip = gateway
        .and_then(|gw| match local_ip_for(IpAddr::V4(gw)) {
            Some(IpAddr::V4(ip)) => Some(ip),
            _ => None,
        })
        .or_else(|| {
            local_ipv4_interfaces()
                .into_iter()
                .find(|i| !i.is_loopback && i.ip.is_private())
                .map(|i| i.ip)
        });

    let mut errors: Vec<String> = Vec::new();
    let mut result: Option<(String, u16, Option<String>)> = None;

    if method != "natpmp" {
        match upnp_add_mapping(
            internal_ip.unwrap_or(Ipv4Addr::UNSPECIFIED),
            port,
            proto,
            lifetime,
        )
        .await
        {
            Ok((ext_port, ext_ip)) => result = Some(("upnp".into(), ext_port, ext_ip)),
            Err(e) => errors.push(format!("UPnP: {e}")),
        }
    }
    if result.is_none() && method != "upnp" {
        match gateway {
            Some(gw) => match natpmp_add_mapping(gw, port, proto, lifetime).await {
                Ok((ext_port, ext_ip)) => result = Some(("natpmp".into(), ext_port, ext_ip)),
                Err(e) => errors.push(format!("NAT-PMP: {e}")),
            },
            None => errors.push("NAT-PMP: no default IPv4 gateway found".into()),
        }
    }

    match result {
        Some((used, ext_port, ext_ip)) => {
            let mut external_ip = ext_ip.filter(|ip| !ip.starts_with("0."));
            if external_ip.is_none() {
                if let Ok(binding) = stun_binding("stun.l.google.com:19302", 1500).await {
                    external_ip = Some(binding.mapped.ip().to_string());
                }
            }
            let url = if proto == "TCP" {
                external_ip.as_ref().map(|ip| {
                    format!(
                        "http://{}:{}/",
                        if ip.contains(':') {
                            format!("[{ip}]")
                        } else {
                            ip.clone()
                        },
                        ext_port
                    )
                })
            } else {
                None
            };
            PortMappingResult {
                ok: true,
                method: used.clone(),
                protocol: proto.to_lowercase(),
                internal_port: port,
                external_port: Some(ext_port),
                external_ip: external_ip.clone(),
                lifetime_secs: lifetime,
                message: format!(
                    "Port {port}/{proto} is mapped to {}{} via {}. The mapping expires after {} seconds unless renewed. The agent must listen on 0.0.0.0 for LAN access.",
                    external_ip.clone().unwrap_or_else(|| "the router's public IP".into()),
                    ext_port,
                    used.to_uppercase(),
                    lifetime
                ),
                url,
            }
        }
        None => PortMappingResult {
            ok: false,
            method: "none".into(),
            protocol: proto.to_lowercase(),
            internal_port: port,
            external_port: None,
            external_ip: None,
            lifetime_secs: lifetime,
            message: format!(
                "No port mapping was created. {}{}",
                errors.join("; "),
                if errors.is_empty() { "" } else { ". " }
            )
                + "Use the cloud relay tunnel if your router does not support UPnP or NAT-PMP.",
            url: None,
        },
    }
}
