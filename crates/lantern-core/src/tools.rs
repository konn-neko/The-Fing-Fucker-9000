//! Network tools: ping, traceroute, DNS, port scanning, WHOIS, Wake-on-LAN and speed test.

use crate::discovery::{grab_banner, tcp_open};
use crate::identify::{parse_port_spec, service_for_port};
use crate::model::{
    now_ms, DnsAnswer, DnsResult, PingResult, PortInfo, PortScanResult, SpeedTestResult,
    TracerouteHop, TracerouteResult, WhoisResult,
};
use crate::net_info::{hidden_tokio_command, local_ipv4_interfaces, prefix_from_netmask};
use crate::vendor::normalize_mac;
use futures::stream::{self, StreamExt};
use hickory_resolver::config::{ResolverConfig, ResolverOpts};
use hickory_resolver::proto::rr::RecordType;
use hickory_resolver::TokioAsyncResolver;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::Mutex;
use tokio::time::timeout;

/// Reverse-resolve an IPv4 address to a hostname through the system resolver.
pub async fn reverse_dns(ip: Ipv4Addr) -> Option<String> {
    let resolver = match TokioAsyncResolver::tokio_from_system_conf() {
        Ok(r) => r,
        Err(_) => TokioAsyncResolver::tokio(ResolverConfig::default(), ResolverOpts::default()),
    };
    let lookup = timeout(
        Duration::from_millis(1500),
        resolver.reverse_lookup(IpAddr::V4(ip)),
    )
    .await
    .ok()?
    .ok()?;
    let name = lookup.iter().next()?.to_utf8();
    let name = name.trim_end_matches('.').to_string();
    let ip_text = ip.to_string();
    if name.is_empty() || name == ip_text {
        None
    } else {
        Some(name)
    }
}

pub async fn resolve_host(host: &str) -> Result<IpAddr, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("host is empty".into());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(ip);
    }
    if host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == ':')
    {
        return Err("host must be an IP address or a valid hostname".into());
    }
    let addrs: Vec<SocketAddr> = timeout(
        Duration::from_millis(4000),
        tokio::net::lookup_host((host, 0)),
    )
    .await
    .map_err(|_| format!("DNS lookup timed out for {host}"))?
    .map_err(|e| format!("DNS lookup failed for {host}: {e}"))?
    .collect();
    addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addrs.first())
        .map(|a| a.ip())
        .ok_or_else(|| format!("{host} did not resolve to any address"))
}

fn ping_command(ip: IpAddr, count: u32) -> tokio::process::Command {
    let target = ip.to_string();
    #[cfg(windows)]
    {
        let mut cmd = hidden_tokio_command("ping");
        cmd.args(["-n", &count.to_string(), "-w", "1000", &target]);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = hidden_tokio_command("ping");
        cmd.args(["-c", &count.to_string(), "-W", "1", &target]);
        cmd
    }
}

/// Parse per-reply latency and TTL values from Linux, Android or Windows ping output.
pub fn parse_ping_output(output: &str, count: u32) -> PingResult {
    let mut times: Vec<f64> = Vec::new();
    let mut ttl: Option<u32> = None;
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(t_idx) = lower.find("time=").or_else(|| lower.find("time<")) else {
            continue;
        };
        let after = &lower[t_idx + 5..];
        let after = after.trim_start();
        let num: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(ms) = num.parse::<f64>() {
            // "time<1ms" is a sub-millisecond reply; record it as 1 ms.
            times.push(if lower[t_idx + 4..].starts_with('<') {
                ms.max(0.5)
            } else {
                ms
            });
        }
        if let Some(ttl_idx) = lower.find("ttl=") {
            let digits: String = lower[ttl_idx + 4..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(v) = digits.parse::<u32>() {
                ttl = Some(v);
            }
        }
    }
    let received = times.len() as u32;
    let sent = count.max(1);
    let min_ms = times.iter().cloned().fold(f64::INFINITY, f64::min);
    let max_ms = times.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let avg_ms = if times.is_empty() {
        None
    } else {
        Some(times.iter().sum::<f64>() / times.len() as f64)
    };
    PingResult {
        host: String::new(),
        resolved_ip: None,
        sent,
        received,
        loss_percent: ((sent.saturating_sub(received)) as f64 / sent as f64) * 100.0,
        min_ms: if times.is_empty() { None } else { Some(min_ms) },
        avg_ms,
        max_ms: if times.is_empty() { None } else { Some(max_ms) },
        ttl,
        output: output.to_string(),
    }
}

pub async fn ping(host: &str, count: Option<u32>) -> Result<PingResult, String> {
    let ip = resolve_host(host).await?;
    let count = count.unwrap_or(4).clamp(1, 10);
    let started = Instant::now();
    let fut = ping_command(ip, count).output();
    let out = timeout(Duration::from_secs(3 + count as u64 * 2), fut)
        .await
        .map_err(|_| "ping timed out".to_string())?
        .map_err(|e| format!("could not run ping: {e}"))?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut result = parse_ping_output(&combined, count);
    result.host = host.trim().to_string();
    result.resolved_ip = Some(ip.to_string());
    if result.received == 0 && combined.trim().is_empty() {
        return Err(format!("ping failed with status {}", out.status));
    }
    if result.received == 0 && started.elapsed() > Duration::from_secs(3 + count as u64 * 2) {
        return Err("ping timed out".into());
    }
    Ok(result)
}

fn traceroute_command(host: &str, max_hops: u8, program: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let _ = program;
        let mut cmd = hidden_tokio_command("tracert");
        cmd.args(["-d", "-h", &max_hops.to_string(), "-w", "800", host]);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = hidden_tokio_command(program);
        if program == "tracepath" {
            cmd.args(["-n", "-m", &max_hops.to_string(), host]);
        } else {
            cmd.args([
                "-n",
                "-q",
                "1",
                "-w",
                "1",
                "-m",
                &max_hops.to_string(),
                host,
            ]);
        }
        cmd
    }
}

pub fn parse_traceroute(output: &str, max_hops: u8) -> Vec<TracerouteHop> {
    let mut hops = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(first) = parts.next() else { continue };
        let Ok(hop_num) = first.parse::<u32>() else {
            continue;
        };
        if hop_num == 0 || hop_num > max_hops as u32 {
            continue;
        }
        let rest: Vec<&str> = parts.collect();
        let host = rest.iter().find_map(|tok| {
            let cleaned = tok.trim_matches(|c| c == '(' || c == ')' || c == ',');
            cleaned.parse::<IpAddr>().ok().map(|ip| ip.to_string())
        });
        hops.push(TracerouteHop {
            hop: hop_num,
            host,
            raw: trimmed.to_string(),
        });
    }
    hops
}

pub async fn traceroute(host: &str, max_hops: Option<u8>) -> Result<TracerouteResult, String> {
    let host = host.trim();
    if host.is_empty()
        || host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err("host must be an IP address or hostname".into());
    }
    let max_hops = max_hops.unwrap_or(20).clamp(1, 30);
    let programs: &[&str] = if cfg!(windows) {
        &["tracert"]
    } else {
        &["traceroute", "tracepath"]
    };
    let mut last_err = String::from("no traceroute program found");
    for program in programs {
        let fut = traceroute_command(host, max_hops, program).output();
        match timeout(Duration::from_secs(45), fut).await {
            Ok(Ok(out)) => {
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if out.status.success() || !parse_traceroute(&combined, max_hops).is_empty() {
                    return Ok(TracerouteResult {
                        host: host.to_string(),
                        hops: parse_traceroute(&combined, max_hops),
                        output: combined,
                    });
                }
                last_err = format!("{program} failed: {}", combined.trim());
            }
            Ok(Err(e)) => {
                last_err = format!("could not run {program}: {e}");
            }
            Err(_) => {
                last_err = format!("{program} timed out");
            }
        }
    }
    Err(last_err)
}

fn record_type_from(name: &str) -> Result<RecordType, String> {
    match name.to_ascii_uppercase().as_str() {
        "A" => Ok(RecordType::A),
        "AAAA" => Ok(RecordType::AAAA),
        "MX" => Ok(RecordType::MX),
        "TXT" => Ok(RecordType::TXT),
        "NS" => Ok(RecordType::NS),
        "CNAME" => Ok(RecordType::CNAME),
        other => Err(format!("unsupported record type '{other}'")),
    }
}

fn format_dns_value(rtype: &str, value: String) -> String {
    let mut v = value.trim().to_string();
    if rtype == "TXT" {
        // Hickory formats TXT data as quoted strings; join quoted chunks cleanly.
        if v.starts_with('"') && v.ends_with('"') && v.len() >= 2 {
            v = v[1..v.len() - 1].to_string();
        }
        v = v.replace("\" \"", "");
    }
    v
}

async fn dns_lookup_with(
    resolver: &TokioAsyncResolver,
    name: &str,
    rtype: RecordType,
    label: &str,
) -> Vec<DnsAnswer> {
    let mut out = Vec::new();
    if let Ok(Ok(lookup)) = timeout(Duration::from_millis(6000), resolver.lookup(name, rtype)).await
    {
        for rdata in lookup.iter() {
            out.push(DnsAnswer {
                record_type: label.to_string(),
                value: format_dns_value(label, rdata.to_string()),
                ttl: None,
            });
        }
    }
    out
}

pub async fn dns_lookup(name: &str, record_type: Option<&str>) -> Result<DnsResult, String> {
    let name = name.trim().trim_end_matches('.');
    if name.is_empty()
        || name.len() > 253
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    {
        return Err("name must be a valid DNS name".into());
    }
    let started = Instant::now();
    let resolver = match TokioAsyncResolver::tokio_from_system_conf() {
        Ok(r) => r,
        Err(_) => TokioAsyncResolver::tokio(ResolverConfig::default(), ResolverOpts::default()),
    };
    let requested = record_type.unwrap_or("A").trim().to_ascii_uppercase();
    let mut answers: Vec<DnsAnswer> = Vec::new();
    let label;
    if requested == "ALL" || requested == "ANY" {
        label = "ALL".to_string();
        for (rt, lbl) in [
            (RecordType::A, "A"),
            (RecordType::AAAA, "AAAA"),
            (RecordType::MX, "MX"),
            (RecordType::TXT, "TXT"),
            (RecordType::NS, "NS"),
            (RecordType::CNAME, "CNAME"),
        ] {
            answers.extend(dns_lookup_with(&resolver, name, rt, lbl).await);
        }
        if answers.is_empty() {
            return Err(format!("no DNS records found for {name}"));
        }
    } else {
        let rt = record_type_from(&requested)?;
        label = requested;
        answers = dns_lookup_with(&resolver, name, rt, &label).await;
        if answers.is_empty() {
            return Err(format!("no {label} records found for {name}"));
        }
    }
    Ok(DnsResult {
        name: name.to_string(),
        record_type: label,
        answers,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

fn refine_service(_port: u16, base: &str, banner: Option<&str>) -> String {
    if base != "unknown" {
        return base.to_string();
    }
    let Some(b) = banner else {
        return base.to_string();
    };
    let lower = b.to_ascii_lowercase();
    if lower.starts_with("ssh-") {
        "ssh".into()
    } else if lower.starts_with("http/") {
        "http".into()
    } else if lower.starts_with("220") && lower.contains("smtp") {
        "smtp".into()
    } else if lower.starts_with("220") && lower.contains("ftp") {
        "ftp".into()
    } else if lower.starts_with("rtsp/") {
        "rtsp".into()
    } else {
        base.to_string()
    }
}

/// Scan a single host's TCP ports with bounded concurrency and optional banners.
pub async fn scan_ports_on_host(
    ip: IpAddr,
    ports: &[u16],
    timeout_ms: u64,
    concurrency: usize,
    grab_banners: bool,
    banner_timeout_ms: u64,
) -> Vec<PortInfo> {
    let results: Arc<Mutex<Vec<PortInfo>>> = Arc::new(Mutex::new(Vec::new()));
    let conc = concurrency.clamp(1, 1024);
    stream::iter(ports.iter().copied())
        .for_each_concurrent(conc, |port| {
            let results = results.clone();
            async move {
                if !tcp_open(ip, port, timeout_ms).await {
                    return;
                }
                let banner = if grab_banners {
                    grab_banner(ip, port, banner_timeout_ms).await
                } else {
                    None
                };
                let base = service_for_port(port);
                let service = refine_service(port, base, banner.as_deref());
                results.lock().await.push(PortInfo {
                    port,
                    protocol: "tcp".into(),
                    service,
                    banner,
                });
            }
        })
        .await;
    let mut list = results.lock().await.clone();
    list.sort_by_key(|p| p.port);
    list
}

pub async fn port_scan(
    host: &str,
    ports_spec: Option<&str>,
    timeout_ms: Option<u64>,
    concurrency: Option<usize>,
) -> Result<PortScanResult, String> {
    let ip = resolve_host(host).await?;
    let spec = ports_spec.unwrap_or("top:100");
    let ports = parse_port_spec(spec)?;
    if ports.is_empty() {
        return Err("no ports to scan".into());
    }
    let timeout_ms = timeout_ms.unwrap_or(500).clamp(100, 5000);
    let concurrency = concurrency.unwrap_or(256).clamp(4, 1024);
    let started = Instant::now();
    let found = scan_ports_on_host(
        ip,
        &ports,
        timeout_ms,
        concurrency,
        true,
        timeout_ms.min(500),
    )
    .await;
    Ok(PortScanResult {
        host: host.trim().to_string(),
        resolved_ip: Some(ip.to_string()),
        scanned: ports.len(),
        duration_ms: started.elapsed().as_millis() as u64,
        ports: found,
    })
}

async fn whois_query(server: &str, query: &str) -> Result<String, String> {
    if !server
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || server.is_empty()
    {
        return Err("invalid WHOIS server".into());
    }
    let fut = async {
        let mut stream = TcpStream::connect((server, 43))
            .await
            .map_err(|e| format!("cannot connect to {server}:43: {e}"))?;
        stream
            .write_all(format!("{query}\r\n").as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if data.len() > 160 * 1024 {
                break;
            }
        }
        Ok::<String, String>(String::from_utf8_lossy(&data).to_string())
    };
    timeout(Duration::from_secs(12), fut)
        .await
        .map_err(|_| format!("WHOIS query to {server} timed out"))?
}

/// Query the IANA WHOIS service and follow its referral.
pub async fn whois(query: &str) -> Result<WhoisResult, String> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty()
        || query.len() > 253
        || !query
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err("query must be a domain name or IP address".into());
    }
    let first = whois_query("whois.iana.org", &query).await?;
    let mut referral: Option<String> = None;
    for line in first.lines() {
        let lower = line.to_ascii_lowercase();
        for key in ["refer:", "whois:"] {
            if let Some(rest) = lower.strip_prefix(key) {
                let server = rest
                    .trim()
                    .trim_start_matches("whois://")
                    .trim_end_matches('/')
                    .to_string();
                if !server.is_empty() && server != "whois.iana.org" {
                    referral = Some(server);
                }
            }
        }
    }
    match referral {
        Some(server) => {
            let output = whois_query(&server, &query).await?;
            Ok(WhoisResult {
                query,
                server,
                output,
            })
        }
        None => Ok(WhoisResult {
            query,
            server: "whois.iana.org".into(),
            output: first,
        }),
    }
}

pub fn wol_packet(mac: &str) -> Result<[u8; 102], String> {
    let mac = normalize_mac(mac).ok_or_else(|| "invalid MAC address".to_string())?;
    let hex: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let mut bytes = [0u8; 6];
    for i in 0..6 {
        bytes[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    let mut packet = [0u8; 102];
    for b in &mut packet[..6] {
        *b = 0xFF;
    }
    for i in 0..16 {
        packet[6 + i * 6..6 + (i + 1) * 6].copy_from_slice(&bytes);
    }
    Ok(packet)
}

/// Send a Wake-on-LAN magic packet to the general and local subnet broadcast addresses.
pub async fn wake_on_lan(mac: &str, broadcast: Option<&str>) -> Result<Vec<String>, String> {
    let packet = wol_packet(mac)?;
    let mut targets: Vec<Ipv4Addr> = Vec::new();
    if let Some(b) = broadcast.map(str::trim).filter(|b| !b.is_empty()) {
        let ip: Ipv4Addr = b
            .parse()
            .map_err(|_| "broadcast must be an IPv4 address".to_string())?;
        targets.push(ip);
    } else {
        targets.push(Ipv4Addr::BROADCAST);
        for iface in local_ipv4_interfaces() {
            if iface.is_loopback || iface.ip.is_link_local() {
                continue;
            }
            let prefix = prefix_from_netmask(iface.netmask);
            if prefix == 0 || prefix >= 31 {
                continue;
            }
            let ip_u32 = u32::from(iface.ip);
            let mask_u32 = u32::from(iface.netmask);
            let bcast = Ipv4Addr::from(ip_u32 | !mask_u32);
            if !targets.contains(&bcast) {
                targets.push(bcast);
            }
        }
    }
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    let mut sent = Vec::new();
    for ip in targets {
        for port in [9u16, 7u16] {
            if sock
                .send_to(&packet, SocketAddr::from((ip, port)))
                .await
                .is_ok()
            {
                let label = format!("{ip}:{port}");
                if !sent.contains(&label) {
                    sent.push(label);
                }
            }
        }
    }
    if sent.is_empty() {
        return Err("could not send the magic packet (broadcast may be blocked)".into());
    }
    Ok(sent)
}

#[cfg(test)]
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Measure latency, download and upload throughput against Cloudflare's speed endpoints.
pub async fn speedtest(duration_secs: Option<u64>) -> Result<SpeedTestResult, String> {
    let secs = duration_secs.unwrap_or(5).clamp(3, 12);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(6))
        .user_agent(format!("Lantern/{}", crate::model::APP_VERSION))
        .build()
        .map_err(|e| e.to_string())?;
    let base = "https://speed.cloudflare.com";

    // Warm-up (also completes the TLS handshake).
    let warm = client
        .get(format!("{base}/__down?bytes=0"))
        .send()
        .await
        .map_err(|e| format!("speed test endpoint is unreachable: {e}"))?;
    let _ = warm.bytes().await;

    let mut latencies: Vec<f64> = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let resp = client
            .get(format!("{base}/__down?bytes=0"))
            .send()
            .await
            .map_err(|e| format!("latency probe failed: {e}"))?;
        let _ = resp.bytes().await;
        latencies.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let ping_ms = latencies.iter().sum::<f64>() / latencies.len() as f64;
    let jitter_ms = if latencies.len() > 1 {
        latencies
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .sum::<f64>()
            / (latencies.len() - 1) as f64
    } else {
        0.0
    };

    // Download phase
    let dl_started = Instant::now();
    let dl_deadline = dl_started + Duration::from_secs(secs);
    let mut dl_bytes: u64 = 0;
    let max_dl: u64 = 200_000_000;
    while Instant::now() < dl_deadline && dl_bytes < max_dl {
        let mut resp = client
            .get(format!("{base}/__down?bytes=20000000"))
            .send()
            .await
            .map_err(|e| format!("download test failed: {e}"))?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("download stream failed: {e}"))?
        {
            dl_bytes += chunk.len() as u64;
            if Instant::now() >= dl_deadline || dl_bytes >= max_dl {
                break;
            }
        }
    }
    let dl_elapsed = dl_started.elapsed().as_secs_f64().max(0.001);
    let download_mbps = dl_bytes as f64 * 8.0 / dl_elapsed / 1_000_000.0;

    // Upload phase
    let payload: Vec<u8> = vec![0xA5u8; 4_000_000];
    let ul_started = Instant::now();
    let ul_deadline = ul_started + Duration::from_secs(secs);
    let mut ul_bytes: u64 = 0;
    let max_ul: u64 = 100_000_000;
    while Instant::now() < ul_deadline && ul_bytes < max_ul {
        let resp = client
            .post(format!("{base}/__up"))
            .header("Content-Type", "application/octet-stream")
            .body(payload.clone())
            .send()
            .await
            .map_err(|e| format!("upload test failed: {e}"))?;
        let status = resp.status();
        let _ = resp.bytes().await;
        if !status.is_success() {
            return Err(format!(
                "upload test was rejected with HTTP {}",
                status.as_u16()
            ));
        }
        ul_bytes += payload.len() as u64;
    }
    let ul_elapsed = ul_started.elapsed().as_secs_f64().max(0.001);
    let upload_mbps = ul_bytes as f64 * 8.0 / ul_elapsed / 1_000_000.0;

    Ok(SpeedTestResult {
        id: uuid::Uuid::new_v4().to_string(),
        created_at: now_ms(),
        download_mbps,
        upload_mbps,
        ping_ms,
        jitter_ms,
        bytes_downloaded: dl_bytes,
        bytes_uploaded: ul_bytes,
        download_duration_ms: (dl_elapsed * 1000.0) as u64,
        upload_duration_ms: (ul_elapsed * 1000.0) as u64,
        server: "Cloudflare (speed.cloudflare.com)".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_ping() {
        let out = "64 bytes from 192.168.1.1: icmp_seq=1 ttl=64 time=0.412 ms\n64 bytes from 192.168.1.1: icmp_seq=2 ttl=64 time=1.204 ms\n\n2 packets transmitted, 2 received, 0% packet loss";
        let r = parse_ping_output(out, 2);
        assert_eq!(r.received, 2);
        assert_eq!(r.ttl, Some(64));
        assert!((r.min_ms.unwrap() - 0.412).abs() < 0.001);
        assert!((r.max_ms.unwrap() - 1.204).abs() < 0.001);
        assert!((r.avg_ms.unwrap() - 0.808).abs() < 0.001);
    }

    #[test]
    fn parses_windows_ping() {
        let out = "Reply from 192.168.1.1: bytes=32 time<1ms TTL=128\r\nReply from 192.168.1.1: bytes=32 time=12ms TTL=128\r\n";
        let r = parse_ping_output(out, 2);
        assert_eq!(r.received, 2);
        assert_eq!(r.ttl, Some(128));
        assert!(r.min_ms.unwrap() > 0.0 && r.max_ms.unwrap() == 12.0);
    }

    #[test]
    fn parses_traceroute_lines() {
        let out = "traceroute to example.com (93.184.216.34), 20 hops max\n 1  192.168.1.1  0.512 ms\n 2  * * *\n 3  93.184.216.34  12.1 ms\n";
        let hops = parse_traceroute(out, 20);
        assert_eq!(hops.len(), 3);
        assert_eq!(hops[0].host.as_deref(), Some("192.168.1.1"));
        assert_eq!(hops[1].host, None);
        assert_eq!(hops[2].hop, 3);
    }

    #[test]
    fn builds_wol_packet() {
        let p = wol_packet("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(&p[..6], &[0xFF; 6]);
        assert_eq!(&p[6..12], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert_eq!(&p[96..102], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert!(wol_packet("nope").is_err());
    }

    #[test]
    fn percentile_works() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(percentile(&v, 0.5), 3.0);
        assert_eq!(percentile(&v, 1.0), 5.0);
    }
}
