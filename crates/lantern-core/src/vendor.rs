//! MAC address vendor lookup backed by the bundled IEEE OUI/MA-L/MA-M/MA-S registry.

use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

static OUI_GZ: &[u8] = include_bytes!("../assets/oui.tsv.gz");
static OUI: OnceLock<HashMap<String, String>> = OnceLock::new();

fn database() -> &'static HashMap<String, String> {
    OUI.get_or_init(|| {
        let mut map = HashMap::with_capacity(45_000);
        let decoder = GzDecoder::new(OUI_GZ);
        let mut text = String::new();
        if decoder
            .take(16 * 1024 * 1024)
            .read_to_string(&mut text)
            .is_err()
        {
            return map;
        }
        for line in text.lines() {
            if let Some((prefix, vendor)) = line.split_once('\t') {
                map.insert(prefix.to_ascii_uppercase(), vendor.to_string());
            }
        }
        map
    })
}

pub fn database_size() -> usize {
    database().len()
}

/// Normalize a MAC address to lowercase colon-separated form.
pub fn normalize_mac(input: &str) -> Option<String> {
    let hex: String = input
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let hex = if hex.len() == 12 {
        hex
    } else if hex.len() == 16 {
        // cisco style: aabb.ccdd.eeff -> 12 hex digits
        hex
    } else {
        return None;
    };
    if hex.len() != 12 {
        return None;
    }
    let bytes: Vec<&str> = (0..12).step_by(2).map(|i| &hex[i..i + 2]).collect();
    Some(bytes.join(":"))
}

/// Returns the upper-case hex prefix (no separators) of a normalized MAC.
pub fn mac_hex(mac: &str) -> Option<String> {
    let hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex.len() == 12 {
        Some(hex)
    } else {
        None
    }
}

/// True when the MAC has the locally-administered bit set (randomized/private).
pub fn is_randomized_mac(mac: &str) -> bool {
    mac_hex(mac)
        .and_then(|h| u8::from_str_radix(&h[..2], 16).ok())
        .map(|b| b & 0x02 != 0)
        .unwrap_or(false)
}

pub fn is_multicast_mac(mac: &str) -> bool {
    mac_hex(mac)
        .and_then(|h| u8::from_str_radix(&h[..2], 16).ok())
        .map(|b| b & 0x01 != 0)
        .unwrap_or(false)
}

pub fn lookup_vendor(mac: &str) -> Option<String> {
    if is_randomized_mac(mac) {
        return None;
    }
    let hex = mac_hex(mac)?;
    let db = database();
    // Longest prefix first: MA-S (9), MA-M (7), MA-L (6).
    for len in [9usize, 7, 6] {
        if hex.len() >= len {
            if let Some(v) = db.get(&hex[..len]) {
                return Some(v.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_mac_formats() {
        assert_eq!(
            normalize_mac("AA-BB-CC-DD-EE-FF").as_deref(),
            Some("aa:bb:cc:dd:ee:ff")
        );
        assert_eq!(
            normalize_mac("aabb.ccdd.eeff").as_deref(),
            Some("aa:bb:cc:dd:ee:ff")
        );
        assert_eq!(normalize_mac("nope"), None);
    }

    #[test]
    fn database_is_loaded() {
        assert!(database_size() > 30_000);
        assert!(lookup_vendor("00:00:0c:11:22:33").is_some());
    }

    #[test]
    fn randomized_macs_have_no_vendor() {
        // 02:... has the locally administered bit set.
        assert!(is_randomized_mac("02:11:22:33:44:55"));
        assert_eq!(lookup_vendor("02:11:22:33:44:55"), None);
    }
}
