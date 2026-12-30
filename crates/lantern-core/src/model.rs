//! Shared data model for the Lantern agent, relay and web UI.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const APP_NAME: &str = "Lantern";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn hostname_string() -> String {
    hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "unknown"
    }
}

pub fn os_label() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "android") {
        "Android"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Unknown OS"
    }
}

pub fn arch_name() -> &'static str {
    std::env::consts::ARCH
}

fn yes() -> bool {
    true
}

/// Runtime feature flags. Every flag can be toggled from the web UI and is
/// enforced by the HTTP API, not only hidden in the interface.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FeatureFlags {
    // Discovery & scanning
    pub mdns: bool,
    pub ssdp: bool,
    pub netbios: bool,
    pub ping_sweep: bool,
    pub port_scanning: bool,
    pub banner_grab: bool,
    pub http_fingerprint: bool,
    // Diagnostics & tools
    pub tool_ping: bool,
    pub tool_traceroute: bool,
    pub tool_dns: bool,
    pub tool_whois: bool,
    pub tool_portscan: bool,
    pub tool_wol: bool,
    pub speedtest: bool,
    pub stun: bool,
    pub nat_mapping: bool,
    // Platform
    pub schedules: bool,
    pub webhooks: bool,
    pub prometheus: bool,
    pub cloud_relay: bool,
    // Interface capabilities
    pub dashboard_pulse: bool,
    pub topology_map: bool,
    pub advanced_scan_options: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            mdns: yes(),
            ssdp: yes(),
            netbios: yes(),
            ping_sweep: yes(),
            port_scanning: yes(),
            banner_grab: yes(),
            http_fingerprint: yes(),
            tool_ping: yes(),
            tool_traceroute: yes(),
            tool_dns: yes(),
            tool_whois: yes(),
            tool_portscan: yes(),
            tool_wol: yes(),
            speedtest: yes(),
            stun: yes(),
            nat_mapping: yes(),
            schedules: yes(),
            webhooks: yes(),
            prometheus: yes(),
            cloud_relay: yes(),
            dashboard_pulse: yes(),
            topology_map: yes(),
            advanced_scan_options: yes(),
        }
    }
}

impl FeatureFlags {
    /// Merge a partial JSON object into the current flags.
    pub fn apply_patch(&mut self, patch: &serde_json::Value) -> Result<(), String> {
        let mut base = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let obj = patch
            .as_object()
            .ok_or_else(|| "feature patch must be a JSON object".to_string())?;
        let base_obj = base
            .as_object_mut()
            .ok_or_else(|| "internal serialization error".to_string())?;
        for (k, v) in obj {
            if !v.is_boolean() {
                return Err(format!("feature '{k}' must be a boolean"));
            }
            if !base_obj.contains_key(k) {
                return Err(format!("unknown feature '{k}'"));
            }
            base_obj.insert(k.clone(), v.clone());
        }
        *self = serde_json::from_value(base).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PortInfo {
    pub port: u16,
    #[serde(default = "default_tcp")]
    pub protocol: String,
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub banner: Option<String>,
}

fn default_tcp() -> String {
    "tcp".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceInfo {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub txt: BTreeMap<String, String>,
}

/// A device seen on the network. Discovered fields are refreshed on every scan;
/// the `custom_*` / user fields are preserved by the server when merging.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    /// Best discovered name (mDNS, NetBIOS, reverse DNS, SSDP friendly name).
    #[serde(default)]
    pub hostname: Option<String>,
    /// User-assigned name. Empty means "use hostname".
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub vendor: Option<String>,
    /// Device category. User can override it with `type_override`.
    #[serde(default = "default_device_type")]
    pub device_type: String,
    #[serde(default)]
    pub type_override: Option<String>,
    #[serde(default)]
    pub os_guess: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub http_title: Option<String>,
    #[serde(default)]
    pub open_ports: Vec<PortInfo>,
    #[serde(default)]
    pub services: Vec<ServiceInfo>,
    #[serde(default)]
    pub discovery_sources: Vec<String>,
    #[serde(default)]
    pub is_gateway: bool,
    #[serde(default)]
    pub is_self: bool,
    #[serde(default)]
    pub is_randomized_mac: bool,
    #[serde(default)]
    pub online: bool,
    pub first_seen: i64,
    pub last_seen: i64,
    // User-managed fields
    #[serde(default)]
    pub trusted: Option<bool>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub ignored: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub custom_icon: Option<String>,
    #[serde(default)]
    pub custom_color: Option<String>,
}

fn default_device_type() -> String {
    "unknown".to_string()
}

impl Device {
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_string();
        }
        if let Some(h) = &self.hostname {
            if !h.trim().is_empty() {
                return h.clone();
            }
        }
        if let Some(ip) = &self.ip {
            return ip.clone();
        }
        if let Some(mac) = &self.mac {
            return mac.clone();
        }
        "Unknown device".to_string()
    }

    pub fn effective_type(&self) -> &str {
        self.type_override
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.device_type)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DevicePatch {
    pub name: Option<String>,
    pub type_override: Option<String>,
    pub trusted: Option<Option<bool>>,
    pub favorite: Option<bool>,
    pub ignored: Option<bool>,
    pub notes: Option<String>,
    pub tags: Option<Vec<String>>,
    pub custom_icon: Option<Option<String>>,
    pub custom_color: Option<Option<String>>,
    #[serde(default)]
    pub clear_type_override: bool,
}

/// Scan profile. Built-in profiles are stored in code; user profiles live in
/// SQLite and can override any field.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    /// quick | balanced | deep | passive | stealth | custom
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Port specification: `top:32`, `top:100`, `none`, or `22,80,1-1024`.
    #[serde(default = "default_ports")]
    pub ports: String,
    #[serde(default = "yes")]
    pub ping: bool,
    #[serde(default = "yes")]
    pub passive_arp: bool,
    #[serde(default = "yes")]
    pub mdns: bool,
    #[serde(default = "yes")]
    pub ssdp: bool,
    #[serde(default = "yes")]
    pub netbios: bool,
    #[serde(default = "yes")]
    pub reverse_dns: bool,
    #[serde(default = "yes")]
    pub banner_grab: bool,
    #[serde(default = "yes")]
    pub http_fingerprint: bool,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// Default target for this profile (`auto` or a CIDR). A request target wins.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default = "default_max_hosts")]
    pub max_hosts: usize,
}

fn default_kind() -> String {
    "custom".to_string()
}
fn default_ports() -> String {
    "top:100".to_string()
}
fn default_timeout() -> u64 {
    600
}
fn default_concurrency() -> usize {
    256
}
fn default_max_hosts() -> usize {
    4096
}

impl ScanProfile {
    pub fn builtin_profiles() -> Vec<ScanProfile> {
        vec![
            ScanProfile {
                id: "quick".into(),
                name: "Quick scan".into(),
                description: "Fast sweep of your local network. Finds live hosts, names, vendors and the most common open ports.".into(),
                builtin: true,
                kind: "quick".into(),
                ports: "top:32".into(),
                ping: true,
                passive_arp: true,
                mdns: true,
                ssdp: true,
                netbios: false,
                reverse_dns: true,
                banner_grab: true,
                http_fingerprint: false,
                timeout_ms: 450,
                concurrency: 192,
                target: None,
                max_hosts: 4096,
            },
            ScanProfile {
                id: "balanced".into(),
                name: "Balanced scan".into(),
                description: "The recommended everyday scan. Full discovery (mDNS, SSDP, NetBIOS), 100 ports, banners and web fingerprints.".into(),
                builtin: true,
                kind: "balanced".into(),
                ports: "top:100".into(),
                ping: true,
                passive_arp: true,
                mdns: true,
                ssdp: true,
                netbios: true,
                reverse_dns: true,
                banner_grab: true,
                http_fingerprint: true,
                timeout_ms: 650,
                concurrency: 256,
                target: None,
                max_hosts: 4096,
            },
            ScanProfile {
                id: "deep".into(),
                name: "Deep scan".into(),
                description: "Thorough audit. Scans ports 1-1024 plus common high ports, grabs service banners and fingerprints web interfaces. Use only on networks you own.".into(),
                builtin: true,
                kind: "deep".into(),
                ports: "1-1024,1433,1521,2049,2375,3000,3306,3389,5000,5357,5432,5900,6379,7000,8000-8010,8080-8090,8443,8888,9000,9090,9100,9200,11211,27017,32400,49152-49157,51820".into(),
                ping: true,
                passive_arp: true,
                mdns: true,
                ssdp: true,
                netbios: true,
                reverse_dns: true,
                banner_grab: true,
                http_fingerprint: true,
                timeout_ms: 900,
                concurrency: 384,
                target: None,
                max_hosts: 4096,
            },
            ScanProfile {
                id: "passive".into(),
                name: "Passive discovery".into(),
                description: "Listen only. Reads the ARP table when the OS allows it and collects mDNS, SSDP and NetBIOS announcements without probing ports.".into(),
                builtin: true,
                kind: "passive".into(),
                ports: "none".into(),
                ping: false,
                passive_arp: true,
                mdns: true,
                ssdp: true,
                netbios: true,
                reverse_dns: true,
                banner_grab: false,
                http_fingerprint: false,
                timeout_ms: 500,
                concurrency: 64,
                target: None,
                max_hosts: 4096,
            },
            ScanProfile {
                id: "quiet".into(),
                name: "Quiet scan".into(),
                description: "Low-noise TCP connect scan. No ICMP, no multicast and very low concurrency. Slower, but gentler on fragile devices.".into(),
                builtin: true,
                kind: "stealth".into(),
                ports: "top:24".into(),
                ping: false,
                passive_arp: true,
                mdns: false,
                ssdp: false,
                netbios: false,
                reverse_dns: false,
                banner_grab: false,
                http_fingerprint: false,
                timeout_ms: 350,
                concurrency: 32,
                target: None,
                max_hosts: 4096,
            },
        ]
    }

    pub fn builtin(id: &str) -> Option<ScanProfile> {
        Self::builtin_profiles().into_iter().find(|p| p.id == id)
    }

    pub fn sanitize(&mut self) {
        self.name = self.name.trim().chars().take(64).collect();
        if self.name.is_empty() {
            self.name = "Custom profile".into();
        }
        self.description = self.description.trim().chars().take(240).collect();
        self.timeout_ms = self.timeout_ms.clamp(100, 10_000);
        self.concurrency = self.concurrency.clamp(4, 1024);
        self.max_hosts = self.max_hosts.clamp(1, 65536);
        if self.kind.trim().is_empty() {
            self.kind = "custom".into();
        }
        if self.ports.trim().is_empty() {
            self.ports = "top:32".into();
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// resolving | sweeping | discovering | enriching | port_scanning | fingerprinting | finishing | done | failed | cancelled
    pub phase: String,
    pub percent: u8,
    pub message: String,
    pub hosts_found: usize,
    pub hosts_total: usize,
    pub open_ports: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingScan {
    /// Optional saved profile id. If omitted, `profile` is used.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Inline profile (or overrides on top of `profile_id`).
    #[serde(default)]
    pub profile: Option<ScanProfile>,
    /// Targets (IPs or CIDRs). Empty means "use profile/default auto".
    #[serde(default)]
    pub targets: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanRecord {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub kind: String,
    pub targets: Vec<String>,
    /// queued | running | done | failed | cancelled
    pub status: String,
    pub created_at: i64,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub progress: ScanProgress,
    #[serde(default)]
    pub devices_found: usize,
    #[serde(default)]
    pub devices_online: usize,
    #[serde(default)]
    pub devices_new: usize,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub triggered_by: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventRecord {
    pub id: String,
    /// device.new | device.back_online | device.offline | device.updated | device.ports | scan.completed | scan.failed | system | webhook.test | security | speedtest
    pub kind: String,
    /// info | success | warning | critical
    pub severity: String,
    pub title: String,
    pub message: String,
    #[serde(default)]
    pub device_id: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

fn default_schedule_kind() -> String {
    "scan".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    /// `scan` or `speedtest`.
    #[serde(default = "default_schedule_kind")]
    pub kind: String,
    /// Scan profile. Ignored for speed test schedules.
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub target: Option<String>,
    /// Interval in minutes (minimum 1). Used when `daily_time` is not set.
    pub interval_minutes: u64,
    /// Daily local time as `HH:MM`. When set, runs once a day instead of every interval.
    #[serde(default)]
    pub daily_time: Option<String>,
    /// Fixed UTC offset for `daily_time`; None means the agent's local time.
    #[serde(default)]
    pub utc_offset_minutes: Option<i32>,
    pub enabled: bool,
    pub created_at: i64,
    #[serde(default)]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub next_run_at: Option<i64>,
}

/// Parse `HH:MM` (24-hour clock) into (hour, minute).
pub fn parse_daily_time(value: &str) -> Option<(u32, u32)> {
    let (h, m) = value.trim().split_once(':')?;
    if h.len() > 2 || m.len() != 2 {
        return None;
    }
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

/// Next UTC timestamp (ms) for a daily `HH:MM` time in the given fixed UTC
/// offset, or the agent's local time when the offset is None.
pub fn next_daily_run_ms(
    daily_time: &str,
    utc_offset_minutes: Option<i32>,
    now_ms: i64,
) -> Option<i64> {
    use chrono::{Duration as ChronoDuration, FixedOffset, Local, NaiveTime, TimeZone};
    let (hour, minute) = parse_daily_time(daily_time)?;
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    if let Some(offset) = utc_offset_minutes {
        if !(-14 * 60..=14 * 60).contains(&offset) {
            return None;
        }
        let tz = FixedOffset::east_opt(offset * 60)?;
        let now_local = tz.timestamp_millis_opt(now_ms).single()?.naive_local();
        let mut target = now_local.date().and_time(time);
        if target <= now_local {
            target += ChronoDuration::days(1);
        }
        tz.from_local_datetime(&target)
            .earliest()
            .map(|dt| dt.timestamp_millis())
    } else {
        let now_local = Local.timestamp_millis_opt(now_ms).single()?.naive_local();
        let mut target = now_local.date().and_time(time);
        if target <= now_local {
            target += ChronoDuration::days(1);
        }
        Local
            .from_local_datetime(&target)
            .earliest()
            .map(|dt| dt.timestamp_millis())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Webhook {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub secret: Option<String>,
    /// Payload format: `json`, `slack`, `discord` or `ntfy`.
    #[serde(default = "default_webhook_format")]
    pub format: String,
    /// Event kinds to deliver. Empty = all event kinds.
    #[serde(default)]
    pub events: Vec<String>,
    pub enabled: bool,
    pub created_at: i64,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub last_triggered_at: Option<i64>,
}

fn default_webhook_format() -> String {
    "json".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebhookDelivery {
    pub id: String,
    pub webhook_id: String,
    pub event_kind: String,
    pub event_id: String,
    pub ok: bool,
    pub status: String,
    pub attempts: u32,
    pub duration_ms: u64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeedTestResult {
    pub id: String,
    pub created_at: i64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub ping_ms: f64,
    pub jitter_ms: f64,
    pub bytes_downloaded: u64,
    pub bytes_uploaded: u64,
    pub download_duration_ms: u64,
    pub upload_duration_ms: u64,
    pub server: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct InterfaceInfo {
    pub name: String,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub ipv4: Vec<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    #[serde(default)]
    pub cidr: Option<String>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub is_loopback: bool,
    #[serde(default)]
    pub is_private: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct WifiInfo {
    pub interface: String,
    pub ssid: String,
    #[serde(default)]
    pub signal_percent: Option<u8>,
    #[serde(default)]
    pub signal_dbm: Option<i32>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub security: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct NetworkInfo {
    pub hostname: String,
    pub os: String,
    pub os_label: String,
    pub arch: String,
    pub interfaces: Vec<InterfaceInfo>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
    #[serde(default)]
    pub public_ip_source: Option<String>,
    #[serde(default)]
    pub wifi: Option<WifiInfo>,
    #[serde(default)]
    pub primary_interface: Option<String>,
    #[serde(default)]
    pub primary_ip: Option<String>,
    #[serde(default)]
    pub subnet: Option<String>,
    #[serde(default)]
    pub local_mac: Option<String>,
    pub collected_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StunServerResult {
    pub server: String,
    #[serde(default)]
    pub mapped_address: Option<String>,
    #[serde(default)]
    pub local_address: Option<String>,
    #[serde(default)]
    pub response_from: Option<String>,
    #[serde(default)]
    pub rtt_ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StunReport {
    pub tested_at: i64,
    #[serde(default)]
    pub mapped_address: Option<String>,
    #[serde(default)]
    pub local_address: Option<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
    /// open_internet | cone_like | symmetric_like | udp_blocked | unknown
    pub nat_type: String,
    pub consistent_mapping: bool,
    pub note: String,
    pub servers: Vec<StunServerResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PortMappingResult {
    pub ok: bool,
    /// upnp | natpmp | none
    pub method: String,
    pub protocol: String,
    pub internal_port: u16,
    pub external_port: Option<u16>,
    pub external_ip: Option<String>,
    pub lifetime_secs: u32,
    pub message: String,
    #[serde(default)]
    pub url: Option<String>,
}

// ----- Tool requests / responses -----

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostRequest {
    pub host: String,
    #[serde(default)]
    pub count: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TracerouteRequest {
    pub host: String,
    #[serde(default)]
    pub max_hops: Option<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DnsRequest {
    pub name: String,
    /// A | AAAA | MX | TXT | NS | CNAME | ALL
    #[serde(default)]
    pub record_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PortScanRequest {
    pub host: String,
    #[serde(default)]
    pub ports: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub concurrency: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WhoisRequest {
    pub query: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WolRequest {
    pub mac: String,
    #[serde(default)]
    pub broadcast: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeedtestRequest {
    #[serde(default)]
    pub duration_secs: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolResult {
    pub ok: bool,
    pub summary: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PingResult {
    pub host: String,
    pub resolved_ip: Option<String>,
    pub sent: u32,
    pub received: u32,
    pub loss_percent: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub ttl: Option<u32>,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TracerouteHop {
    pub hop: u32,
    pub host: Option<String>,
    pub raw: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TracerouteResult {
    pub host: String,
    pub hops: Vec<TracerouteHop>,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DnsAnswer {
    pub record_type: String,
    pub value: String,
    #[serde(default)]
    pub ttl: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DnsResult {
    pub name: String,
    pub record_type: String,
    pub answers: Vec<DnsAnswer>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PortScanResult {
    pub host: String,
    pub resolved_ip: Option<String>,
    pub scanned: usize,
    pub duration_ms: u64,
    pub ports: Vec<PortInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WhoisResult {
    pub query: String,
    pub server: String,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayStatus {
    pub configured: bool,
    pub enabled: bool,
    pub connected: bool,
    pub relay_url: Option<String>,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub last_error: Option<String>,
    pub last_connected_at: Option<i64>,
    pub has_token: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GeneralSettings {
    pub network_name: String,
    pub default_profile: String,
    /// Delete scan history older than this many days. 0 keeps everything.
    pub scan_retention_days: u32,
    /// Delete events and device uptime history older than this many days. 0 keeps everything.
    pub event_retention_days: u32,
    /// Delete speed tests older than this many days. 0 keeps everything.
    pub speedtest_retention_days: u32,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            network_name: "My Network".to_string(),
            default_profile: "balanced".to_string(),
            scan_retention_days: 0,
            event_retention_days: 0,
            speedtest_retention_days: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveEvent {
    /// e.g. scan.progress, scan.updated, event.created, device.updated, settings.updated, relay.updated
    pub kind: String,
    pub data: serde_json::Value,
    pub at: i64,
}

// ----- Cloud relay API models -----

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AgentMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub local_ips: Vec<String>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub subnet: Option<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
    #[serde(default)]
    pub stun_mapped: Option<String>,
    #[serde(default)]
    pub nat_type: Option<String>,
    #[serde(default)]
    pub device_count: Option<usize>,
}

impl AgentMeta {
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.hostname
        } else {
            &self.name
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayAgent {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub created_at: i64,
    #[serde(default)]
    pub last_seen_at: Option<i64>,
    #[serde(default)]
    pub connected_at: Option<i64>,
    #[serde(default)]
    pub meta: AgentMeta,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayEnrollResponse {
    pub agent: RelayAgent,
    /// Raw enrollment token. Returned once, never stored in plaintext.
    pub token: String,
    pub enroll_command: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTokenInfo {
    pub id: String,
    pub name: String,
    pub prefix: String,
    /// `full` (read and write) or `read` (GET only).
    #[serde(default = "default_token_scope")]
    pub scope: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
}

fn default_token_scope() -> String {
    "full".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiSessionInfo {
    pub id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BootstrapInfo {
    /// agent | relay
    pub mode: String,
    pub app_name: String,
    pub version: String,
    pub auth_enabled: bool,
    pub needs_setup: bool,
    pub authenticated: bool,
    #[serde(default)]
    pub user: Option<UserInfo>,
    pub features: FeatureFlags,
    /// True when the process was started with --no-auth.
    pub auth_disabled: bool,
}
