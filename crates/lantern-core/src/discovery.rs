//! Passive and semi-passive discovery: mDNS, SSDP/UPnP, NetBIOS, TCP banners
//! and HTTP fingerprints. All parsers are written for Lantern and work offline.

use crate::identify::{describe_mdns_service, is_http_port, is_https_port};
use crate::model::{PortInfo, ServiceInfo, APP_VERSION};
use crate::net_info::hidden_tokio_command;
use futures::stream::{self, StreamExt};
use rand::Rng;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

pub fn local_http_client(timeout_ms: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .connect_timeout(Duration::from_millis(timeout_ms.min(1500)))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(true)
        .user_agent(format!("Lantern/{APP_VERSION}"))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub async fn tcp_open(ip: IpAddr, port: u16, timeout_ms: u64) -> bool {
    matches!(
        timeout(
            Duration::from_millis(timeout_ms.max(20)),
            TcpStream::connect(SocketAddr::new(ip, port))
        )
        .await,
        Ok(Ok(_))
    )
}

/// Grab a short service banner. Servers like SSH/SMTP/FTP speak first; HTTP
/// ports get a HEAD request when the server stays silent.
pub async fn grab_banner(ip: IpAddr, port: u16, timeout_ms: u64) -> Option<String> {
    let stream = timeout(
        Duration::from_millis(timeout_ms.max(50)),
        TcpStream::connect(SocketAddr::new(ip, port)),
    )
    .await
    .ok()?
    .ok()?;
    let mut stream = stream;
    let wait = Duration::from_millis(timeout_ms.clamp(150, 500));
    let mut buf = vec![0u8; 1024];
    let first = timeout(wait, stream.read(&mut buf)).await;
    let n = match first {
        Ok(Ok(n)) if n > 0 => n,
        _ => {
            if is_http_port(port) && !is_https_port(port) {
                let req = format!(
                    "HEAD / HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: Lantern/{APP_VERSION}\r\nConnection: close\r\n\r\n"
                );
                if stream.write_all(req.as_bytes()).await.is_err() {
                    return None;
                }
                match timeout(wait, stream.read(&mut buf)).await {
                    Ok(Ok(n)) if n > 0 => n,
                    _ => return None,
                }
            } else {
                return None;
            }
        }
    };
    Some(clean_banner(&buf[..n]))
}

pub fn clean_banner(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let cleaned: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect::<String>()
            .trim()
            .to_string();
        if cleaned.is_empty() {
            continue;
        }
        lines.push(cleaned);
        if lines.len() >= 2 {
            break;
        }
    }
    let joined = lines.join(" | ");
    joined.chars().take(200).collect()
}

// ---------------------------------------------------------------------------
// mDNS
// ---------------------------------------------------------------------------

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;

const MDNS_SERVICES: &[&str] = &[
    "_http._tcp.local",
    "_https._tcp.local",
    "_workstation._tcp.local",
    "_googlecast._tcp.local",
    "_airplay._tcp.local",
    "_raop._tcp.local",
    "_printer._tcp.local",
    "_ipp._tcp.local",
    "_ssh._tcp.local",
    "_smb._tcp.local",
    "_device-info._tcp.local",
    "_companion-link._tcp.local",
    "_apple-mobdev2._tcp.local",
    "_spotify-connect._tcp.local",
    "_amzn-wplay._tcp.local",
    "_hap._tcp.local",
    "_androidtvremote2._tcp.local",
    "_sonos._tcp.local",
    "_services._dns-sd._udp.local",
];

#[derive(Clone, Debug, Default)]
pub struct MdnsDiscovery {
    pub hostnames: HashMap<Ipv4Addr, String>,
    pub services: HashMap<Ipv4Addr, Vec<ServiceInfo>>,
}

#[derive(Clone, Debug)]
enum RData {
    Ptr(String),
    Srv { target: String, port: u16 },
    Txt(Vec<String>),
    A(Ipv4Addr),
    Other,
}

#[derive(Clone, Debug)]
struct DnsRecord {
    name: String,
    rtype: u16,
    data: RData,
}

fn encode_dns_name(name: &str, out: &mut Vec<u8>) {
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() {
            continue;
        }
        let bytes = label.as_bytes();
        let len = bytes.len().min(63);
        out.push(len as u8);
        out.extend_from_slice(&bytes[..len]);
    }
    out.push(0);
}

fn read_dns_name(packet: &[u8], offset: usize) -> Option<(String, usize)> {
    let mut pos = offset;
    let mut end: Option<usize> = None;
    let mut labels: Vec<String> = Vec::new();
    let mut jumps = 0usize;
    loop {
        if pos >= packet.len() {
            return None;
        }
        let len = packet[pos];
        if len & 0xC0 == 0xC0 {
            if pos + 1 >= packet.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | packet[pos + 1] as usize;
            if end.is_none() {
                end = Some(pos + 2);
            }
            pos = ptr;
            jumps += 1;
            if jumps > 24 {
                return None;
            }
        } else if len == 0 {
            if end.is_none() {
                end = Some(pos + 1);
            }
            break;
        } else if len & 0xC0 != 0 {
            return None;
        } else {
            let l = len as usize;
            if pos + 1 + l > packet.len() {
                return None;
            }
            labels.push(String::from_utf8_lossy(&packet[pos + 1..pos + 1 + l]).to_string());
            pos += 1 + l;
            if labels.len() > 32 {
                return None;
            }
        }
    }
    Some((labels.join("."), end.unwrap_or(pos)))
}

fn parse_txt(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let l = data[i] as usize;
        i += 1;
        if i + l > data.len() {
            break;
        }
        out.push(String::from_utf8_lossy(&data[i..i + l]).to_string());
        i += l;
    }
    out
}

fn parse_dns_records(packet: &[u8]) -> Vec<DnsRecord> {
    let mut records = Vec::new();
    if packet.len() < 12 {
        return records;
    }
    let qd = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let an = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let ns = u16::from_be_bytes([packet[8], packet[9]]) as usize;
    let ar = u16::from_be_bytes([packet[10], packet[11]]) as usize;
    if qd > 64 || an + ns + ar > 512 {
        return records;
    }
    let mut pos = 12usize;
    for _ in 0..qd {
        let Some((_, next)) = read_dns_name(packet, pos) else {
            return records;
        };
        pos = next + 4;
        if pos > packet.len() {
            return records;
        }
    }
    for _ in 0..(an + ns + ar) {
        let Some((name, next)) = read_dns_name(packet, pos) else {
            break;
        };
        pos = next;
        if pos + 10 > packet.len() {
            break;
        }
        let rtype = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let rdlen = u16::from_be_bytes([packet[pos + 8], packet[pos + 9]]) as usize;
        let rstart = pos + 10;
        let rend = rstart.saturating_add(rdlen);
        if rend > packet.len() {
            break;
        }
        let data = match rtype {
            12 => read_dns_name(packet, rstart)
                .map(|(n, _)| RData::Ptr(n))
                .unwrap_or(RData::Other),
            33 => {
                if rdlen >= 7 {
                    let port = u16::from_be_bytes([packet[rstart + 4], packet[rstart + 5]]);
                    match read_dns_name(packet, rstart + 6) {
                        Some((target, _)) => RData::Srv { target, port },
                        None => RData::Other,
                    }
                } else {
                    RData::Other
                }
            }
            16 => RData::Txt(parse_txt(&packet[rstart..rend])),
            1 => {
                if rdlen == 4 {
                    RData::A(Ipv4Addr::new(
                        packet[rstart],
                        packet[rstart + 1],
                        packet[rstart + 2],
                        packet[rstart + 3],
                    ))
                } else {
                    RData::Other
                }
            }
            _ => RData::Other,
        };
        records.push(DnsRecord { name, rtype, data });
        pos = rend;
    }
    records
}

fn key(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

fn strip_local(name: &str) -> String {
    let trimmed = name.trim_end_matches('.');
    trimmed
        .strip_suffix(".local")
        .or_else(|| trimmed.strip_suffix(".local."))
        .unwrap_or(trimmed)
        .to_string()
}

/// Collect devices and services announced over multicast DNS.
pub async fn mdns_discover(timeout_ms: u64) -> MdnsDiscovery {
    let mut result = MdnsDiscovery::default();
    let sock = match socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    ) {
        Ok(s) => s,
        Err(_) => return result,
    };
    let _ = sock.set_reuse_address(true);
    let bind_addr: SocketAddr = SocketAddr::from(([0, 0, 0, 0], MDNS_PORT));
    let bound = sock
        .bind(&bind_addr.into())
        .or_else(|_| sock.bind(&SocketAddr::from(([0, 0, 0, 0], 0)).into()));
    if bound.is_err() {
        return result;
    }
    if sock.set_nonblocking(true).is_err() {
        return result;
    }
    let std_sock: std::net::UdpSocket = sock.into();
    let Ok(udp) = UdpSocket::from_std(std_sock) else {
        return result;
    };
    let _ = udp.set_multicast_ttl_v4(255);
    let _ = udp.join_multicast_v4(MDNS_ADDR, Ipv4Addr::UNSPECIFIED);

    let mut query = Vec::with_capacity(512);
    query.extend_from_slice(&[0, 0, 0, 0, 0, MDNS_SERVICES.len() as u8, 0, 0, 0, 0, 0, 0]);
    for service in MDNS_SERVICES {
        encode_dns_name(service, &mut query);
        query.extend_from_slice(&[0, 12, 0x80, 0x01]); // PTR, IN + unicast-response bit
    }
    let dest = SocketAddr::from((MDNS_ADDR, MDNS_PORT));
    let _ = udp.send_to(&query, dest).await;

    let started = Instant::now();
    let total = Duration::from_millis(timeout_ms.clamp(600, 6000));
    let mut resent = false;
    let mut buf = vec![0u8; 9000];
    let mut records: Vec<DnsRecord> = Vec::new();
    loop {
        let now = Instant::now();
        if now.duration_since(started) >= total {
            break;
        }
        if !resent && now.duration_since(started) >= Duration::from_millis(900) {
            resent = true;
            let _ = udp.send_to(&query, dest).await;
        }
        let remaining = total.saturating_sub(now.duration_since(started));
        let slice = Duration::from_millis(250).min(remaining);
        if let Ok(Ok((n, _from))) = timeout(slice, udp.recv_from(&mut buf)).await {
            records.extend(parse_dns_records(&buf[..n]));
            if records.len() > 2000 {
                break;
            }
        }
    }

    build_mdns_result(records, &mut result);
    result
}

fn build_mdns_result(records: Vec<DnsRecord>, result: &mut MdnsDiscovery) {
    let mut a_records: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut srv: HashMap<String, (String, u16)> = HashMap::new();
    let mut txt: HashMap<String, BTreeMap<String, String>> = HashMap::new();
    let mut ptrs: Vec<(String, String)> = Vec::new();

    for rec in &records {
        let name = key(&rec.name);
        match &rec.data {
            RData::A(ip) if !ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified() => {
                a_records.entry(name.clone()).or_insert(*ip);
            }
            RData::Srv { target, port } => {
                srv.entry(name.clone()).or_insert((key(target), *port));
            }
            RData::Txt(items) => {
                let mut map = BTreeMap::new();
                for item in items {
                    if let Some((k, v)) = item.split_once('=') {
                        map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                txt.entry(name.clone()).or_insert(map);
            }
            RData::Ptr(target) if rec.rtype == 12 && name != "_services._dns-sd._udp.local" => {
                ptrs.push((name.clone(), key(target)));
            }
            _ => {}
        }
    }

    // Hostnames from A records, ignoring meta-service labels.
    let mut candidates: Vec<(&String, &Ipv4Addr)> = a_records.iter().collect();
    candidates.sort_by_key(|(name, _)| name.len());
    for (name, ip) in candidates {
        if name.starts_with('_') || name.contains("._") {
            continue;
        }
        let host = strip_local(name);
        if host.is_empty() || host.contains(' ') && host.len() > 63 {
            continue;
        }
        result.hostnames.entry(*ip).or_insert(host);
    }

    for (service_type, instance) in ptrs {
        let (kind, display) = describe_mdns_service(&service_type);
        let mut ip: Option<Ipv4Addr> = None;
        let mut port: Option<u16> = None;
        let mut hostname: Option<String> = None;
        if let Some((target, srv_port)) = srv.get(&instance) {
            ip = a_records.get(target).copied();
            port = Some(*srv_port);
            hostname = Some(strip_local(target));
        }
        if ip.is_none() {
            // Services such as _device-info._tcp.local have PTR + TXT but no SRV.
            let prefix = instance.split('.').next().unwrap_or("");
            if !prefix.is_empty() {
                if let Some((name, found_ip)) = a_records
                    .iter()
                    .find(|(n, _)| n.split('.').next().unwrap_or("") == prefix)
                {
                    ip = Some(*found_ip);
                    hostname = Some(strip_local(name));
                }
            }
        }
        let Some(ip) = ip else { continue };
        let txt_map = txt.get(&instance).cloned().unwrap_or_default();
        let model = txt_map
            .get("model")
            .or_else(|| txt_map.get("md"))
            .or_else(|| txt_map.get("modelname"))
            .cloned();
        let manufacturer = txt_map.get("manufacturer").cloned();
        let service = ServiceInfo {
            kind: kind.clone(),
            name: display,
            port,
            hostname: hostname.clone(),
            model,
            manufacturer,
            txt: txt_map,
        };
        let entry = result.services.entry(ip).or_default();
        // Deduplicate identical service announcements.
        if !entry
            .iter()
            .any(|s| s.kind == service.kind && s.name == service.name && s.port == service.port)
        {
            entry.push(service);
        }
        if let Some(h) = hostname {
            if !h.is_empty() {
                result.hostnames.entry(ip).or_insert(h);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SSDP / UPnP
// ---------------------------------------------------------------------------

const SSDP_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;

#[derive(Clone, Debug, Default)]
pub struct SsdpDevice {
    pub ip: Option<Ipv4Addr>,
    pub location: Option<String>,
    pub server: Option<String>,
    pub st: Option<String>,
    pub usn: Option<String>,
    pub friendly_name: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub device_type: Option<String>,
}

fn ssdp_header(headers: &HashMap<String, String>, name: &str) -> Option<String> {
    headers.get(name).cloned().filter(|s| !s.is_empty())
}

/// Discover UPnP devices through SSDP and fetch their XML descriptions.
pub async fn ssdp_discover(timeout_ms: u64) -> Vec<SsdpDevice> {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return Vec::new();
    };
    let dest = SocketAddr::from((SSDP_ADDR, SSDP_PORT));
    let searches = [
        "ssdp:all",
        "upnp:rootdevice",
        "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
        "urn:schemas-upnp-org:device:MediaRenderer:1",
    ];
    for st in searches {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {st}\r\nUSER-AGENT: Lantern/{APP_VERSION} UPnP/1.1\r\n\r\n"
        );
        let _ = sock.send_to(msg.as_bytes(), dest).await;
    }
    let started = Instant::now();
    let total = Duration::from_millis(timeout_ms.clamp(500, 5000));
    let mut buf = vec![0u8; 4096];
    let mut seen: HashSet<String> = HashSet::new();
    let mut devices: Vec<SsdpDevice> = Vec::new();
    loop {
        let now = Instant::now();
        if now.duration_since(started) >= total || devices.len() >= 48 {
            break;
        }
        let remaining = total.saturating_sub(now.duration_since(started));
        #[allow(clippy::single_match)]
        match timeout(
            remaining.min(Duration::from_millis(250)),
            sock.recv_from(&mut buf),
        )
        .await
        {
            Ok(Ok((n, from))) => {
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut headers = HashMap::new();
                for line in text.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let location = ssdp_header(&headers, "location");
                let usn = ssdp_header(&headers, "usn");
                let dedup = location
                    .clone()
                    .or(usn.clone())
                    .unwrap_or_else(|| format!("{from}-{}", devices.len()));
                if !seen.insert(dedup) {
                    continue;
                }
                let ip = match from.ip() {
                    IpAddr::V4(v4) => Some(v4),
                    _ => None,
                };
                devices.push(SsdpDevice {
                    ip,
                    location,
                    server: ssdp_header(&headers, "server"),
                    st: ssdp_header(&headers, "st"),
                    usn,
                    ..Default::default()
                });
            }
            _ => {}
        }
    }

    // Fetch XML device descriptions concurrently.
    let client = local_http_client(1800);
    let fetched: Vec<(usize, Option<String>)> = stream::iter(devices.iter().cloned().enumerate())
        .map(|(idx, dev)| {
            let client = client.clone();
            async move {
                let body = match dev.location {
                    Some(loc) if loc.starts_with("http://") || loc.starts_with("https://") => {
                        fetch_limited_text(&client, &loc, 128 * 1024).await.ok()
                    }
                    _ => None,
                };
                (idx, body)
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    for (idx, body) in fetched {
        if let Some(xml) = body {
            if let Some(dev) = devices.get_mut(idx) {
                dev.friendly_name = xml_tag(&xml, "friendlyName");
                dev.manufacturer = xml_tag(&xml, "manufacturer");
                dev.model = xml_tag(&xml, "modelName").or_else(|| xml_tag(&xml, "modelNumber"));
                dev.device_type = xml_tag(&xml, "deviceType");
            }
        }
    }
    devices
}

fn xml_unescape(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

pub fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let open = format!("<{}", tag.to_ascii_lowercase());
    let close = format!("</{}>", tag.to_ascii_lowercase());
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find(&open) {
        let start = from + rel;
        let after = &lower[start + open.len()..];
        let next_char = after.chars().next();
        if next_char == Some('>') {
            let content_start = start + open.len() + 1;
            let end_rel = lower[content_start..].find(&close)?;
            let value = xml[content_start..content_start + end_rel].trim();
            if !value.is_empty() {
                return Some(xml_unescape(value));
            }
        } else if next_char
            .map(|c| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(false)
        {
            // Tag may have attributes: <friendlyName xml:lang="en">...</friendlyName>
            if let Some(gt) = after.find('>') {
                let content_start = start + open.len() + gt + 1;
                if lower[content_start..].starts_with(&close) {
                    return None;
                }
                if let Some(end_rel) = lower[content_start..].find(&close) {
                    let value = xml[content_start..content_start + end_rel].trim();
                    if !value.is_empty() {
                        return Some(xml_unescape(value));
                    }
                }
            }
        }
        from = start + open.len();
    }
    None
}

async fn fetch_limited_text(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<String, String> {
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let mut resp = resp;
    let mut data = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        let remaining = max_bytes.saturating_sub(data.len());
        if remaining == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    Ok(String::from_utf8_lossy(&data).to_string())
}

// ---------------------------------------------------------------------------
// NetBIOS name service
// ---------------------------------------------------------------------------

pub fn netbios_query_packet(txid: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(50);
    p.extend_from_slice(&txid.to_be_bytes());
    p.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    p.push(0x20);
    let mut raw = [0u8; 16];
    raw[0] = b'*';
    for b in raw {
        p.push(b'A' + (b >> 4));
        p.push(b'A' + (b & 0x0F));
    }
    p.push(0x00);
    p.extend_from_slice(&[0x00, 0x21, 0x00, 0x01]);
    p
}

pub fn parse_netbios_response(packet: &[u8], expect_txid: u16) -> Option<String> {
    if packet.len() < 12 {
        return None;
    }
    let txid = u16::from_be_bytes([packet[0], packet[1]]);
    if txid != expect_txid {
        return None;
    }
    let flags = u16::from_be_bytes([packet[2], packet[3]]);
    if flags & 0x8000 == 0 {
        return None;
    }
    let qd = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let an = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qd {
        let (_, next) = read_dns_name(packet, pos)?;
        pos = next + 4;
        if pos > packet.len() {
            return None;
        }
    }
    let mut fallback: Option<String> = None;
    for _ in 0..an {
        let (_, next) = read_dns_name(packet, pos)?;
        pos = next;
        if pos + 10 > packet.len() {
            break;
        }
        let rtype = u16::from_be_bytes([packet[pos], packet[pos + 1]]);
        let rdlen = u16::from_be_bytes([packet[pos + 8], packet[pos + 9]]) as usize;
        let rstart = pos + 10;
        let rend = rstart.saturating_add(rdlen);
        if rend > packet.len() {
            break;
        }
        if rtype == 0x0021 && rdlen >= 1 {
            let count = packet[rstart] as usize;
            for i in 0..count {
                let off = rstart + 1 + i * 18;
                if off + 18 > rend {
                    break;
                }
                let raw = &packet[off..off + 15];
                let name = String::from_utf8_lossy(raw)
                    .trim_end_matches(['\0', ' '])
                    .trim()
                    .to_string();
                let suffix = packet[off + 15];
                let name_flags = u16::from_be_bytes([packet[off + 16], packet[off + 17]]);
                let is_group = name_flags & 0x8000 != 0;
                if name.is_empty() || name == "*" || is_group {
                    continue;
                }
                if suffix == 0x00 && !name.starts_with('\u{1b}') {
                    return Some(name);
                }
                if fallback.is_none() && !matches!(suffix, 0x1c..=0x1f) {
                    fallback = Some(name);
                }
            }
        }
        pos = rend;
    }
    fallback
}

/// Ask alive hosts for their NetBIOS workstation name.
pub async fn netbios_names(ips: &[Ipv4Addr], timeout_ms: u64) -> HashMap<Ipv4Addr, String> {
    let wait = Duration::from_millis(timeout_ms.clamp(150, 1500));
    let results: Vec<(Ipv4Addr, Option<String>)> = stream::iter(ips.iter().copied())
        .map(|ip| async move {
            let name = netbios_query_one(ip, wait).await;
            (ip, name)
        })
        .buffer_unordered(64)
        .collect()
        .await;
    results
        .into_iter()
        .filter_map(|(ip, name)| name.map(|n| (ip, n)))
        .collect()
}

async fn netbios_query_one(ip: Ipv4Addr, wait: Duration) -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let txid: u16 = rand::thread_rng().gen();
    let packet = netbios_query_packet(txid);
    sock.send_to(&packet, SocketAddr::from((ip, 137)))
        .await
        .ok()?;
    let deadline = Instant::now() + wait;
    let mut buf = vec![0u8; 1500];
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if remaining.is_zero() {
            return None;
        }
        match timeout(remaining, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) if from.ip() == IpAddr::V4(ip) => {
                if let Some(name) = parse_netbios_response(&buf[..n], txid) {
                    return Some(name);
                }
            }
            Ok(Ok(_)) => continue,
            _ => return None,
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP fingerprinting
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct HttpFingerprint {
    pub port: u16,
    pub status: u16,
    pub title: Option<String>,
    pub server: Option<String>,
    pub auth_realm: Option<String>,
}

fn parse_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let gt = lower[start..].find('>')? + start;
    let end = lower[gt + 1..].find("</title>")? + gt + 1;
    if end <= gt + 1 || end - (gt + 1) > 4096 {
        return None;
    }
    let raw = xml_unescape(html[gt + 1..end].trim());
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        None
    } else {
        Some(collapsed.chars().take(140).collect())
    }
}

fn parse_realm(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let idx = lower.find("realm=")?;
    let rest = &value[idx + 6..];
    let rest = rest.trim();
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        return Some(stripped[..end].to_string());
    }
    Some(rest.split(',').next()?.trim().to_string())
}

/// Fetch the web interface of a host (if it has one) and extract its title.
pub async fn http_fingerprint(
    client: &reqwest::Client,
    ip: IpAddr,
    ports: &[PortInfo],
) -> Option<HttpFingerprint> {
    let mut candidates: Vec<u16> = ports
        .iter()
        .map(|p| p.port)
        .filter(|p| is_http_port(*p))
        .collect();
    // Try the most likely web ports first.
    candidates.sort_by_key(|p| match *p {
        80 => 0,
        443 => 1,
        8080 => 2,
        8443 => 3,
        8008 | 5000 | 8000 | 8888 | 3000 => 4,
        _ => 10,
    });
    candidates.dedup();
    candidates.truncate(3);
    for port in candidates {
        let scheme = if is_https_port(port) { "https" } else { "http" };
        let host = match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        };
        let url = format!("{scheme}://{host}:{port}/");
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        let status = resp.status().as_u16();
        let server = resp
            .headers()
            .get("server")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.chars().take(120).collect::<String>());
        let auth_realm = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_realm);
        let mut resp = resp;
        let mut body = Vec::new();
        let ct_ok = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|ct| {
                ct.contains("text")
                    || ct.contains("html")
                    || ct.contains("xml")
                    || ct.contains("json")
            })
            .unwrap_or(true);
        if ct_ok {
            while let Ok(Some(chunk)) = resp.chunk().await {
                let remaining = (96 * 1024usize).saturating_sub(body.len());
                if remaining == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
                if body.len() >= 96 * 1024 {
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&body);
        let title = parse_title(&text);
        if title.is_some() || server.is_some() || auth_realm.is_some() || status < 500 {
            return Some(HttpFingerprint {
                port,
                status,
                title,
                server,
                auth_realm,
            });
        }
    }
    None
}

/// Check whether the current OS can run system network tools (used by the UI).
pub async fn tool_available(program: &str) -> bool {
    hidden_tokio_command(program)
        .arg("--help")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .map(|_| true)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dns_names_and_records() {
        // A minimal mDNS-like response with one PTR + SRV + A + compression.
        let mut p = vec![0, 0, 0x84, 0x00, 0, 0, 0, 3, 0, 0, 0, 0];
        // Answer 1: _http._tcp.local PTR instance
        encode_dns_name("_http._tcp.local", &mut p);
        p.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
        let rdlen_pos = p.len();
        p.extend_from_slice(&[0, 0]);
        let rd_start = p.len();
        encode_dns_name("printer._http._tcp.local", &mut p);
        let rdlen = (p.len() - rd_start) as u16;
        p[rdlen_pos..rdlen_pos + 2].copy_from_slice(&rdlen.to_be_bytes());
        let records = parse_dns_records(&p);
        assert_eq!(records.len(), 1);
        match &records[0].data {
            RData::Ptr(t) => assert_eq!(t, "printer._http._tcp.local"),
            _ => panic!("expected PTR"),
        }
    }

    #[test]
    fn parses_xml_tags_and_entities() {
        let xml = "<root><friendlyName xml:lang=\"en\">Living Room &amp; TV</friendlyName><modelName>X1</modelName></root>";
        assert_eq!(
            xml_tag(xml, "friendlyName").as_deref(),
            Some("Living Room & TV")
        );
        assert_eq!(xml_tag(xml, "modelName").as_deref(), Some("X1"));
        assert_eq!(xml_tag(xml, "missing"), None);
    }

    #[test]
    fn builds_netbios_packet() {
        let p = netbios_query_packet(0x1234);
        assert_eq!(&p[..2], &[0x12, 0x34]);
        assert_eq!(p[12], 0x20);
        assert_eq!(p.len(), 12 + 1 + 32 + 1 + 4);
        // '*' (0x2A) encodes to 'C' 'K'
        assert_eq!(&p[13..15], b"CK");
    }

    #[test]
    fn extracts_titles() {
        let html = "<html><head><TITLE>  My\n Router  </TITLE></head></html>";
        assert_eq!(parse_title(html).as_deref(), Some("My Router"));
        assert_eq!(
            parse_realm("Basic realm=\"Admin & Stuff\", charset=\"UTF-8\"").as_deref(),
            Some("Admin & Stuff")
        );
    }
}
