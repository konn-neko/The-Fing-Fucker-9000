//! Port catalogue, service naming and heuristic device/OS identification.

use crate::model::{PortInfo, ScanProfile, ServiceInfo};
use std::collections::BTreeSet;

pub const TOP_PORTS: &[u16] = &[
    80, 443, 22, 445, 139, 3389, 8080, 53, 5357, 62078, 9100, 554, 8008, 8009, 21, 23, 25, 110,
    143, 993, 995, 3306, 5432, 6379, 27017, 5900, 8000, 8443, 8888, 3000, 5000, 631, 515, 548, 135,
    111, 389, 636, 873, 2049, 1433, 1521, 1883, 2375, 2376, 3478, 5060, 5222, 5353, 5432, 5555,
    5672, 5985, 5986, 6443, 7000, 7547, 8001, 8081, 8123, 8554, 8883, 9000, 9090, 9200, 10000,
    11211, 15672, 25565, 32400, 49152, 49153, 49154, 49155, 49156, 49157, 51820, 12345, 161, 162,
    427, 497, 500, 623, 989, 990, 992, 1194, 1701, 1723, 1900, 2000, 2001, 2443, 3001, 3128, 3260,
    3268, 3269, 3372, 4000, 4040, 4443, 4444, 4500, 4567, 5001, 5061, 5080, 5228, 5269, 5280, 5347,
    5405, 5500, 5601, 5671, 5683, 6000, 6080, 6444, 6463, 6667, 6697, 7070, 7443, 7474, 7680, 7777,
    8006, 8032, 8042, 8060, 8086, 8088, 8090, 8161, 8181, 8200, 8222, 8300, 8388, 8444, 8500, 8880,
    8899, 8920, 8983, 9001, 9042, 9060, 9080, 9187, 9300, 9418, 9443, 9600, 9800, 9999, 10250,
    10255, 10257, 10259, 11212, 12000, 12345, 137, 138, 179, 220, 264, 289, 591, 593, 832, 981,
    1010, 1099, 1311, 2082, 2083, 2086, 2087, 2095, 2096, 2181, 2222, 2377, 2480, 2628, 2947,
    30000, 32768, 32769, 32770, 32771, 32772, 32773, 32774, 32775, 32776, 32777, 32778, 32779,
    32780, 32781, 32782, 32783, 32784, 32785, 40000, 44443, 47001, 50000, 50051, 51413, 60000,
];

/// Ports used only to decide whether an unpingable host is alive.
pub const LIVENESS_PORTS: &[u16] = &[
    80, 443, 22, 445, 139, 3389, 8080, 53, 5357, 62078, 9100, 554,
];

pub fn service_for_port(port: u16) -> &'static str {
    match port {
        20 | 21 => "ftp",
        22 => "ssh",
        23 => "telnet",
        25 => "smtp",
        53 => "dns",
        67 | 68 => "dhcp",
        80 => "http",
        81 => "http-alt",
        110 => "pop3",
        111 => "rpcbind",
        123 => "ntp",
        135 => "msrpc",
        137 => "netbios-ns",
        138 => "netbios-dgm",
        139 => "netbios-ssn",
        143 => "imap",
        161 | 162 => "snmp",
        179 => "bgp",
        389 => "ldap",
        427 => "svrloc",
        443 => "https",
        445 => "microsoft-ds",
        465 => "smtps",
        500 | 4500 => "ipsec-ike",
        514 => "syslog",
        515 => "printer",
        548 => "afp",
        554 => "rtsp",
        587 => "submission",
        623 => "ipmi",
        631 => "ipp",
        636 => "ldaps",
        873 => "rsync",
        989 | 990 => "ftps",
        993 => "imaps",
        995 => "pop3s",
        1080 => "socks",
        1194 => "openvpn",
        1433 => "mssql",
        1521 => "oracle",
        1701 => "l2tp",
        1723 => "pptp",
        1883 => "mqtt",
        1900 => "ssdp",
        2049 => "nfs",
        2181 => "zookeeper",
        2222 => "ssh-alt",
        2375 => "docker",
        2376 => "docker-tls",
        2377 => "docker-swarm",
        2443 => "https-alt",
        3000 => "http-alt",
        3128 => "squid-proxy",
        3260 => "iscsi",
        3306 => "mysql",
        3389 => "rdp",
        3478 => "stun",
        4040 => "http-alt",
        4443 => "https-alt",
        5000 => "upnp-http",
        5060 => "sip",
        5061 => "sips",
        5222 => "xmpp",
        5269 => "xmpp-server",
        5353 => "mdns",
        5357 => "ws-discovery",
        5432 => "postgresql",
        5555 => "adb",
        5672 => "amqp",
        5900 => "vnc",
        5985 => "winrm",
        5986 => "winrm-tls",
        6379 => "redis",
        6443 => "kubernetes-api",
        7000 => "airplay",
        7547 => "tr-069",
        8000 => "http-alt",
        8006 => "proxmox",
        8008 => "chromecast",
        8009 => "chromecast",
        8080 => "http-proxy",
        8081 => "http-alt",
        8123 => "home-assistant",
        8200 => "http-alt",
        8443 => "https-alt",
        8554 => "rtsp-alt",
        8883 => "mqtt-tls",
        8888 => "http-alt",
        9000 => "http-alt",
        9090 => "cockpit",
        9100 => "jetdirect",
        9200 => "elasticsearch",
        9418 => "git",
        10000 => "webmin",
        11211 => "memcached",
        15672 => "rabbitmq-mgmt",
        25565 => "minecraft",
        27017 => "mongodb",
        32400 => "plex",
        49152..=49157 => "upnp",
        51820 => "wireguard",
        62078 => "iphone-sync",
        _ => "unknown",
    }
}

pub fn is_http_port(port: u16) -> bool {
    matches!(
        port,
        80 | 81
            | 443
            | 8000
            | 8001
            | 8006
            | 8008
            | 8080
            | 8081
            | 8088
            | 8123
            | 8443
            | 8888
            | 9000
            | 9090
            | 3000
            | 5000
            | 5001
            | 5601
            | 7000
            | 7547
            | 8200
            | 9080
            | 10000
    )
}

pub fn is_https_port(port: u16) -> bool {
    matches!(port, 443 | 8443 | 4443 | 9443 | 5986 | 6443)
}

/// Parse a port spec: `none`, `top:N`, or comma-separated ports/ranges.
pub fn parse_port_spec(spec: &str) -> Result<Vec<u16>, String> {
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    if let Some(rest) = spec.strip_prefix("top:") {
        let n: usize = rest
            .trim()
            .parse()
            .map_err(|_| format!("invalid top ports count '{rest}'"))?;
        if n == 0 || n > TOP_PORTS.len() {
            return Err(format!("top ports count must be 1..={}", TOP_PORTS.len()));
        }
        let mut seen = BTreeSet::new();
        let ports: Vec<u16> = TOP_PORTS
            .iter()
            .copied()
            .take(n)
            .filter(|p| seen.insert(*p))
            .collect();
        return Ok(ports);
    }
    let mut ports: BTreeSet<u16> = BTreeSet::new();
    for raw in spec.split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some((a, b)) = raw.split_once('-') {
            let a: u16 = a
                .trim()
                .parse()
                .map_err(|_| format!("invalid port range '{raw}'"))?;
            let b: u16 = b
                .trim()
                .parse()
                .map_err(|_| format!("invalid port range '{raw}'"))?;
            if a == 0 || b == 0 || a > b {
                return Err(format!("invalid port range '{raw}'"));
            }
            for p in a..=b {
                ports.insert(p);
            }
        } else {
            let p: u16 = raw.parse().map_err(|_| format!("invalid port '{raw}'"))?;
            if p == 0 {
                return Err("port 0 is not valid".into());
            }
            ports.insert(p);
        }
        if ports.len() > 65535 {
            return Err("too many ports".into());
        }
    }
    if ports.is_empty() {
        return Err("port list is empty".into());
    }
    Ok(ports.into_iter().collect())
}

/// Resolve which ports a profile scans, applying feature flags.
pub fn profile_ports(
    profile: &ScanProfile,
    port_scanning_enabled: bool,
) -> Result<Vec<u16>, String> {
    if !port_scanning_enabled {
        return Ok(Vec::new());
    }
    parse_port_spec(&profile.ports)
}

pub fn describe_mdns_service(service_type: &str) -> (String, String) {
    let trimmed = service_type.trim_end_matches('.').to_ascii_lowercase();
    let label = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed.as_str())
        .trim_start_matches('_');
    let (kind, name) = match label {
        "http" => ("web", "Web interface"),
        "https" => ("web", "Secure web interface"),
        "workstation" => ("computer", "Workstation"),
        "googlecast" => ("cast", "Google Cast"),
        "airplay" => ("apple", "AirPlay"),
        "raop" => ("speaker", "AirPlay audio"),
        "printer" | "ipp" | "ipps" | "pdl-datastream" | "uscan" | "scanner" | "privet" => {
            ("printer", "Printer")
        }
        "ssh" | "sftp-ssh" => ("remote", "SSH"),
        "smb" | "nfs" | "ftp" => ("storage", "File sharing"),
        "device-info" => ("apple", "Apple device info"),
        "companion-link" => ("apple", "Apple Continuity"),
        "apple-mobdev2" => ("apple", "Apple mobile device"),
        "hap" | "homekit" => ("smart-home", "HomeKit accessory"),
        "spotify-connect" => ("speaker", "Spotify Connect"),
        "amzn-wplay" => ("cast", "Amazon device"),
        "androidtvremote2" => ("tv", "Android TV remote"),
        "sonos" => ("speaker", "Sonos"),
        "sleep-proxy" => ("apple", "Sleep proxy"),
        "rfb" => ("remote", "Screen sharing (VNC)"),
        "daap" | "dacp" => ("media", "Music sharing"),
        "plexmediasvr" => ("media", "Plex Media Server"),
        "adisk" => ("storage", "Apple time capsule disk"),
        "telnet" => ("remote", "Telnet"),
        "snmp" => ("service", "SNMP"),
        "rdp" => ("remote", "Remote Desktop"),
        "afpovertcp" => ("storage", "Apple file sharing"),
        "eppc" | "net-assistant" => ("apple", "Apple remote management"),
        "miio" => ("iot", "Xiaomi IoT device"),
        "esphomelib" => ("iot", "ESPHome device"),
        "volumio" => ("speaker", "Volumio player"),
        "matter" | "matterc" => ("smart-home", "Matter device"),
        other => return ("service".into(), humanize_label(other)),
    };
    (kind.into(), name.into())
}

fn humanize_label(label: &str) -> String {
    let cleaned = label.replace(['_', '-'], " ");
    let mut chars = cleaned.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Service".to_string(),
    }
}

pub struct ClassifyInput<'a> {
    pub vendor: Option<&'a str>,
    pub hostname: Option<&'a str>,
    pub model: Option<&'a str>,
    pub http_title: Option<&'a str>,
    pub services: &'a [ServiceInfo],
    pub ports: &'a [PortInfo],
    pub is_gateway: bool,
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Classify a device into a friendly type and make a best-effort OS guess.
pub fn classify_device(input: &ClassifyInput<'_>) -> (String, Option<String>) {
    let vendor = input.vendor.unwrap_or("").to_ascii_lowercase();
    let hostname = input.hostname.unwrap_or("").to_ascii_lowercase();
    let model = input.model.unwrap_or("").to_ascii_lowercase();
    let title = input.http_title.unwrap_or("").to_ascii_lowercase();
    let mut txt_text = String::new();
    let mut service_names = String::new();
    let mut service_kinds: Vec<&str> = Vec::new();
    for s in input.services {
        service_kinds.push(s.kind.as_str());
        service_names.push_str(&s.name.to_ascii_lowercase());
        service_names.push(' ');
        if let Some(m) = &s.model {
            txt_text.push_str(&m.to_ascii_lowercase());
            txt_text.push(' ');
        }
        if let Some(m) = &s.manufacturer {
            txt_text.push_str(&m.to_ascii_lowercase());
            txt_text.push(' ');
        }
        for (k, v) in &s.txt {
            txt_text.push_str(&k.to_ascii_lowercase());
            txt_text.push('=');
            txt_text.push_str(&v.to_ascii_lowercase());
            txt_text.push(' ');
        }
    }
    let ports: Vec<u16> = input.ports.iter().map(|p| p.port).collect();
    let has_port = |p: u16| ports.contains(&p);
    let text = format!("{vendor} | {hostname} | {model} | {title} | {service_names} | {txt_text}");

    let mdns_hints = input.services.iter().any(|s| {
        s.kind == "apple"
            || s.name.to_ascii_lowercase().contains("apple")
            || s.name.to_ascii_lowercase().contains("airplay")
    });

    // ---- OS guess first (used by some type rules) ----
    let mut os: Option<String> = None;
    if contains_any(
        &text,
        &[
            "iphone",
            "ipad",
            "ipod",
            "ios ",
            "apple mobile",
            "apple-mobdev",
            "iphone-sync",
        ],
    ) || has_port(62078)
    {
        os = Some("iOS / iPadOS".into());
    } else if contains_any(
        &text,
        &[
            "macbook",
            "imac",
            "mac mini",
            "mac studio",
            "mac pro",
            "macos",
            "os x",
            "darwin",
        ],
    ) {
        os = Some("macOS".into());
    } else if contains_any(&text, &["apple tv", "appletv", "tvos"]) && mdns_hints {
        os = Some("tvOS".into());
    } else if contains_any(
        &text,
        &[
            "android",
            "galaxy",
            "pixel",
            "sm-g",
            "sm-a",
            "sm-s",
            "oneplus",
            "redmi",
            "xiaomi",
            "poco",
            "huawei",
            "honor",
            "oppo",
            "vivo",
            "realme",
            "chromecast",
            "google tv",
            "fire tv",
            "firetv",
            "androidtv",
            "android tv",
            "bravia",
            "nvidia shield",
            "chromebook",
            "chrome os",
        ],
    ) {
        if contains_any(&text, &["chromebook", "chrome os"]) {
            os = Some("ChromeOS".into());
        } else {
            os = Some("Android".into());
        }
    } else if contains_any(
        &text,
        &[
            "windows",
            "win32",
            "win64",
            "microsoft",
            "msft",
            "xbox",
            "surface",
            "thinkpad",
            "ideapad",
            "inspiron",
            "optiplex",
            "latitude",
            "elitebook",
            "probook",
            "windows nt",
        ],
    ) || (has_port(3389) && !contains_any(&vendor, &["linux", "synology", "qnap"]))
    {
        os = Some("Windows".into());
    } else if contains_any(
        &text,
        &[
            "openwrt", "dd-wrt", "routeros", "mikrotik", "fritz", "unifi", "pfsense", "opnsense",
            "edgeos", "router", "gateway", "airware", "tomato", "merlin",
        ],
    ) {
        os = Some("Network OS".into());
    } else if contains_any(
        &text,
        &[
            "linux",
            "ubuntu",
            "debian",
            "raspbian",
            "raspberry",
            "synology",
            "diskstation",
            "dsm",
            "qnap",
            "pihole",
            "pi-hole",
            "home assistant",
            "homeassistant",
            "proxmox",
            "truenas",
            "freenas",
            "unraid",
            "esphome",
            "tasmota",
            "sonos",
            "plex",
        ],
    ) {
        os = Some("Linux".into());
    } else if contains_any(&text, &["playstation", "ps4", "ps5"]) {
        os = Some("PlayStation OS".into());
    } else if contains_any(&text, &["nintendo switch", "nintendo"]) {
        os = Some("Horizon OS".into());
    } else if vendor.contains("apple") {
        let _ = mdns_hints;
        os = Some("Apple device".into());
    }

    // ---- Device type ----
    let mut kind = "unknown".to_string();

    if input.is_gateway
        || contains_any(
            &vendor,
            &[
                "tp-link",
                "netgear",
                "ubiquiti",
                "mikrotik",
                "d-link",
                "linksys",
                "eero",
                "fritz",
                "arris",
                "technicolor",
                "calix",
                "actiontec",
                "zyxel",
                "ruckus",
                "cambium",
                "juniper",
                "aruba",
                "meraki",
                "extreme networks",
                "avm gmbh",
                "sagemcom",
                "sercomm",
                "huawei technologies",
            ],
        )
        || contains_any(
            &hostname,
            &[
                "router",
                "gateway",
                "openwrt",
                "unifi",
                "fritz.box",
                "pfsense",
                "opnsense",
                "access point",
                "repeater",
                "extender",
            ],
        )
    {
        kind = "router".into();
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "printer",
                "laserjet",
                "deskjet",
                "officejet",
                "envy ",
                "epson",
                "brother",
                "canon ",
                "pixma",
                "imageclass",
                "xerox",
                "kyocera",
                "ricoh",
                "lexmark",
                "labelwriter",
                "dymo",
                "zebra ",
                "hp ",
                "hewlett-packard",
                "hewlett packard",
            ],
        ) || has_port(9100)
            || has_port(515)
            || has_port(631)
            || service_kinds.contains(&"printer"))
    {
        // "hp" is common in other product lines; require a printer signal or port.
        let printer_signal = contains_any(
            &text,
            &[
                "printer",
                "laserjet",
                "deskjet",
                "officejet",
                "epson",
                "brother",
                "pixma",
                "imageclass",
                "xerox",
                "kyocera",
                "ricoh",
                "lexmark",
                "labelwriter",
                "dymo",
            ],
        ) || has_port(9100)
            || has_port(515)
            || has_port(631)
            || service_kinds.contains(&"printer")
            || (vendor.contains("hewlett") && (has_port(80) || has_port(443)))
            || (vendor == "seiko epson corporation");
        if printer_signal {
            kind = "printer".into();
        }
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "camera",
                "ipcam",
                "ip cam",
                "hikvision",
                "dahua",
                "reolink",
                "amcrest",
                "foscam",
                "axis communications",
                "arlo",
                "wyze cam",
                "doorbell",
                "webcam",
                "nest cam",
                "unifi protect",
                "g4 bullet",
                "eufy security",
            ],
        ) || (has_port(554) && contains_any(&text, &["cam", "cctv", "nvr", "dvr"])))
    {
        kind = "camera".into();
    }

    if kind == "unknown"
        && (service_kinds.contains(&"tv")
            || contains_any(
                &text,
                &[
                    "apple tv",
                    "appletv",
                    "chromecast",
                    "google tv",
                    "android tv",
                    "fire tv",
                    "firetv",
                    "roku",
                    "smart tv",
                    "smarttv",
                    "bravia",
                    "nvidia shield",
                    "mi box",
                    "formuler",
                    "webos tv",
                    "samsung tv",
                    "tizen",
                    "hbbtv",
                ],
            )
            || (contains_any(&text, &["tv", "television"]) && !contains_any(&text, &["tv remote"])))
    {
        kind = "tv".into();
    }

    if kind == "unknown"
        && (service_kinds.contains(&"speaker")
            || contains_any(
                &text,
                &[
                    "sonos",
                    "homepod",
                    "echo dot",
                    "echo show",
                    "echo studio",
                    "amazon echo",
                    "alexa",
                    "speaker",
                    "soundbar",
                    "bose ",
                    "jbl ",
                    "denon",
                    "yamaha",
                    "heos",
                    "musiccast",
                    "volumio",
                    "wiim",
                    "room audio",
                ],
            ))
    {
        kind = "speaker".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "playstation",
                "ps4",
                "ps5",
                "xbox",
                "nintendo switch",
                "nintendo",
                "steam deck",
            ],
        )
    {
        kind = "console".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "ipad",
                "tablet",
                "galaxy tab",
                "sm-t",
                "sm-x",
                "kindle",
                "fire hd",
                "pixel c",
                "matepad",
                "tab ",
            ],
        )
    {
        kind = "tablet".into();
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "iphone",
                "android phone",
                "pixel ",
                "galaxy s",
                "sm-g",
                "sm-a",
                "sm-s",
                "oneplus",
                "redmi",
                "poco ",
                "moto g",
                "motorola",
                "phone",
                "mobile",
                "apple mobile",
                "apple-mobdev",
            ],
        ) || has_port(62078)
            || input
                .services
                .iter()
                .any(|s| s.name.to_ascii_lowercase().contains("apple mobile device")))
    {
        kind = "phone".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "watch",
                "wear os",
                "apple watch",
                "fitbit",
                "garmin",
                "wearable",
            ],
        )
    {
        kind = "wearable".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "nas",
                "synology",
                "diskstation",
                "qnap",
                "freenas",
                "truenas",
                "unraid",
                "openmediavault",
                "terramaster",
                "my cloud",
                "file server",
                "time capsule",
            ],
        )
    {
        kind = "nas".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "server",
                "proxmox",
                "esxi",
                "vcenter",
                "portainer",
                "docker",
                "kubernetes",
                "unraid",
                "home assistant",
                "homeassistant",
                "pi-hole",
                "pihole",
            ],
        )
    {
        kind = "server".into();
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "macbook",
                "thinkpad",
                "laptop",
                "notebook",
                "ideapad",
                "inspiron",
                "xps ",
                "surface laptop",
                "elitebook",
                "probook",
                "zenbook",
                "vivobook",
                "chromebook",
                "latitude",
            ],
        ) || (vendor.contains("apple") && contains_any(&text, &["macbook"])))
    {
        kind = "laptop".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "desktop",
                "imac",
                "mac mini",
                "mac studio",
                "mac pro",
                "optiplex",
                "thinkcentre",
                "precision",
                "workstation",
                "raspberry pi",
                "raspberry",
            ],
        )
    {
        kind = "desktop".into();
    }

    if kind == "unknown"
        && contains_any(
            &text,
            &[
                "hue ",
                "philips",
                "smartthings",
                "tuya",
                "shelly",
                "tasmota",
                "espressif",
                "esp32",
                "esp8266",
                "nest thermostat",
                "ecobee",
                "thermostat",
                "smart plug",
                "smart bulb",
                "tradfri",
                "aqara",
                "zigbee",
                "matter",
                "homekit",
                "smart-home",
                "smart home",
                "homey",
                "hubitat",
            ],
        )
    {
        kind = "smart-home".into();
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "espressif",
                "realtek semiconductor",
                "tuya",
                "sonoff",
                "wemos",
                "particle",
                "iot",
                "shelly",
                "tasmota",
                "wyze",
                "eufy",
                "switchbot",
            ],
        ) || service_kinds.contains(&"iot")
            || service_kinds.contains(&"smart-home"))
    {
        kind = "iot".into();
    }

    if kind == "unknown"
        && (contains_any(
            &text,
            &[
                "windows",
                "linux",
                "ubuntu",
                "debian",
                "desktop",
                "computer",
                "workstation",
            ],
        ) || has_port(3389)
            || has_port(445)
            || (has_port(139) && (has_port(22) || has_port(80) || has_port(443)))
            || (contains_any(
                &vendor,
                &[
                    "dell",
                    "lenovo",
                    "hp inc",
                    "hewlett-packard",
                    "asustek",
                    "asrock",
                    "micro-star",
                    "gigabyte",
                    "intel corporation",
                    "framework",
                ],
            )))
    {
        kind = "computer".into();
    }

    if kind == "unknown"
        && (contains_any(
            &vendor,
            &[
                "apple",
                "samsung electronics",
                "google",
                "xiaomi",
                "huawei",
                "lg electronics",
                "sony",
                "amazon technologies",
                "roku",
                "vizio",
                "hisense",
                "tcl",
                "motorola",
                "oneplus",
                "oppo",
                "vivo",
                "nothing technology",
            ],
        ) || mdns_hints)
    {
        // A known consumer vendor with no stronger hint: keep it as a general
        // personal device instead of pretending to know the exact form factor.
        kind = if vendor.contains("samsung") || vendor.contains("lg electronics") {
            "iot".into()
        } else {
            "unknown".into()
        };
    }

    if kind == "unknown" && contains_any(&vendor, &["espressif", "tuya", "itead"]) {
        kind = "iot".into();
    }

    (kind, os)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classify(vendor: &str, hostname: &str, is_gateway: bool) -> (String, Option<String>) {
        classify_device(&ClassifyInput {
            vendor: Some(vendor),
            hostname: Some(hostname),
            model: None,
            http_title: None,
            services: &[],
            ports: &[],
            is_gateway,
        })
    }

    #[test]
    fn parses_port_specs() {
        assert!(parse_port_spec("none").unwrap().is_empty());
        assert_eq!(parse_port_spec("top:3").unwrap(), vec![80, 443, 22]);
        assert_eq!(
            parse_port_spec("22,80,443,8000-8002").unwrap(),
            vec![22, 80, 443, 8000, 8001, 8002]
        );
        assert!(parse_port_spec("9000-8000").is_err());
        assert!(parse_port_spec("abc").is_err());
        assert!(parse_port_spec("0").is_err());
    }

    #[test]
    fn classifies_common_devices() {
        assert_eq!(classify("Apple, Inc.", "iphone", false).0, "phone");
        assert_eq!(classify("Apple, Inc.", "MacBook-Pro", false).0, "laptop");
        assert_eq!(
            classify("Synology Incorporated", "diskstation", false).0,
            "nas"
        );
        assert_eq!(
            classify("Espressif Inc.", "esp-abc123", false).0,
            "smart-home"
        );
        assert_eq!(classify("TP-Link", "home", true).0, "router");
        assert_eq!(
            classify("Seiko Epson Corporation", "EPSON123", false).0,
            "printer"
        );
    }

    #[test]
    fn describes_services() {
        assert_eq!(
            describe_mdns_service("_googlecast._tcp.local.").1,
            "Google Cast"
        );
        assert_eq!(describe_mdns_service("_weird._tcp.local").0, "service");
    }
}
