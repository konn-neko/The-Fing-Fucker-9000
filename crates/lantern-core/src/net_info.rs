//! Local network facts: interfaces, gateway, DNS, Wi-Fi and the ARP/neighbour table.

use crate::model::{arch_name, hostname_string, now_ms, os_label, os_name, NetworkInfo, WifiInfo};
#[cfg(any(not(target_os = "android"), test))]
use crate::vendor::normalize_mac;
use if_addrs::{get_if_addrs, IfAddr};
use ipnet::Ipv4Net;
#[cfg(any(not(target_os = "android"), test))]
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct LocalInterface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub prefix: u8,
    pub mac: Option<String>,
    pub is_loopback: bool,
}

impl LocalInterface {
    pub fn network(&self) -> Option<Ipv4Net> {
        if self.prefix == 0 || self.prefix > 32 {
            return None;
        }
        Ipv4Net::new(self.ip, self.prefix).ok()
    }
}

#[derive(Clone, Debug)]
pub struct ArpEntry {
    pub ip: Ipv4Addr,
    pub mac: String,
    pub interface: Option<String>,
}

/// Create a std Command that does not flash a console window on Windows.
pub fn hidden_command<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Create a tokio Command that does not flash a console window on Windows.
pub fn hidden_tokio_command<S: AsRef<std::ffi::OsStr>>(program: S) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn prefix_from_netmask(mask: Ipv4Addr) -> u8 {
    u32::from(mask).leading_ones() as u8
}

/// All IPv4 interfaces, including loopback (callers usually filter it out).
pub fn local_ipv4_interfaces() -> Vec<LocalInterface> {
    let mut out = Vec::new();
    let Ok(ifaces) = get_if_addrs() else {
        return out;
    };
    for iface in ifaces {
        if let IfAddr::V4(v4) = iface.addr {
            let prefix = v4
                .netmask
                .octets()
                .iter()
                .map(|b| b.count_ones() as u8)
                .sum();
            out.push(LocalInterface {
                name: iface.name.clone(),
                ip: v4.ip,
                netmask: v4.netmask,
                prefix,
                mac: interface_mac(&iface.name),
                is_loopback: v4.ip.is_loopback(),
            });
        }
    }
    out.sort_by_key(|i| (i.is_loopback, i.name.clone(), i.ip));
    out
}

fn interface_mac(name: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let path = format!("/sys/class/net/{name}/address");
        if let Ok(text) = std::fs::read_to_string(path) {
            return normalize_mac(text.trim());
        }
    }
    let _ = name;
    None
}

#[cfg(target_os = "linux")]
fn list_interface_names() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let Ok(ifaces) = get_if_addrs() else {
        return names;
    };
    for iface in ifaces {
        if !names.contains(&iface.name) {
            names.push(iface.name);
        }
    }
    names
}

/// Default IPv4 gateway and the interface that owns the route.
pub fn default_gateway() -> (Option<Ipv4Addr>, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        if let Some(gw) = gateway_from_proc_route() {
            return gw;
        }
    }
    #[cfg(windows)]
    {
        if let Some(gw) = gateway_from_windows_route() {
            return gw;
        }
    }
    // Android blocks the `ip` command's netlink route socket for normal apps,
    // so do not spawn it there.
    #[cfg(not(target_os = "android"))]
    {
        if let Some(gw) = gateway_from_ip_route() {
            return gw;
        }
    }
    (None, None)
}

#[cfg(target_os = "linux")]
fn gateway_from_proc_route() -> Option<(Option<Ipv4Addr>, Option<String>)> {
    let text = std::fs::read_to_string("/proc/net/route").ok()?;
    let mut best: Option<(u32, Ipv4Addr, String)> = None;
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 8 {
            continue;
        }
        // Destination 00000000 = default route. Gateway is little-endian hex.
        if f[1] != "00000000" {
            continue;
        }
        let flags = u32::from_str_radix(f[3], 16).unwrap_or(0);
        if flags & 0x2 == 0 {
            continue;
        }
        let Ok(raw) = u32::from_str_radix(f[2], 16) else {
            continue;
        };
        let gw = Ipv4Addr::from(raw.swap_bytes());
        let metric = f[6].parse::<u32>().unwrap_or(u32::MAX);
        if gw.is_unspecified() || gw.is_multicast() {
            continue;
        }
        let better = match &best {
            Some((m, _, _)) => metric < *m,
            None => true,
        };
        if better {
            best = Some((metric, gw, f[0].to_string()));
        }
    }
    best.map(|(_, gw, iface)| (Some(gw), Some(iface)))
}

#[cfg(not(target_os = "android"))]
fn gateway_from_ip_route() -> Option<(Option<Ipv4Addr>, Option<String>)> {
    let out = hidden_command("ip")
        .args(["-4", "route", "show", "default"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(pos) = tokens.iter().position(|t| *t == "via") else {
            continue;
        };
        let Some(gw) = tokens.get(pos + 1).and_then(|s| s.parse::<Ipv4Addr>().ok()) else {
            continue;
        };
        let iface = tokens
            .iter()
            .position(|t| *t == "dev")
            .and_then(|p| tokens.get(p + 1))
            .map(|s| s.to_string());
        return Some((Some(gw), iface));
    }
    None
}

#[cfg(windows)]
fn gateway_from_windows_route() -> Option<(Option<Ipv4Addr>, Option<String>)> {
    let out = hidden_command("route")
        .args(["print", "-4"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() >= 5 && tokens[0] == "0.0.0.0" && tokens[1] == "0.0.0.0" {
            if let Ok(gw) = tokens[2].parse::<Ipv4Addr>() {
                if !gw.is_unspecified() {
                    let local_if = tokens[3].parse::<Ipv4Addr>().ok();
                    let name = local_if.and_then(|ip| {
                        local_ipv4_interfaces()
                            .into_iter()
                            .find(|i| i.ip == ip)
                            .map(|i| i.name)
                    });
                    return Some((Some(gw), name));
                }
            }
        }
    }
    None
}

/// DNS resolver addresses configured on this host.
pub fn dns_servers() -> Vec<String> {
    let mut servers: Vec<String> = Vec::new();
    let mut push = |s: String| {
        let s = s.trim().to_string();
        if s.parse::<IpAddr>().is_ok() && !servers.contains(&s) {
            servers.push(s);
        }
    };
    #[cfg(not(windows))]
    {
        if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                let tokens: Vec<&str> = line.split_whitespace().collect();
                if tokens.len() >= 2 && tokens[0] == "nameserver" {
                    push(tokens[1].to_string());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        let script = "Get-DnsClientServerAddress -AddressFamily IPv4 | ForEach-Object { $_.ServerAddresses }";
        if let Ok(out) = hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    push(line.to_string());
                }
            }
        }
    }
    servers
}

/// Return wireless interface names (best effort, Linux).
#[cfg(target_os = "linux")]
fn wireless_interfaces(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|n| std::path::Path::new(&format!("/sys/class/net/{n}/wireless")).exists())
        .cloned()
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn freq_to_channel(freq_mhz: i32) -> Option<String> {
    let ch = match freq_mhz {
        2412..=2472 => (freq_mhz - 2407) / 5,
        2484 => 14,
        5180..=5885 => (freq_mhz - 5000) / 5,
        5955..=7115 => (freq_mhz - 5950) / 5,
        _ => return None,
    };
    if ch > 0 {
        Some(ch.to_string())
    } else {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn dbm_to_percent(dbm: i32) -> u8 {
    // -100 dBm -> 0%, -50 dBm or better -> 100%
    ((dbm + 100).clamp(0, 50) * 2) as u8
}

/// Current Wi-Fi connection details, if this host is on Wi-Fi and the OS exposes it.
pub fn wifi_info() -> Option<WifiInfo> {
    #[cfg(target_os = "linux")]
    {
        if let Some(info) = wifi_info_linux() {
            return Some(info);
        }
    }
    #[cfg(windows)]
    {
        if let Some(info) = wifi_info_windows() {
            return Some(info);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn wifi_info_linux() -> Option<WifiInfo> {
    let names = list_interface_names();
    let wireless = wireless_interfaces(&names);
    for iface in wireless {
        let Ok(out) = hidden_command("iw").args(["dev", &iface, "link"]).output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        if !text.contains("Connected to") {
            continue;
        }
        let mut info = WifiInfo {
            interface: iface.clone(),
            ssid: String::new(),
            signal_percent: None,
            signal_dbm: None,
            channel: None,
            security: None,
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some(ssid) = line.strip_prefix("SSID:") {
                info.ssid = ssid.trim().to_string();
            } else if let Some(freq) = line.strip_prefix("freq:") {
                if let Ok(f) = freq.trim().parse::<i32>() {
                    info.channel = freq_to_channel(f);
                }
            } else if let Some(sig) = line.strip_prefix("signal:") {
                let dbm: i32 = sig
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(-100);
                info.signal_dbm = Some(dbm);
                info.signal_percent = Some(dbm_to_percent(dbm));
            }
        }
        if !info.ssid.is_empty() {
            if let Ok(sec) = hidden_command("iw").args(["dev", &iface, "link"]).output() {
                let t = String::from_utf8_lossy(&sec.stdout);
                // `iw link` does not print security; leave None, UI shows "Wi-Fi".
                let _ = t;
            }
            let iface_lower = iface.to_ascii_lowercase();
            if iface_lower.starts_with("wl") || iface_lower.starts_with("wlan") {
                return Some(info);
            }
        }
    }
    // Fallback: nmcli
    let out = hidden_command("nmcli")
        .args(["-t", "-f", "IN-USE,SSID,SIGNAL", "dev", "wifi"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() >= 3 && parts[0].trim() == "*" {
            let signal = parts[2].trim().parse::<u8>().ok();
            return Some(WifiInfo {
                interface: "wifi".into(),
                ssid: parts[1].trim().to_string(),
                signal_percent: signal,
                signal_dbm: signal.map(|p| -100 + (p as i32 / 2)),
                channel: None,
                security: None,
            });
        }
    }
    None
}

#[cfg(windows)]
fn wifi_info_windows() -> Option<WifiInfo> {
    let out = hidden_command("netsh")
        .args(["wlan", "show", "interfaces"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut info = WifiInfo {
        interface: String::new(),
        ssid: String::new(),
        signal_percent: None,
        signal_dbm: None,
        channel: None,
        security: None,
    };
    let mut have_state = false;
    for raw in text.lines() {
        let Some((key, value)) = raw.split_once(':') else {
            continue;
        };
        let key_l = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key_l == "name" && info.interface.is_empty() {
            info.interface = value.to_string();
        } else if key_l == "ssid" && info.ssid.is_empty() {
            info.ssid = value.to_string();
        } else if key_l == "state" {
            have_state = true;
        } else if key_l == "signal" {
            info.signal_percent = value.trim_end_matches('%').trim().parse::<u8>().ok();
        } else if key_l == "channel" {
            info.channel = Some(value.to_string());
        } else if key_l == "authentication" || key_l == "cipher" {
            if info.security.is_none() {
                info.security = Some(value.to_string());
            }
        }
    }
    if info.ssid.is_empty() || (have_state && info.signal_percent.is_none()) {
        return None;
    }
    if let Some(p) = info.signal_percent {
        info.signal_dbm = Some(-100 + (p as i32 / 2));
    }
    if info.interface.is_empty() {
        info.interface = "Wi-Fi".into();
    }
    Some(info)
}

/// Read the kernel's ARP / neighbour table. Entries can be stale.
pub fn read_arp_table() -> Vec<ArpEntry> {
    // Android's SELinux policy blocks /proc/net/arp and rtnetlink neighbour
    // dumps for normal apps, so skip the denied reads there.
    #[cfg(target_os = "android")]
    {
        Vec::new()
    }
    #[cfg(not(target_os = "android"))]
    {
        let mut entries: Vec<ArpEntry> = Vec::new();
        let mut seen: HashSet<Ipv4Addr> = HashSet::new();

        #[cfg(not(windows))]
        {
            if let Ok(text) = std::fs::read_to_string("/proc/net/arp") {
                parse_proc_arp(&text, &mut entries, &mut seen);
            }
            if entries.is_empty() {
                if let Ok(out) = hidden_command("ip").args(["-4", "neigh", "show"]).output() {
                    if out.status.success() {
                        parse_ip_neigh(
                            &String::from_utf8_lossy(&out.stdout),
                            &mut entries,
                            &mut seen,
                        );
                    }
                }
            }
        }
        #[cfg(windows)]
        {
            if let Ok(out) = hidden_command("arp").args(["-a"]).output() {
                if out.status.success() {
                    parse_windows_arp(
                        &String::from_utf8_lossy(&out.stdout),
                        &mut entries,
                        &mut seen,
                    );
                }
            }
        }
        entries
    }
}

#[cfg(any(not(target_os = "android"), test))]
fn push_arp_entry(
    ip_str: &str,
    mac_str: &str,
    iface: Option<String>,
    entries: &mut Vec<ArpEntry>,
    seen: &mut HashSet<Ipv4Addr>,
) {
    let Ok(ip) = ip_str.trim().parse::<Ipv4Addr>() else {
        return;
    };
    if ip.is_multicast() || ip.is_unspecified() || ip.is_broadcast() || ip.is_loopback() {
        return;
    }
    let Some(mac) = normalize_mac(mac_str) else {
        return;
    };
    if mac == "00:00:00:00:00:00" || mac == "ff:ff:ff:ff:ff:ff" {
        return;
    }
    if seen.insert(ip) {
        entries.push(ArpEntry {
            ip,
            mac,
            interface: iface,
        });
    }
}

#[cfg(any(not(target_os = "android"), test))]
fn parse_proc_arp(text: &str, entries: &mut Vec<ArpEntry>, seen: &mut HashSet<Ipv4Addr>) {
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            continue;
        }
        let flags = u32::from_str_radix(f[2].trim_start_matches("0x").trim_start_matches("0X"), 16)
            .unwrap_or(0);
        if flags & 0x2 == 0 {
            continue;
        }
        let iface = f.get(5).map(|s| s.to_string());
        push_arp_entry(f[0], f[3], iface, entries, seen);
    }
}

#[cfg(any(not(target_os = "android"), test))]
fn parse_ip_neigh(text: &str, entries: &mut Vec<ArpEntry>, seen: &mut HashSet<Ipv4Addr>) {
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        if line.contains("FAILED") || line.contains("INCOMPLETE") {
            continue;
        }
        let Some(pos) = tokens.iter().position(|t| *t == "lladdr") else {
            continue;
        };
        let mac = tokens.get(pos + 1).copied().unwrap_or("");
        let iface = tokens
            .iter()
            .position(|t| *t == "dev")
            .and_then(|p| tokens.get(p + 1))
            .map(|s| s.to_string());
        push_arp_entry(tokens[0], mac, iface, entries, seen);
    }
}

#[cfg(any(windows, test))]
fn parse_windows_arp(text: &str, entries: &mut Vec<ArpEntry>, seen: &mut HashSet<Ipv4Addr>) {
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let mac_ok = normalize_mac(tokens[1]).is_some();
        if !mac_ok {
            continue;
        }
        // Track the most recent "Interface:" line only for display. It is not
        // needed for scanning, so we simply omit the interface name here.
        push_arp_entry(tokens[0], tokens[1], None, entries, seen);
    }
}

/// Local interface IP that the OS would use to reach `target`.
pub fn local_ip_for(target: IpAddr) -> Option<IpAddr> {
    match target {
        IpAddr::V4(v4) => {
            let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
            sock.connect((v4, 9)).ok()?;
            match sock.local_addr().ok()?.ip() {
                IpAddr::V4(ip) if !ip.is_unspecified() => Some(IpAddr::V4(ip)),
                _ => None,
            }
        }
        IpAddr::V6(v6) => {
            let sock = std::net::UdpSocket::bind("[::]:0").ok()?;
            sock.connect((v6, 9)).ok()?;
            sock.local_addr().ok().map(|a| a.ip())
        }
    }
}

/// Build the network summary without any public-internet lookups.
pub fn collect_local_network_info() -> NetworkInfo {
    let ifaces = local_ipv4_interfaces();
    let (gateway, gw_iface) = default_gateway();
    let mut infos: Vec<crate::model::InterfaceInfo> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for li in &ifaces {
        if !names.contains(&li.name) {
            names.push(li.name.clone());
        }
        let is_gw_iface = gw_iface.as_deref() == Some(li.name.as_str());
        let cidr = li.network().map(|n| n.trunc().to_string());
        if let Some(existing) = infos.iter_mut().find(|i| i.name == li.name) {
            existing.ipv4.push(li.ip.to_string());
            if existing.cidr.is_none() {
                existing.cidr = cidr;
            }
            if is_gw_iface {
                existing.gateway = gateway.map(|g| g.to_string());
            }
        } else {
            infos.push(crate::model::InterfaceInfo {
                name: li.name.clone(),
                mac: li.mac.clone(),
                ipv4: vec![li.ip.to_string()],
                ipv6: Vec::new(),
                cidr,
                gateway: if is_gw_iface {
                    gateway.map(|g| g.to_string())
                } else {
                    None
                },
                is_loopback: li.is_loopback,
                is_private: li.ip.is_private(),
            });
        }
    }
    // IPv6 addresses (link-local omitted unless no other exists).
    if let Ok(addrs) = get_if_addrs() {
        for a in addrs {
            if let IfAddr::V6(v6) = a.addr {
                if v6.ip.is_loopback() || v6.ip.is_unicast_link_local() {
                    continue;
                }
                if let Some(entry) = infos.iter_mut().find(|i| i.name == a.name) {
                    let s = v6.ip.to_string();
                    if !entry.ipv6.contains(&s) {
                        entry.ipv6.push(s);
                    }
                }
            }
        }
    }
    infos.sort_by_key(|i| (i.is_loopback, i.name.clone()));

    let primary = ifaces
        .iter()
        .filter(|i| !i.is_loopback && !i.ip.is_link_local())
        .max_by_key(|i| {
            let mut score = 0;
            if i.network()
                .map(|n| n.contains(&gateway.unwrap_or(Ipv4Addr::UNSPECIFIED)))
                .unwrap_or(false)
            {
                score += 10;
            }
            if i.ip.is_private() {
                score += 5;
            }
            if gw_iface.as_deref() == Some(i.name.as_str()) {
                score += 5;
            }
            score
        });
    let local_mac = primary.and_then(|p| p.mac.clone()).or_else(|| {
        read_arp_table()
            .into_iter()
            .find(|a| Some(a.ip) == primary.map(|p| p.ip))
            .map(|a| a.mac)
    });
    NetworkInfo {
        hostname: hostname_string(),
        os: os_name().to_string(),
        os_label: os_label().to_string(),
        arch: arch_name().to_string(),
        interfaces: infos,
        gateway: gateway.map(|g| g.to_string()),
        dns_servers: dns_servers(),
        public_ip: None,
        public_ip_source: None,
        wifi: wifi_info(),
        primary_interface: primary.map(|p| p.name.clone()),
        primary_ip: primary.map(|p| p.ip.to_string()),
        subnet: primary.and_then(|p| p.network().map(|n| n.trunc().to_string())),
        local_mac,
        collected_at: now_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_arp() {
        let text =
            "IP address       HW type     Flags       HW address            Mask     Device\n\
                    192.168.1.1      0x1         0x2         aa:bb:cc:dd:ee:ff     *        eth0\n\
                    192.168.1.9      0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        let mut e = Vec::new();
        let mut s = HashSet::new();
        parse_proc_arp(text, &mut e, &mut s);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].mac, "aa:bb:cc:dd:ee:ff");
    }

    #[test]
    fn parses_ip_neigh() {
        let text = "192.168.1.20 dev eth0 lladdr AA:BB:CC:DD:EE:01 REACHABLE\n\
                    192.168.1.21 dev eth0 FAILED\n";
        let mut e = Vec::new();
        let mut s = HashSet::new();
        parse_ip_neigh(text, &mut e, &mut s);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].mac, "aa:bb:cc:dd:ee:01");
    }

    #[test]
    fn parses_windows_arp() {
        let text = "Interface: 192.168.1.5 --- 0x7\n  Internet Address      Physical Address      Type\n  192.168.1.1           aa-bb-cc-dd-ee-ff     dynamic\n  224.0.0.22            01-00-5e-00-00-16     static\n";
        let mut e = Vec::new();
        let mut s = HashSet::new();
        parse_windows_arp(text, &mut e, &mut s);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].ip.to_string(), "192.168.1.1");
    }

    #[test]
    fn maps_wifi_frequencies() {
        assert_eq!(freq_to_channel(2437).as_deref(), Some("6"));
        assert_eq!(freq_to_channel(5180).as_deref(), Some("36"));
        assert_eq!(freq_to_channel(5955).as_deref(), Some("1"));
    }
}
