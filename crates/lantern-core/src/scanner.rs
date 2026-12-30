//! The scan engine. It combines ICMP sweep, TCP liveness, ARP/neighbour tables,
//! mDNS, SSDP/UPnP, NetBIOS, reverse DNS, TCP port scanning, banners and HTTP
//! fingerprints into one device-centric result.

use crate::discovery::{
    http_fingerprint, local_http_client, mdns_discover, netbios_names, ssdp_discover, tcp_open,
    MdnsDiscovery,
};
use crate::identify::{classify_device, profile_ports, ClassifyInput, LIVENESS_PORTS};
use crate::model::{
    new_id, now_ms, os_label, Device, FeatureFlags, PortInfo, ScanProfile, ScanProgress,
    ServiceInfo,
};
use crate::net_info::{default_gateway, local_ipv4_interfaces, read_arp_table, ArpEntry};
use crate::tools::{ping, scan_ports_on_host};
use crate::vendor::{is_randomized_mac, lookup_vendor};
use futures::future::join_all;
use futures::stream::{self, StreamExt};
use ipnet::Ipv4Net;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub type ProgressFn = Arc<dyn Fn(ScanProgress) + Send + Sync>;

#[derive(Clone, Debug)]
pub struct ScanOptions {
    pub profile: ScanProfile,
    pub targets: Vec<String>,
    pub features: FeatureFlags,
}

#[derive(Clone, Debug)]
pub struct ScanOutcome {
    pub devices: Vec<Device>,
    pub targets: Vec<String>,
    pub started_at: i64,
    pub finished_at: i64,
    pub scanned_hosts: usize,
    pub open_ports: usize,
}

#[derive(Clone, Debug)]
pub enum ScanError {
    Cancelled,
    Invalid(String),
    Failed(String),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScanError::Cancelled => write!(f, "scan cancelled"),
            ScanError::Invalid(m) => write!(f, "{m}"),
            ScanError::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ScanError {}

#[derive(Clone, Debug, Default)]
struct HostAccum {
    netbios_name: Option<String>,
    mdns_name: Option<String>,
    mac: Option<String>,
    services: Vec<ServiceInfo>,
    ports: Vec<PortInfo>,
    sources: BTreeSet<String>,
    model: Option<String>,
    manufacturer: Option<String>,
    http_title: Option<String>,
    http_server: Option<String>,
    http_realm: Option<String>,
}

impl HostAccum {
    fn source(&mut self, s: &str) {
        self.sources.insert(s.to_string());
    }
    fn alive(&self) -> bool {
        !self.sources.is_empty()
    }
}

fn is_cancelled(cancel: &Option<CancellationToken>) -> bool {
    cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false)
}

fn emit(
    progress: &Option<ProgressFn>,
    phase: &str,
    percent: u8,
    message: impl Into<String>,
    hosts_found: usize,
    hosts_total: usize,
    open_ports: usize,
) {
    if let Some(cb) = progress {
        cb(ScanProgress {
            phase: phase.to_string(),
            percent: percent.min(100),
            message: message.into(),
            hosts_found,
            hosts_total,
            open_ports,
        });
    }
}

/// Expand a CIDR or single address into host addresses, enforcing `max_hosts`.
pub fn expand_target_spec(spec: &str, max_hosts: usize) -> Result<Vec<Ipv4Addr>, String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err("empty target".into());
    }
    let net: Ipv4Net = if spec.contains('/') {
        spec.parse::<Ipv4Net>()
            .map_err(|_| format!("invalid IPv4 CIDR '{spec}'"))?
    } else {
        let ip: Ipv4Addr = spec
            .parse()
            .map_err(|_| format!("invalid IPv4 address or CIDR '{spec}'"))?;
        Ipv4Net::new(ip, 32).map_err(|_| format!("invalid address '{spec}'"))?
    };
    let net = net.trunc();
    let prefix = net.prefix_len();
    let first = u32::from(net.network());
    let last = u32::from(net.broadcast());
    let start = if prefix >= 31 {
        first
    } else {
        first.saturating_add(1)
    };
    let end = if prefix >= 31 {
        last
    } else {
        last.saturating_sub(1)
    };
    if end < start {
        return Err(format!("CIDR '{spec}' has no usable host addresses"));
    }
    let count = (end as u64 - start as u64) + 1;
    if count > max_hosts as u64 {
        return Err(format!(
            "'{spec}' contains {count} addresses, more than the profile limit of {max_hosts}. Use a smaller CIDR or raise max_hosts."
        ));
    }
    let mut out = Vec::with_capacity(count as usize);
    for n in start..=end {
        out.push(Ipv4Addr::from(n));
    }
    Ok(out)
}

/// Pick the auto-mode target for one interface: scan the full local subnet
/// when it fits under `max_hosts`, otherwise narrow larger subnets to the /24
/// around `ip`.
fn auto_scope_for(
    ip: Ipv4Addr,
    prefix: u8,
    iface: &str,
    max_hosts: usize,
) -> Result<(String, Vec<Ipv4Addr>, String), String> {
    let max_hosts = max_hosts.clamp(1, 65_536);
    let full = Ipv4Net::new(ip, prefix)
        .map_err(|e| format!("could not compute local network: {e}"))?
        .trunc();
    let full_spec = full.to_string();
    let full_err = match expand_target_spec(&full_spec, max_hosts) {
        Ok(list) => {
            return Ok((
                full_spec.clone(),
                list,
                format!("Auto-detected local network {full_spec} on {iface}"),
            ))
        }
        Err(err) => err,
    };
    if prefix >= 24 {
        // The subnet is /24 or smaller, so there is nothing smaller to narrow to.
        return Err(full_err);
    }
    let net = Ipv4Net::new(ip, 24)
        .map_err(|e| format!("could not compute local network: {e}"))?
        .trunc();
    let spec = net.to_string();
    let list = expand_target_spec(&spec, max_hosts)?;
    let note = format!(
        "The interface {iface} uses a large subnet (/{prefix}); scanning the /24 around {ip} instead."
    );
    Ok((spec, list, note))
}

fn auto_network(max_hosts: usize) -> Result<(String, Vec<Ipv4Addr>, String), String> {
    let ifaces = local_ipv4_interfaces();
    let candidates: Vec<_> = ifaces
        .iter()
        .filter(|i| !i.is_loopback && !i.ip.is_link_local())
        .collect();
    if candidates.is_empty() {
        return Err(
            "no active IPv4 network interface was found. Specify a target CIDR manually.".into(),
        );
    }
    let (gw, gw_iface) = default_gateway();
    let primary = candidates
        .iter()
        .find(|i| gw_iface.as_deref() == Some(i.name.as_str()))
        .or_else(|| {
            candidates.iter().find(|i| {
                gw.map(|g| i.network().map(|n| n.contains(&g)).unwrap_or(false))
                    .unwrap_or(false)
            })
        })
        .or_else(|| candidates.iter().find(|i| i.ip.is_private()))
        .or_else(|| candidates.first())
        .copied()
        .ok_or_else(|| "no usable IPv4 interface".to_string())?;
    auto_scope_for(primary.ip, primary.prefix, &primary.name, max_hosts)
}

/// Resolve request/profile targets into a de-duplicated, sorted host list.
pub async fn resolve_scan_targets(
    profile: &ScanProfile,
    requested: &[String],
) -> Result<(Vec<Ipv4Addr>, Vec<String>, String), ScanError> {
    let max_hosts = profile.max_hosts.clamp(1, 65_536);
    let mut specs: Vec<String> = requested
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if specs.is_empty() {
        if let Some(t) = &profile.target {
            let t = t.trim();
            if !t.is_empty() {
                specs.push(t.to_string());
            }
        }
    }
    if specs.is_empty() {
        specs.push("auto".into());
    }
    let mut ips: BTreeSet<Ipv4Addr> = BTreeSet::new();
    let mut labels: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for spec in specs {
        if spec.eq_ignore_ascii_case("auto") {
            let (label, list, note) = auto_network(max_hosts).map_err(ScanError::Invalid)?;
            if ips.len() + list.len() > max_hosts {
                return Err(ScanError::Invalid(format!(
                    "target list exceeds the profile limit of {max_hosts} addresses"
                )));
            }
            for ip in list {
                ips.insert(ip);
            }
            if !labels.contains(&label) {
                labels.push(label);
            }
            notes.push(note);
        } else if spec.contains('/') || spec.parse::<Ipv4Addr>().is_ok() {
            let list = expand_target_spec(&spec, max_hosts).map_err(ScanError::Invalid)?;
            if ips.len() + list.len() > max_hosts {
                return Err(ScanError::Invalid(format!(
                    "target list exceeds the profile limit of {max_hosts} addresses"
                )));
            }
            for ip in list {
                ips.insert(ip);
            }
            // Store normalized CIDR for display.
            let label = if spec.contains('/') {
                spec.parse::<Ipv4Net>()
                    .map(|n| n.trunc().to_string())
                    .unwrap_or(spec.clone())
            } else {
                spec.clone()
            };
            if !labels.contains(&label) {
                labels.push(label);
            }
        } else {
            // Hostname: resolve to one IPv4 address.
            let ip = crate::tools::resolve_host(&spec)
                .await
                .map_err(ScanError::Invalid)?;
            match ip {
                IpAddr::V4(v4) => {
                    ips.insert(v4);
                    labels.push(format!("{spec} ({v4})"));
                }
                IpAddr::V6(_) => {
                    return Err(ScanError::Invalid(format!(
                        "'{spec}' resolves only to IPv6. Lantern scans IPv4 networks."
                    )));
                }
            }
        }
    }
    if ips.is_empty() {
        return Err(ScanError::Invalid("no target hosts to scan".into()));
    }
    if ips.len() > max_hosts {
        return Err(ScanError::Invalid(format!(
            "target list has {} addresses, more than the profile limit of {max_hosts}",
            ips.len()
        )));
    }
    let note = if notes.is_empty() {
        format!("Scanning {} address(es)", ips.len())
    } else {
        notes.join(" ")
    };
    Ok((ips.into_iter().collect(), labels, note))
}

/// Run a full network scan.
pub async fn run_scan(
    options: &ScanOptions,
    progress: Option<ProgressFn>,
    cancel: Option<CancellationToken>,
) -> Result<ScanOutcome, ScanError> {
    let started_at = now_ms();
    let started_instant = std::time::Instant::now();
    let profile = &options.profile;
    let features = &options.features;

    emit(&progress, "resolving", 2, "Resolving scan targets", 0, 0, 0);
    let (ip_list, target_labels, target_note) =
        resolve_scan_targets(profile, &options.targets).await?;
    let total = ip_list.len();
    let allowed: HashSet<Ipv4Addr> = ip_list.iter().copied().collect();
    let timeout_ms = profile.timeout_ms.clamp(100, 10_000);
    let do_ping = profile.ping && features.ping_sweep;
    let do_mdns = profile.mdns && features.mdns;
    let do_ssdp = profile.ssdp && features.ssdp;
    let do_netbios = profile.netbios && features.netbios;
    let do_banner = profile.banner_grab && features.banner_grab;
    let do_http = profile.http_fingerprint && features.http_fingerprint;
    let ports = profile_ports(profile, features.port_scanning).map_err(ScanError::Invalid)?;
    let passive_mode = !do_ping && ports.is_empty();
    let discovery_timeout = (timeout_ms + 1200).clamp(1300, 2800);

    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }
    emit(&progress, "resolving", 4, target_note.clone(), 0, total, 0);

    // ---------------- Phase 1: ICMP sweep + passive multicast discovery ----------------
    let mut hosts_map: BTreeMap<Ipv4Addr, HostAccum> = BTreeMap::new();
    let self_ifaces: Vec<(Ipv4Addr, Option<String>)> = local_ipv4_interfaces()
        .into_iter()
        .filter(|i| !i.is_loopback && allowed.contains(&i.ip))
        .map(|i| (i.ip, i.mac))
        .collect();
    let self_ips: Vec<Ipv4Addr> = self_ifaces.iter().map(|(ip, _)| *ip).collect();
    let (gateway_ip, _gw_iface) = default_gateway();
    for (ip, mac) in &self_ifaces {
        let h = hosts_map.entry(*ip).or_default();
        h.source("self");
        // ARP tables never list this host itself, so take its MAC from the
        // network interface.
        if h.mac.is_none() {
            h.mac = mac.clone();
        }
    }

    let ping_done = Arc::new(AtomicUsize::new(0));
    let ping_alive: Arc<Mutex<Vec<Ipv4Addr>>> = Arc::new(Mutex::new(Vec::new()));
    let hosts_found_for_progress = Arc::new(AtomicUsize::new(self_ips.len()));

    let sweep = async {
        if !do_ping {
            return;
        }
        let conc = 64usize.min(total.max(1));
        stream::iter(ip_list.clone())
            .for_each_concurrent(conc, |ip| {
                let ping_done = ping_done.clone();
                let ping_alive = ping_alive.clone();
                let progress = progress.clone();
                let hosts_found = hosts_found_for_progress.clone();
                async move {
                    let ok = match ping(&ip.to_string(), Some(1)).await {
                        Ok(r) => r.received > 0,
                        Err(_) => false,
                    };
                    if ok {
                        ping_alive.lock().await.push(ip);
                        hosts_found.fetch_add(1, Ordering::Relaxed);
                    }
                    let done = ping_done.fetch_add(1, Ordering::Relaxed) + 1;
                    if done == total || done % 8 == 0 || total <= 16 {
                        let pct = 6 + ((done as f32 / total as f32) * 22.0) as u8;
                        emit(
                            &progress,
                            "sweeping",
                            pct.min(28),
                            format!("Pinging hosts: {done}/{total}"),
                            hosts_found.load(Ordering::Relaxed),
                            total,
                            0,
                        );
                    }
                }
            })
            .await;
    };

    let mdns_fut = async {
        if do_mdns {
            mdns_discover(discovery_timeout).await
        } else {
            MdnsDiscovery::default()
        }
    };
    let ssdp_fut = async {
        if do_ssdp {
            ssdp_discover(discovery_timeout).await
        } else {
            Vec::new()
        }
    };

    emit(
        &progress,
        "discovering",
        6,
        if do_ping {
            "Sweeping the network and listening for mDNS and SSDP announcements"
        } else if passive_mode {
            "Listening for mDNS/SSDP announcements and reading the ARP table"
        } else {
            "Listening for mDNS and SSDP announcements"
        },
        self_ips.len(),
        total,
        0,
    );

    let ((), mdns_data, ssdp_data) = tokio::join!(sweep, mdns_fut, ssdp_fut);
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }

    // Merge ping results.
    let ping_hits: Vec<Ipv4Addr> = ping_alive.lock().await.clone();
    for ip in &ping_hits {
        if allowed.contains(ip) {
            hosts_map.entry(*ip).or_default().source("icmp");
        }
    }

    // Merge mDNS results.
    for (ip, host) in &mdns_data.hostnames {
        if !allowed.contains(ip) {
            continue;
        }
        let h = hosts_map.entry(*ip).or_default();
        h.source("mdns");
        if h.mdns_name.is_none() && !host.is_empty() {
            h.mdns_name = Some(host.clone());
        }
    }
    for (ip, services) in &mdns_data.services {
        if !allowed.contains(ip) {
            continue;
        }
        let h = hosts_map.entry(*ip).or_default();
        h.source("mdns");
        if h.model.is_none() {
            if let Some(m) = services.iter().find_map(|s| s.model.clone()) {
                h.model = Some(m);
            }
        }
        if h.manufacturer.is_none() {
            if let Some(m) = services.iter().find_map(|s| s.manufacturer.clone()) {
                h.manufacturer = Some(m);
            }
        }
        for svc in services {
            if !h
                .services
                .iter()
                .any(|s| s.kind == svc.kind && s.name == svc.name && s.port == svc.port)
            {
                h.services.push(svc.clone());
            }
        }
    }

    // Merge SSDP results.
    for dev in &ssdp_data {
        if let Some(ip) = dev.ip {
            if !allowed.contains(&ip) {
                continue;
            }
            let h = hosts_map.entry(ip).or_default();
            h.source("ssdp");
            if h.model.is_none() {
                h.model = dev.model.clone();
            }
            if h.manufacturer.is_none() {
                h.manufacturer = dev.manufacturer.clone();
            }
            let kind = match dev.device_type.as_deref() {
                Some(dt) if dt.to_ascii_lowercase().contains("mediarenderer") => "media",
                Some(dt) if dt.to_ascii_lowercase().contains("internetgatewaydevice") => "router",
                _ => "upnp",
            };
            let name = dev
                .friendly_name
                .clone()
                .or_else(|| dev.model.clone())
                .unwrap_or_else(|| "UPnP device".to_string());
            let service = ServiceInfo {
                kind: kind.to_string(),
                name,
                port: dev
                    .location
                    .as_deref()
                    .and_then(|l| reqwest::Url::parse(l).ok())
                    .and_then(|u| u.port_or_known_default()),
                hostname: None,
                model: dev.model.clone(),
                manufacturer: dev.manufacturer.clone(),
                txt: BTreeMap::new(),
            };
            if !h
                .services
                .iter()
                .any(|s| s.kind == service.kind && s.name == service.name)
            {
                h.services.push(service);
            }
        }
    }

    // ARP / neighbour table (fresh entries were populated by the ping sweep).
    if profile.passive_arp {
        merge_arp_entries(&mut hosts_map, read_arp_table(), &allowed, false);
    }

    // ---------------- Phase 2: TCP liveness for hosts ICMP could not reach ----------------
    // Probe concurrently, collect responsive IPs, then merge single-threaded.
    if !passive_mode {
        let need: Vec<Ipv4Addr> = ip_list
            .iter()
            .copied()
            .filter(|ip| !hosts_map.get(ip).map(|h| h.alive()).unwrap_or(false))
            .collect();
        if !need.is_empty() {
            emit(
                &progress,
                "sweeping",
                31,
                format!("Checking {} host(s) that did not answer ping", need.len()),
                hosts_map.values().filter(|h| h.alive()).count(),
                total,
                0,
            );
            let live_ports: Vec<u16> = LIVENESS_PORTS.iter().copied().take(8).collect();
            let live_timeout = timeout_ms.clamp(80, 450);
            let hits: Vec<Ipv4Addr> = stream::iter(need.clone())
                .map(|ip| {
                    let live_ports = live_ports.clone();
                    async move {
                        let results = join_all(
                            live_ports
                                .iter()
                                .map(|p| tcp_open(IpAddr::V4(ip), *p, live_timeout)),
                        )
                        .await;
                        if results.into_iter().any(|r| r) {
                            Some(ip)
                        } else {
                            None
                        }
                    }
                })
                .buffer_unordered(96)
                .filter_map(|x| async move { x })
                .collect()
                .await;
            for ip in hits {
                hosts_map.entry(ip).or_default().source("tcp");
            }
        }
    }
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }

    // ---------------- Phase 3: NetBIOS + reverse DNS ----------------
    let alive_ips: Vec<Ipv4Addr> = hosts_map
        .iter()
        .filter(|(_, h)| h.alive())
        .map(|(ip, _)| *ip)
        .collect();
    let found_so_far = alive_ips.len();
    emit(
        &progress,
        "enriching",
        38,
        format!("Found {found_so_far} device(s). Resolving names"),
        found_so_far,
        total,
        0,
    );

    if do_netbios && !alive_ips.is_empty() {
        let nb_timeout = timeout_ms.clamp(250, 900);
        let names = netbios_names(&alive_ips, nb_timeout).await;
        for (ip, name) in names {
            if let Some(h) = hosts_map.get_mut(&ip) {
                h.source("netbios");
                h.netbios_name = Some(name);
            }
        }
    }
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }
    emit(
        &progress,
        "enriching",
        44,
        "Resolving reverse DNS names",
        found_so_far,
        total,
        0,
    );

    if profile.reverse_dns && !alive_ips.is_empty() {
        let need: Vec<Ipv4Addr> = alive_ips
            .iter()
            .copied()
            .filter(|ip| {
                hosts_map
                    .get(ip)
                    .map(|h| h.hostname_candidate().is_none())
                    .unwrap_or(false)
            })
            .collect();
        let results: Vec<(Ipv4Addr, Option<String>)> = stream::iter(need)
            .map(|ip| async move {
                let name = crate::tools::reverse_dns(ip).await;
                (ip, name)
            })
            .buffer_unordered(32)
            .collect()
            .await;
        for (ip, name) in results {
            if let (Some(h), Some(name)) = (hosts_map.get_mut(&ip), name) {
                h.source("rdns");
                if h.mdns_name.is_none() {
                    h.mdns_name = Some(name);
                }
            }
        }
    }
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }

    // ---------------- Phase 4: TCP port scan ----------------
    let mut open_ports_total = 0usize;
    if !ports.is_empty() && !alive_ips.is_empty() {
        emit(
            &progress,
            "port_scanning",
            50,
            format!(
                "Scanning {} port(s) on {} device(s)",
                ports.len(),
                alive_ips.len()
            ),
            alive_ips.len(),
            total,
            0,
        );
        let ports = Arc::new(ports);
        let done = Arc::new(AtomicUsize::new(0));
        let open_total = Arc::new(AtomicUsize::new(0));
        let hosts_snapshot = Arc::new(Mutex::new(hosts_map));
        let alive_count = alive_ips.len();
        let per_host = (profile.concurrency / alive_count.clamp(1, 32)).clamp(16, 512);
        let banner_timeout = timeout_ms.clamp(150, 400);
        stream::iter(alive_ips.clone())
            .for_each_concurrent(32, |ip| {
                let hosts_snapshot = hosts_snapshot.clone();
                let ports = ports.clone();
                let done = done.clone();
                let open_total = open_total.clone();
                let progress = progress.clone();
                async move {
                    let found = scan_ports_on_host(
                        IpAddr::V4(ip),
                        &ports,
                        timeout_ms,
                        per_host,
                        do_banner,
                        banner_timeout,
                    )
                    .await;
                    open_total.fetch_add(found.len(), Ordering::Relaxed);
                    if let Some(h) = hosts_snapshot.lock().await.get_mut(&ip) {
                        h.ports = found;
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let pct = 50 + ((d as f32 / alive_count as f32) * 30.0) as u8;
                    emit(
                        &progress,
                        "port_scanning",
                        pct.min(80),
                        format!("Port scan: {d}/{alive_count} device(s) complete"),
                        alive_count,
                        total,
                        open_total.load(Ordering::Relaxed),
                    );
                }
            })
            .await;
        hosts_map = hosts_snapshot.lock().await.clone();
        open_ports_total = open_total.load(Ordering::Relaxed);
    }
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }

    // ---------------- Phase 5: HTTP fingerprinting ----------------
    let fp_targets: Vec<(Ipv4Addr, Vec<PortInfo>)> = hosts_map
        .iter()
        .filter(|(_, h)| h.alive() && !h.ports.is_empty())
        .map(|(ip, h)| (*ip, h.ports.clone()))
        .collect();
    if do_http && !fp_targets.is_empty() {
        emit(
            &progress,
            "fingerprinting",
            84,
            "Fingerprinting web interfaces",
            found_so_far,
            total,
            open_ports_total,
        );
        let client = local_http_client(timeout_ms.min(1500) + 500);
        let results: Vec<(Ipv4Addr, crate::discovery::HttpFingerprint)> = stream::iter(fp_targets)
            .map(|(ip, ports)| {
                let client = client.clone();
                async move {
                    http_fingerprint(&client, IpAddr::V4(ip), &ports)
                        .await
                        .map(|fp| (ip, fp))
                }
            })
            .buffer_unordered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        for (ip, fp) in results {
            if let Some(h) = hosts_map.get_mut(&ip) {
                h.http_title = fp.title.clone();
                h.http_server = fp.server.clone();
                h.http_realm = fp.auth_realm.clone();
                h.source("http");
                if let Some(p) = h.ports.iter_mut().find(|p| p.port == fp.port) {
                    if p.banner.is_none() {
                        if let Some(server) = &fp.server {
                            p.banner = Some(format!("HTTP {} | Server: {server}", fp.status));
                        }
                    }
                    if p.service == "unknown" || p.service == "http" || p.service == "https" {
                        let scheme = if fp.port == 443 || fp.port == 8443 {
                            "https"
                        } else {
                            "http"
                        };
                        p.service = scheme.to_string();
                    }
                }
            }
        }
    }
    if is_cancelled(&cancel) {
        return Err(ScanError::Cancelled);
    }

    // Large subnets (for example /20) can overflow the kernel ARP cache during
    // the ping sweep, so entries for hosts found early are evicted before the
    // first ARP read. Refresh the table after probing: hosts that are still
    // alive and missing a MAC get one quick ping to repopulate their entry, then
    // the neighbour table is read again. This fills MACs for online devices
    // and converts old IP-keyed records to MAC-keyed ones on the next merge.
    if profile.passive_arp {
        let missing: Vec<Ipv4Addr> = hosts_map
            .iter()
            .filter(|(_, h)| h.alive() && h.mac.is_none())
            .map(|(ip, _)| *ip)
            .collect();
        if !missing.is_empty() && !passive_mode {
            stream::iter(missing)
                .for_each_concurrent(64, |ip| async move {
                    let _ = ping(&ip.to_string(), Some(1)).await;
                })
                .await;
        }
        if is_cancelled(&cancel) {
            return Err(ScanError::Cancelled);
        }
        merge_arp_entries(&mut hosts_map, read_arp_table(), &allowed, true);
    }

    // ---------------- Phase 6: Identification ----------------
    emit(
        &progress,
        "finishing",
        95,
        "Identifying devices",
        found_so_far,
        total,
        open_ports_total,
    );

    let now = now_ms();
    let mut devices: Vec<Device> = Vec::new();
    let self_set: HashSet<Ipv4Addr> = self_ips.iter().copied().collect();
    for (ip, h) in &hosts_map {
        if !h.alive() && Some(*ip) != gateway_ip {
            continue;
        }
        let mac = h.mac.clone();
        let vendor = mac
            .as_deref()
            .and_then(lookup_vendor)
            .or_else(|| h.manufacturer.clone());
        let hostname = h.hostname_candidate();
        let is_gateway = Some(*ip) == gateway_ip;
        let is_self = self_set.contains(ip);
        let model = h.model.clone();
        let (mut device_type, mut os_guess) = classify_device(&ClassifyInput {
            vendor: vendor.as_deref(),
            hostname: hostname.as_deref(),
            model: model.as_deref(),
            http_title: h.http_title.as_deref(),
            services: &h.services,
            ports: &h.ports,
            is_gateway,
        });
        if is_self {
            if device_type == "unknown" {
                device_type = "computer".into();
            }
            if os_guess.is_none() {
                os_guess = Some(os_label().to_string());
            }
        }
        if is_gateway && device_type != "router" {
            device_type = "router".into();
        }
        let id = mac.clone().unwrap_or_else(|| format!("ip:{ip}"));
        let mut discovery_sources: Vec<String> = h.sources.iter().cloned().collect();
        if is_self && !discovery_sources.iter().any(|s| s == "self") {
            discovery_sources.push("self".into());
        }
        let services = h.services.clone();
        devices.push(Device {
            id,
            mac: mac.clone(),
            ip: Some(ip.to_string()),
            ipv6: Vec::new(),
            hostname,
            name: String::new(),
            vendor,
            device_type,
            type_override: None,
            os_guess,
            model,
            http_title: h.http_title.clone(),
            open_ports: h.ports.clone(),
            services,
            discovery_sources,
            is_gateway,
            is_self,
            is_randomized_mac: mac.as_deref().map(is_randomized_mac).unwrap_or(false),
            online: true,
            first_seen: now,
            last_seen: now,
            trusted: None,
            favorite: false,
            ignored: false,
            notes: String::new(),
            tags: Vec::new(),
            custom_icon: None,
            custom_color: None,
        });
    }
    // Stable ordering by IPv4 address.
    devices.sort_by_key(|d| {
        d.ip.as_deref()
            .and_then(|s| s.parse::<Ipv4Addr>().ok())
            .map(u32::from)
            .unwrap_or(u32::MAX)
    });

    let finished_at = now_ms();
    emit(
        &progress,
        "done",
        100,
        format!(
            "Scan complete: {} device(s) found in {:.1}s",
            devices.len(),
            started_instant.elapsed().as_secs_f32()
        ),
        devices.len(),
        total,
        open_ports_total,
    );
    Ok(ScanOutcome {
        devices,
        targets: target_labels,
        started_at,
        finished_at,
        scanned_hosts: total,
        open_ports: open_ports_total,
    })
}

/// Merge neighbour-table entries into the host map. When `only_existing` is
/// true, entries only fill MACs for hosts already collected by the scan.
fn merge_arp_entries(
    hosts_map: &mut BTreeMap<Ipv4Addr, HostAccum>,
    entries: Vec<ArpEntry>,
    allowed: &HashSet<Ipv4Addr>,
    only_existing: bool,
) {
    for entry in entries {
        if !allowed.contains(&entry.ip) {
            continue;
        }
        if only_existing && !hosts_map.contains_key(&entry.ip) {
            continue;
        }
        let h = hosts_map.entry(entry.ip).or_default();
        h.source("arp");
        if h.mac.is_none() {
            h.mac = Some(entry.mac);
        }
    }
}

impl HostAccum {
    fn hostname_candidate(&self) -> Option<String> {
        self.mdns_name
            .clone()
            .or_else(|| self.netbios_name.clone())
            .filter(|s| !s.trim().is_empty())
    }
}

/// Used by the server when a scan request needs validation before queueing.
pub fn validate_profile(profile: &mut ScanProfile) -> Result<(), String> {
    profile.sanitize();
    let _ = profile_ports(profile, true)?;
    if let Some(target) = profile
        .target
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("auto"))
    {
        if target.contains('/') || target.parse::<Ipv4Addr>().is_ok() {
            let _ = expand_target_spec(target, profile.max_hosts.clamp(1, 65_536))?;
        }
    }
    Ok(())
}

/// Helper for tests / callers that need an ID for a synthetic device.
pub fn synthetic_device_id(ip: &str) -> String {
    let _ = new_id;
    format!("ip:{ip}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_cidr_without_network_or_broadcast() {
        let hosts = expand_target_spec("192.168.1.0/30", 100).unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].to_string(), "192.168.1.1");
        assert_eq!(hosts[1].to_string(), "192.168.1.2");
    }

    #[test]
    fn expands_single_and_point_to_point() {
        assert_eq!(expand_target_spec("10.0.0.5", 10).unwrap().len(), 1);
        assert_eq!(expand_target_spec("10.0.0.4/31", 10).unwrap().len(), 2);
        assert_eq!(
            expand_target_spec("10.0.0.7/32", 10).unwrap()[0].to_string(),
            "10.0.0.7"
        );
    }

    #[test]
    fn enforces_host_limit() {
        let err = expand_target_spec("10.0.0.0/16", 1024).unwrap_err();
        assert!(err.contains("more than the profile limit"));
        assert!(expand_target_spec("not-a-cidr", 10).is_err());
    }

    #[test]
    fn auto_scope_uses_full_subnet_when_it_fits() {
        let ip: Ipv4Addr = "10.0.2.156".parse().unwrap();
        let (label, hosts, note) = auto_scope_for(ip, 20, "ens18", 4096).unwrap();
        assert_eq!(label, "10.0.0.0/20");
        assert_eq!(hosts.len(), 4094);
        assert_eq!(hosts[0].to_string(), "10.0.0.1");
        assert_eq!(hosts[4093].to_string(), "10.0.15.254");
        assert!(note.contains("Auto-detected local network 10.0.0.0/20"));
    }

    #[test]
    fn auto_scope_narrows_to_slash_24_when_full_subnet_exceeds_limit() {
        let ip: Ipv4Addr = "10.0.2.156".parse().unwrap();
        let (label, hosts, note) = auto_scope_for(ip, 20, "ens18", 1024).unwrap();
        assert_eq!(label, "10.0.2.0/24");
        assert_eq!(hosts.len(), 254);
        assert_eq!(hosts[0].to_string(), "10.0.2.1");
        assert!(note.contains("large subnet (/20)"));
        assert!(note.contains("scanning the /24 around 10.0.2.156 instead"));
        assert!(auto_scope_for(ip, 20, "ens18", 100).is_err());
    }

    #[test]
    fn auto_scope_respects_exact_limit_and_keeps_small_subnets() {
        let ip: Ipv4Addr = "10.0.2.156".parse().unwrap();
        let (label, hosts, _) = auto_scope_for(ip, 20, "ens18", 4094).unwrap();
        assert_eq!(label, "10.0.0.0/20");
        assert_eq!(hosts.len(), 4094);

        let small: Ipv4Addr = "192.168.1.20".parse().unwrap();
        let (label, hosts, _) = auto_scope_for(small, 25, "eth0", 4096).unwrap();
        assert_eq!(label, "192.168.1.0/25");
        assert_eq!(hosts.len(), 126);
    }

    #[test]
    fn validates_profiles() {
        let mut p = ScanProfile::builtin("quick").unwrap();
        p.concurrency = 99999;
        validate_profile(&mut p).unwrap();
        assert_eq!(p.concurrency, 1024);
        p.ports = "bogus".into();
        assert!(validate_profile(&mut p).is_err());
    }
}
