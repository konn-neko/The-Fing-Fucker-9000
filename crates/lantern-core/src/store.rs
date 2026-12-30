//! SQLite persistence. One small database file holds devices, scans, events,
//! custom profiles, schedules, webhooks, speed tests, settings and relay state.

use crate::model::{
    now_ms, Device, DevicePatch, EventRecord, PortInfo, ScanProfile, ScanRecord, Schedule,
    SpeedTestResult, Webhook, WebhookDelivery,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub struct Db {
    conn: Mutex<Connection>,
}

#[derive(Debug, Default)]
pub struct MergeOutcome {
    pub new_devices: Vec<Device>,
    pub back_online: Vec<Device>,
    pub offline: Vec<Device>,
    /// Known devices with newly opened ports or services since the last scan.
    pub port_changes: Vec<PortChange>,
    pub total: usize,
    pub online: usize,
}

#[derive(Clone, Debug)]
pub struct PortChange {
    pub device: Device,
    pub added_ports: Vec<PortInfo>,
}

fn map_err(e: rusqlite::Error) -> String {
    e.to_string()
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create data dir: {e}"))?;
        }
        let conn = Connection::open(path).map_err(map_err)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(map_err)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init()?;
        Ok(db)
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn init(&self) -> Result<(), String> {
        let conn = self.lock();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            CREATE TABLE IF NOT EXISTS devices (
                id TEXT PRIMARY KEY,
                first_seen INTEGER NOT NULL,
                last_seen INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS scans (
                id TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS events (
                id TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL,
                read INTEGER NOT NULL DEFAULT 0,
                kind TEXT NOT NULL,
                severity TEXT NOT NULL,
                device_id TEXT,
                data TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_events_created ON events(created_at DESC);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS profiles (
                id TEXT PRIMARY KEY,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS schedules (
                id TEXT PRIMARY KEY,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS webhooks (
                id TEXT PRIMARY KEY,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS speedtests (
                id TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                username TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                role TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sessions (
                token_hash TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS api_tokens (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                name TEXT NOT NULL,
                prefix TEXT NOT NULL,
                token_hash TEXT NOT NULL UNIQUE,
                scope TEXT NOT NULL DEFAULT 'full',
                expires_at INTEGER,
                created_at INTEGER NOT NULL,
                last_used_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS relay_agents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                token_hash TEXT NOT NULL UNIQUE,
                created_at INTEGER NOT NULL,
                last_seen_at INTEGER,
                meta TEXT NOT NULL DEFAULT '{}'
            );
            CREATE TABLE IF NOT EXISTS webhook_deliveries (
                id TEXT PRIMARY KEY,
                webhook_id TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_hook ON webhook_deliveries(webhook_id, created_at DESC);
            CREATE TABLE IF NOT EXISTS device_status_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id TEXT NOT NULL,
                online INTEGER NOT NULL,
                ts INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_device_status_device ON device_status_history(device_id, ts);
            "#,
        )
        .map_err(map_err)?;
        // Older databases do not have the token hardening columns yet.
        Self::ensure_column(&conn, "api_tokens", "scope", "TEXT NOT NULL DEFAULT 'full'");
        Self::ensure_column(&conn, "api_tokens", "expires_at", "INTEGER");
        Ok(())
    }

    fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) {
        let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
            return;
        };
        let exists = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .ok()
            .map(|rows| rows.flatten().any(|c| c == column))
            .unwrap_or(false);
        if !exists {
            let _ = conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"));
        }
    }

    // ------------------------------------------------------------------ devices

    fn query_devices(conn: &Connection) -> Result<Vec<Device>, String> {
        let mut stmt = conn
            .prepare("SELECT data FROM devices ORDER BY last_seen DESC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows {
            let text = row.map_err(map_err)?;
            match serde_json::from_str::<Device>(&text) {
                Ok(d) => out.push(d),
                Err(e) => tracing::warn!("skipping corrupt device row: {e}"),
            }
        }
        Ok(out)
    }

    pub fn list_devices(&self) -> Result<Vec<Device>, String> {
        let conn = self.lock();
        Self::query_devices(&conn)
    }

    pub fn get_device(&self, id: &str) -> Result<Option<Device>, String> {
        let conn = self.lock();
        Self::get_device_locked(&conn, id)
    }

    fn get_device_locked(conn: &Connection, id: &str) -> Result<Option<Device>, String> {
        let text: Option<String> = conn
            .query_row("SELECT data FROM devices WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(map_err)?;
        match text {
            Some(t) => serde_json::from_str::<Device>(&t)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn save_device_locked(conn: &Connection, device: &Device) -> Result<(), String> {
        let data = serde_json::to_string(device).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO devices (id, first_seen, last_seen, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET first_seen = excluded.first_seen, last_seen = excluded.last_seen, data = excluded.data",
            params![device.id, device.first_seen, device.last_seen, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn delete_device(&self, id: &str) -> Result<(), String> {
        let conn = self.lock();
        conn.execute("DELETE FROM devices WHERE id = ?1", params![id])
            .map_err(map_err)?;
        conn.execute(
            "DELETE FROM device_status_history WHERE device_id = ?1",
            params![id],
        )
        .map_err(map_err)?;
        Ok(())
    }

    /// Status transitions for a device. Includes the last transition at or
    /// before `since_ms` so the starting state is known.
    pub fn device_status_history(
        &self,
        device_id: &str,
        since_ms: i64,
    ) -> Result<Vec<(i64, bool)>, String> {
        let conn = self.lock();
        let mut out: Vec<(i64, bool)> = Vec::new();
        let baseline: Option<(i64, i64)> = conn
            .query_row(
                "SELECT ts, online FROM device_status_history WHERE device_id = ?1 AND ts <= ?2 ORDER BY ts DESC, id DESC LIMIT 1",
                params![device_id, since_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(map_err)?;
        if let Some((ts, online)) = baseline {
            out.push((ts, online != 0));
        }
        let mut stmt = conn
            .prepare("SELECT ts, online FROM device_status_history WHERE device_id = ?1 AND ts > ?2 ORDER BY ts ASC, id ASC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![device_id, since_ms], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(map_err)?;
        for row in rows.flatten() {
            out.push((row.0, row.1 != 0));
        }
        out.sort_by_key(|(ts, _)| *ts);
        Ok(out)
    }

    /// Apply the user-editable fields of a device patch.
    pub fn patch_device(&self, id: &str, patch: &DevicePatch) -> Result<Device, String> {
        let conn = self.lock();
        let mut device =
            Self::get_device_locked(&conn, id)?.ok_or_else(|| "device not found".to_string())?;
        if let Some(name) = &patch.name {
            let trimmed = name.trim();
            device.name = trimmed.chars().take(80).collect();
        }
        if patch.clear_type_override {
            device.type_override = None;
        }
        if let Some(t) = &patch.type_override {
            let t = t.trim().to_ascii_lowercase();
            if t.is_empty() {
                device.type_override = None;
            } else {
                const ALLOWED: &[&str] = &[
                    "phone",
                    "tablet",
                    "laptop",
                    "desktop",
                    "computer",
                    "router",
                    "nas",
                    "server",
                    "printer",
                    "camera",
                    "tv",
                    "speaker",
                    "console",
                    "iot",
                    "smart-home",
                    "wearable",
                    "unknown",
                ];
                if !ALLOWED.contains(&t.as_str()) {
                    return Err(format!("unknown device type '{t}'"));
                }
                device.type_override = Some(t);
            }
        }
        if let Some(t) = patch.trusted {
            device.trusted = t;
        }
        if let Some(f) = patch.favorite {
            device.favorite = f;
        }
        if let Some(i) = patch.ignored {
            device.ignored = i;
        }
        if let Some(n) = &patch.notes {
            device.notes = n.chars().take(4000).collect();
        }
        if let Some(tags) = &patch.tags {
            let mut clean: Vec<String> = Vec::new();
            for tag in tags {
                let tag = tag.trim().chars().take(24).collect::<String>();
                if !tag.is_empty()
                    && !clean.iter().any(|t| t.eq_ignore_ascii_case(&tag))
                    && clean.len() < 12
                {
                    clean.push(tag);
                }
            }
            device.tags = clean;
        }
        if let Some(icon) = &patch.custom_icon {
            device.custom_icon = icon.as_ref().map(|s| s.trim().chars().take(32).collect());
        }
        if let Some(color) = &patch.custom_color {
            device.custom_color = color.as_ref().and_then(|c| {
                let c = c.trim();
                if c.starts_with('#')
                    && c.len() <= 9
                    && c[1..].chars().all(|x| x.is_ascii_hexdigit())
                {
                    Some(c.to_string())
                } else {
                    None
                }
            });
        }
        Self::save_device_locked(&conn, &device)?;
        Ok(device)
    }

    fn insert_status(conn: &Connection, device_id: &str, online: bool, ts: i64) {
        let _ = conn.execute(
            "INSERT INTO device_status_history (device_id, online, ts) VALUES (?1, ?2, ?3)",
            params![device_id, if online { 1 } else { 0 }, ts],
        );
    }

    fn status_count(conn: &Connection, device_id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM device_status_history WHERE device_id = ?1",
            params![device_id],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    fn merge_duplicate_fields(merged: &mut Device, dup: &Device) {
        merged.first_seen = merged.first_seen.min(dup.first_seen);
        if merged.name.is_empty() {
            merged.name = dup.name.clone();
        }
        if merged.type_override.is_none() {
            merged.type_override = dup.type_override.clone();
        }
        if merged.trusted.is_none() {
            merged.trusted = dup.trusted;
        }
        merged.favorite |= dup.favorite;
        merged.ignored |= dup.ignored;
        if merged.notes.is_empty() {
            merged.notes = dup.notes.clone();
        }
        for tag in &dup.tags {
            if !merged.tags.contains(tag) {
                merged.tags.push(tag.clone());
            }
        }
        if merged.custom_icon.is_none() {
            merged.custom_icon = dup.custom_icon.clone();
        }
        if merged.custom_color.is_none() {
            merged.custom_color = dup.custom_color.clone();
        }
    }

    /// Fold an IP-keyed duplicate record into a MAC-keyed device: keep user
    /// fields, move events, drop the duplicate row and its status history.
    fn absorb_ip_duplicate(
        conn: &Connection,
        existing_by_id: &mut HashMap<String, Device>,
        merged: &mut Device,
        dup_key: &str,
    ) -> Result<(), String> {
        if let Some(dup) = existing_by_id.get(dup_key) {
            Self::merge_duplicate_fields(merged, dup);
        }
        conn.execute("DELETE FROM devices WHERE id = ?1", params![dup_key])
            .map_err(map_err)?;
        conn.execute(
            "UPDATE events SET device_id = ?1 WHERE device_id = ?2",
            params![merged.id, dup_key],
        )
        .map_err(map_err)?;
        conn.execute(
            "DELETE FROM device_status_history WHERE device_id = ?1",
            params![dup_key],
        )
        .map_err(map_err)?;
        existing_by_id.remove(dup_key);
        Ok(())
    }

    /// Merge observed scan devices with stored devices. Custom fields survive,
    /// IP-keyed devices are migrated to MAC keys, and missing devices go offline.
    pub fn apply_scan_devices(
        &self,
        observed: &[Device],
        mark_missing_offline: bool,
    ) -> Result<MergeOutcome, String> {
        let conn = self.lock();
        let existing = Self::query_devices(&conn)?;
        let mut existing_by_id: HashMap<String, Device> = HashMap::new();
        for d in existing {
            existing_by_id.insert(d.id.clone(), d);
        }
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut outcome = MergeOutcome::default();

        for obs in observed {
            let mut existing_key: Option<String> = None;
            if existing_by_id.contains_key(&obs.id) {
                existing_key = Some(obs.id.clone());
            }
            if existing_key.is_none() {
                if let Some(mac) = &obs.mac {
                    if let Some((k, _)) = existing_by_id.iter().find(|(_, d)| {
                        d.mac
                            .as_deref()
                            .map(|m| m.eq_ignore_ascii_case(mac))
                            .unwrap_or(false)
                    }) {
                        existing_key = Some(k.clone());
                    }
                }
            }
            if existing_key.is_none() {
                if let Some(ip) = &obs.ip {
                    // Match the stored device at this IP when either side has no
                    // MAC: IP-keyed records migrate to the MAC key, and a scan
                    // that could not read a MAC keeps the stored MAC and ID.
                    // Two different MACs at the same IP are different devices,
                    // so an observed MAC never matches another MAC here.
                    let at_ip = |d: &Device| d.ip.as_deref() == Some(ip.as_str());
                    let pick = if obs.mac.is_none() {
                        existing_by_id
                            .iter()
                            .find(|(_, d)| at_ip(d) && d.mac.is_some())
                    } else {
                        None
                    }
                    .or_else(|| {
                        existing_by_id
                            .iter()
                            .find(|(_, d)| at_ip(d) && (d.mac.is_none() || obs.mac.is_none()))
                    });
                    if let Some((k, _)) = pick {
                        existing_key = Some(k.clone());
                    }
                }
            }

            // A MAC-keyed device can have an old IP-keyed duplicate left by
            // scans that could not read the MAC. When this scan sees the MAC at
            // that address, or matches the MAC-keyed device without a MAC,
            // absorb the duplicate into the MAC-keyed device.
            let matched_has_mac = existing_key
                .as_ref()
                .and_then(|k| existing_by_id.get(k))
                .map(|d| d.mac.is_some())
                .unwrap_or(false);
            let duplicate_key: Option<String> = if obs.mac.is_some() || matched_has_mac {
                obs.ip.as_deref().and_then(|ip| {
                    existing_by_id
                        .iter()
                        .find(|(k, d)| {
                            Some(k.as_str()) != existing_key.as_deref()
                                && d.id.starts_with("ip:")
                                && d.mac.is_none()
                                && d.ip.as_deref() == Some(ip)
                        })
                        .map(|(k, _)| k.clone())
                })
            } else {
                None
            };

            let mut merged = obs.clone();
            let mut added_ports: Vec<PortInfo> = Vec::new();
            let old = existing_key.as_ref().and_then(|k| existing_by_id.get(k));
            if let Some(old) = old {
                merged.first_seen = old.first_seen.min(obs.first_seen);
                merged.name = old.name.clone();
                merged.type_override = old.type_override.clone();
                merged.trusted = old.trusted;
                merged.favorite = old.favorite;
                merged.ignored = old.ignored;
                merged.notes = old.notes.clone();
                merged.tags = old.tags.clone();
                merged.custom_icon = old.custom_icon.clone();
                merged.custom_color = old.custom_color.clone();
                if merged.mac.is_none() {
                    if let Some(mac) = &old.mac {
                        merged.id = old.id.clone();
                        merged.mac = Some(mac.clone());
                        merged.is_randomized_mac = old.is_randomized_mac;
                        if merged.vendor.is_none() {
                            merged.vendor = old.vendor.clone();
                        }
                    }
                }
                for p in &merged.open_ports {
                    if !old
                        .open_ports
                        .iter()
                        .any(|o| o.port == p.port && o.protocol == p.protocol)
                    {
                        added_ports.push(p.clone());
                    }
                }
            }
            if !added_ports.is_empty() {
                outcome.port_changes.push(PortChange {
                    device: merged.clone(),
                    added_ports,
                });
            }

            let existed = existing_key.is_some();
            let was_online = old.map(|d| d.online).unwrap_or(false);

            if let Some(dup_key) = &duplicate_key {
                Self::absorb_ip_duplicate(&conn, &mut existing_by_id, &mut merged, dup_key)?;
            }

            if let Some(old_key) = &existing_key {
                if old_key != &merged.id {
                    conn.execute("DELETE FROM devices WHERE id = ?1", params![old_key])
                        .map_err(map_err)?;
                    conn.execute(
                        "UPDATE events SET device_id = ?1 WHERE device_id = ?2",
                        params![merged.id, old_key],
                    )
                    .map_err(map_err)?;
                    conn.execute(
                        "UPDATE device_status_history SET device_id = ?1 WHERE device_id = ?2",
                        params![merged.id, old_key],
                    )
                    .map_err(map_err)?;
                    existing_by_id.remove(old_key);
                }
            }
            Self::save_device_locked(&conn, &merged)?;
            existing_by_id.insert(merged.id.clone(), merged.clone());
            seen_ids.insert(merged.id.clone());

            if !existed {
                outcome.new_devices.push(merged.clone());
                Self::insert_status(&conn, &merged.id, true, merged.last_seen);
            } else {
                if !was_online {
                    outcome.back_online.push(merged.clone());
                    Self::insert_status(&conn, &merged.id, true, merged.last_seen);
                } else if Self::status_count(&conn, &merged.id) == 0 {
                    // Start history for devices that predate uptime tracking.
                    Self::insert_status(&conn, &merged.id, true, merged.last_seen);
                }
            }
        }

        // Remove leftover IP-keyed duplicates when a MAC-keyed device exists at
        // the same address (for example devices that were offline in this scan).
        let stale_dups: Vec<(String, String)> = existing_by_id
            .iter()
            .filter(|(id, d)| !seen_ids.contains(*id) && d.id.starts_with("ip:") && d.mac.is_none())
            .filter_map(|(id, d)| {
                let ip = d.ip.as_deref()?;
                existing_by_id
                    .iter()
                    .find(|(_, other)| other.mac.is_some() && other.ip.as_deref() == Some(ip))
                    .map(|(mac_id, _)| (id.clone(), mac_id.clone()))
            })
            .collect();
        for (dup_id, mac_id) in stale_dups {
            let Some(mut target) = existing_by_id.get(&mac_id).cloned() else {
                continue;
            };
            Self::absorb_ip_duplicate(&conn, &mut existing_by_id, &mut target, &dup_id)?;
            Self::save_device_locked(&conn, &target)?;
            existing_by_id.insert(target.id.clone(), target);
        }

        if mark_missing_offline {
            let offline_ids: Vec<String> = existing_by_id
                .iter()
                .filter(|(id, d)| !seen_ids.contains(*id) && d.online)
                .map(|(id, _)| id.clone())
                .collect();
            let now = now_ms();
            for id in offline_ids {
                if let Some(d) = existing_by_id.get_mut(&id) {
                    d.online = false;
                    Self::save_device_locked(&conn, d)?;
                    Self::insert_status(&conn, &d.id, false, now);
                    outcome.offline.push(d.clone());
                }
            }
        }

        outcome.total = existing_by_id.len();
        outcome.online = existing_by_id.values().filter(|d| d.online).count();
        Ok(outcome)
    }

    /// Store a device from an import without scan-merge side effects.
    pub fn upsert_device(&self, device: &Device) -> Result<(), String> {
        let conn = self.lock();
        Self::save_device_locked(&conn, device)
    }

    // ------------------------------------------------------------------ scans

    pub fn save_scan(&self, scan: &ScanRecord) -> Result<(), String> {
        let data = serde_json::to_string(scan).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO scans (id, created_at, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET created_at = excluded.created_at, data = excluded.data",
            params![scan.id, scan.created_at, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn get_scan(&self, id: &str) -> Result<Option<ScanRecord>, String> {
        let conn = self.lock();
        let text: Option<String> = conn
            .query_row("SELECT data FROM scans WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(map_err)?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn list_scans(&self, limit: usize) -> Result<Vec<ScanRecord>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM scans ORDER BY created_at DESC LIMIT ?1")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500) as i64], |r| {
                r.get::<_, String>(0)
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows {
            let text = row.map_err(map_err)?;
            if let Ok(s) = serde_json::from_str::<ScanRecord>(&text) {
                out.push(s);
            }
        }
        Ok(out)
    }

    pub fn delete_scan(&self, id: &str) -> Result<(), String> {
        let conn = self.lock();
        conn.execute("DELETE FROM scans WHERE id = ?1", params![id])
            .map_err(map_err)?;
        Ok(())
    }

    /// Scans that were still queued/running when the process stopped are stale.
    pub fn mark_interrupted_scans(&self) -> Result<usize, String> {
        let scans = self.list_scans(200)?;
        let mut changed = 0usize;
        for mut s in scans {
            if s.status == "queued" || s.status == "running" {
                s.status = "failed".into();
                s.finished_at = Some(now_ms());
                s.error = Some("The agent stopped before this scan finished.".into());
                s.progress.message = "Interrupted by agent restart".into();
                self.save_scan(&s)?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    // ------------------------------------------------------------------ events

    pub fn insert_event(&self, ev: &EventRecord) -> Result<(), String> {
        let data = serde_json::to_string(ev).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO events (id, created_at, read, kind, severity, device_id, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                ev.id,
                ev.created_at,
                if ev.read { 1 } else { 0 },
                ev.kind,
                ev.severity,
                ev.device_id,
                data
            ],
        )
        .map_err(map_err)?;
        Ok(())
    }

    /// Insert or replace an event (used by backup import).
    pub fn upsert_event(&self, ev: &EventRecord) -> Result<(), String> {
        let data = serde_json::to_string(ev).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT OR REPLACE INTO events (id, created_at, read, kind, severity, device_id, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                ev.id,
                ev.created_at,
                if ev.read { 1 } else { 0 },
                ev.kind,
                ev.severity,
                ev.device_id,
                data
            ],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn list_events(
        &self,
        limit: usize,
        unread_only: bool,
        device_id: Option<&str>,
    ) -> Result<Vec<EventRecord>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM events ORDER BY created_at DESC, rowid DESC LIMIT ?1")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 1000) as i64], |r| {
                r.get::<_, String>(0)
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows {
            let text = row.map_err(map_err)?;
            let Ok(ev) = serde_json::from_str::<EventRecord>(&text) else {
                continue;
            };
            if unread_only && ev.read {
                continue;
            }
            if let Some(did) = device_id {
                if ev.device_id.as_deref() != Some(did) {
                    continue;
                }
            }
            out.push(ev);
            if out.len() >= limit.clamp(1, 1000) {
                break;
            }
        }
        Ok(out)
    }

    pub fn mark_event_read(&self, id: &str) -> Result<(), String> {
        let conn = self.lock();
        let ev = Self::get_event_locked(&conn, id)?.ok_or_else(|| "event not found".to_string())?;
        let mut ev = ev;
        ev.read = true;
        let data = serde_json::to_string(&ev).map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE events SET read = 1, data = ?1 WHERE id = ?2",
            params![data, id],
        )
        .map_err(map_err)?;
        Ok(())
    }

    fn get_event_locked(conn: &Connection, id: &str) -> Result<Option<EventRecord>, String> {
        let text: Option<String> = conn
            .query_row("SELECT data FROM events WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(map_err)?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn mark_all_events_read(&self) -> Result<usize, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT id, data FROM events WHERE read = 0")
            .map_err(map_err)?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(map_err)?
            .filter_map(|r| r.ok())
            .collect();
        let mut changed = 0;
        for (id, data) in rows {
            if let Ok(mut ev) = serde_json::from_str::<EventRecord>(&data) {
                ev.read = true;
                let new_data = serde_json::to_string(&ev).map_err(|e| e.to_string())?;
                conn.execute(
                    "UPDATE events SET read = 1, data = ?1 WHERE id = ?2",
                    params![new_data, id],
                )
                .map_err(map_err)?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub fn unread_event_count(&self) -> Result<usize, String> {
        let conn = self.lock();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM events WHERE read = 0", [], |r| {
                r.get(0)
            })
            .map_err(map_err)?;
        Ok(n as usize)
    }

    pub fn prune_events(&self, keep: usize) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY created_at DESC LIMIT ?1)",
            params![keep as i64],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn prune_scans_before(&self, cutoff_ms: i64) -> Result<usize, String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM scans WHERE created_at < ?1",
            params![cutoff_ms],
        )
        .map_err(map_err)
    }

    pub fn prune_events_before(&self, cutoff_ms: i64) -> Result<usize, String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM events WHERE created_at < ?1",
            params![cutoff_ms],
        )
        .map_err(map_err)
    }

    pub fn prune_speedtests_before(&self, cutoff_ms: i64) -> Result<usize, String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM speedtests WHERE created_at < ?1",
            params![cutoff_ms],
        )
        .map_err(map_err)
    }

    pub fn prune_status_history_before(&self, cutoff_ms: i64) -> Result<usize, String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM device_status_history WHERE ts < ?1",
            params![cutoff_ms],
        )
        .map_err(map_err)
    }

    pub fn prune_webhook_deliveries_before(&self, cutoff_ms: i64) -> Result<usize, String> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM webhook_deliveries WHERE created_at < ?1",
            params![cutoff_ms],
        )
        .map_err(map_err)
    }

    // ------------------------------------------------------------------ profiles

    pub fn list_custom_profiles(&self) -> Result<Vec<ScanProfile>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM profiles ORDER BY rowid ASC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for text in rows.flatten() {
            if let Ok(mut p) = serde_json::from_str::<ScanProfile>(&text) {
                p.builtin = false;
                out.push(p);
            }
        }
        Ok(out)
    }

    pub fn list_all_profiles(&self) -> Result<Vec<ScanProfile>, String> {
        let mut all = ScanProfile::builtin_profiles();
        all.extend(self.list_custom_profiles()?);
        Ok(all)
    }

    pub fn get_profile(&self, id: &str) -> Result<Option<ScanProfile>, String> {
        if let Some(p) = ScanProfile::builtin(id) {
            return Ok(Some(p));
        }
        let conn = self.lock();
        let text: Option<String> = conn
            .query_row(
                "SELECT data FROM profiles WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn save_profile(&self, profile: &ScanProfile) -> Result<(), String> {
        if ScanProfile::builtin(&profile.id).is_some() {
            return Err("built-in profiles cannot be overwritten; duplicate it instead".into());
        }
        let data = serde_json::to_string(profile).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO profiles (id, data) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![profile.id, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> Result<bool, String> {
        if ScanProfile::builtin(id).is_some() {
            return Err("built-in profiles cannot be deleted".into());
        }
        let conn = self.lock();
        let n = conn
            .execute("DELETE FROM profiles WHERE id = ?1", params![id])
            .map_err(map_err)?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------ schedules

    pub fn list_schedules(&self) -> Result<Vec<Schedule>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM schedules ORDER BY rowid ASC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            if let Ok(s) = serde_json::from_str::<Schedule>(&row) {
                out.push(s);
            }
        }
        Ok(out)
    }

    pub fn save_schedule(&self, s: &Schedule) -> Result<(), String> {
        let data = serde_json::to_string(s).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO schedules (id, data) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![s.id, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn delete_schedule(&self, id: &str) -> Result<bool, String> {
        let conn = self.lock();
        let n = conn
            .execute("DELETE FROM schedules WHERE id = ?1", params![id])
            .map_err(map_err)?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------ webhooks

    pub fn list_webhooks(&self) -> Result<Vec<Webhook>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM webhooks ORDER BY rowid ASC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            if let Ok(w) = serde_json::from_str::<Webhook>(&row) {
                out.push(w);
            }
        }
        Ok(out)
    }

    pub fn save_webhook(&self, w: &Webhook) -> Result<(), String> {
        let data = serde_json::to_string(w).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO webhooks (id, data) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![w.id, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn delete_webhook(&self, id: &str) -> Result<bool, String> {
        let conn = self.lock();
        let n = conn
            .execute("DELETE FROM webhooks WHERE id = ?1", params![id])
            .map_err(map_err)?;
        let _ = conn.execute(
            "DELETE FROM webhook_deliveries WHERE webhook_id = ?1",
            params![id],
        );
        Ok(n > 0)
    }

    pub fn insert_webhook_delivery(&self, d: &WebhookDelivery) -> Result<(), String> {
        let data = serde_json::to_string(d).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO webhook_deliveries (id, webhook_id, created_at, data) VALUES (?1, ?2, ?3, ?4)\n             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![d.id, d.webhook_id, d.created_at, data],
        )
        .map_err(map_err)?;
        // Keep a short history per webhook (latest 100 deliveries).
        let _ = conn.execute(
            "DELETE FROM webhook_deliveries WHERE webhook_id = ?1 AND id NOT IN (SELECT id FROM webhook_deliveries WHERE webhook_id = ?1 ORDER BY created_at DESC LIMIT 100)",
            params![d.webhook_id],
        );
        Ok(())
    }

    pub fn list_webhook_deliveries(
        &self,
        webhook_id: &str,
        limit: usize,
    ) -> Result<Vec<WebhookDelivery>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM webhook_deliveries WHERE webhook_id = ?1 ORDER BY created_at DESC LIMIT ?2")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![webhook_id, limit.clamp(1, 100) as i64], |r| {
                r.get::<_, String>(0)
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            if let Ok(d) = serde_json::from_str::<WebhookDelivery>(&row) {
                out.push(d);
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ speedtests

    pub fn insert_speedtest(&self, r: &SpeedTestResult) -> Result<(), String> {
        let data = serde_json::to_string(r).map_err(|e| e.to_string())?;
        let conn = self.lock();
        conn.execute(
            "INSERT INTO speedtests (id, created_at, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![r.id, r.created_at, data],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn list_speedtests(&self, limit: usize) -> Result<Vec<SpeedTestResult>, String> {
        let conn = self.lock();
        let mut stmt = conn
            .prepare("SELECT data FROM speedtests ORDER BY created_at DESC LIMIT ?1")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200) as i64], |r| {
                r.get::<_, String>(0)
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            if let Ok(s) = serde_json::from_str::<SpeedTestResult>(&row) {
                out.push(s);
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ settings

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.lock();
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(map_err)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(map_err)?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<(), String> {
        let conn = self.lock();
        conn.execute("DELETE FROM settings WHERE key = ?1", params![key])
            .map_err(map_err)?;
        Ok(())
    }

    pub fn get_setting_json<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
    ) -> Result<Option<T>, String> {
        match self.get_setting(key)? {
            Some(v) => serde_json::from_str::<T>(&v)
                .map(Some)
                .map_err(|e| format!("invalid stored JSON for {key}: {e}")),
            None => Ok(None),
        }
    }

    pub fn set_setting_json<T: serde::Serialize>(
        &self,
        key: &str,
        value: &T,
    ) -> Result<(), String> {
        let s = serde_json::to_string(value).map_err(|e| e.to_string())?;
        self.set_setting(key, &s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_device(id: &str, ip: &str, mac: Option<&str>, online: bool) -> Device {
        Device {
            id: id.into(),
            mac: mac.map(|m| m.to_string()),
            ip: Some(ip.into()),
            ipv6: vec![],
            hostname: Some("host".into()),
            name: String::new(),
            vendor: Some("Test Vendor".into()),
            device_type: "computer".into(),
            type_override: None,
            os_guess: Some("Linux".into()),
            model: None,
            http_title: None,
            open_ports: vec![],
            services: vec![],
            discovery_sources: vec!["arp".into()],
            is_gateway: false,
            is_self: false,
            is_randomized_mac: false,
            online,
            first_seen: 1000,
            last_seen: 2000,
            trusted: None,
            favorite: false,
            ignored: false,
            notes: String::new(),
            tags: vec![],
            custom_icon: None,
            custom_color: None,
        }
    }

    #[test]
    fn scan_merge_preserves_custom_fields_and_offline_state() {
        let db = Db::open_in_memory().unwrap();
        let a = sample_device(
            "aa:bb:cc:dd:ee:ff",
            "192.168.1.10",
            Some("aa:bb:cc:dd:ee:ff"),
            true,
        );
        let b = sample_device("ip:192.168.1.20", "192.168.1.20", None, true);
        let out = db
            .apply_scan_devices(&[a.clone(), b.clone()], true)
            .unwrap();
        assert_eq!(out.new_devices.len(), 2);
        assert_eq!(out.online, 2);

        // Customize device A.
        let patched = db
            .patch_device(
                &a.id,
                &DevicePatch {
                    name: Some("Living room PC".into()),
                    type_override: Some("desktop".into()),
                    trusted: Some(Some(true)),
                    favorite: Some(true),
                    ignored: Some(false),
                    notes: Some("mine".into()),
                    tags: Some(vec!["work".into(), "work".into(), " ".into()]),
                    custom_icon: Some(Some("monitor".into())),
                    custom_color: Some(Some("#22c55e".into())),
                    clear_type_override: false,
                },
            )
            .unwrap();
        assert_eq!(patched.name, "Living room PC");
        assert_eq!(patched.tags, vec!["work".to_string()]);
        assert_eq!(patched.first_seen, 1000);

        // Second scan: A observed, B missing, and an IP-keyed device appears with a MAC.
        let mut a2 = a.clone();
        a2.first_seen = 3000;
        a2.last_seen = 3000;
        let mut c = sample_device(
            "aa:bb:cc:dd:ee:01",
            "192.168.1.20",
            Some("aa:bb:cc:dd:ee:01"),
            true,
        );
        c.first_seen = 3000;
        c.last_seen = 3000;
        let out = db.apply_scan_devices(&[a2, c.clone()], true).unwrap();
        assert!(out.new_devices.is_empty());
        assert_eq!(out.offline.len(), 0);
        // B was migrated to the MAC key, so only 2 devices remain.
        let all = db.list_devices().unwrap();
        assert_eq!(all.len(), 2);
        let living = db.get_device(&a.id).unwrap().unwrap();
        assert_eq!(living.name, "Living room PC");
        assert_eq!(living.trusted, Some(true));
        assert_eq!(living.first_seen, 1000);
        assert_eq!(living.type_override.as_deref(), Some("desktop"));
        assert!(db.get_device("ip:192.168.1.20").unwrap().is_none());

        // Third scan: only A is seen and missing devices should go offline.
        let mut a3 = a.clone();
        a3.last_seen = 4000;
        let out = db.apply_scan_devices(&[a3], true).unwrap();
        assert_eq!(out.offline.len(), 1);
        assert_eq!(out.offline[0].id, "aa:bb:cc:dd:ee:01");
        let c_now = db.get_device("aa:bb:cc:dd:ee:01").unwrap().unwrap();
        assert!(!c_now.online);

        // Fourth scan: C returns -> back_online.
        let mut c2 = c.clone();
        c2.last_seen = 5000;
        let out = db.apply_scan_devices(&[a.clone(), c2], true).unwrap();
        assert_eq!(out.back_online.len(), 1);
        assert_eq!(out.back_online[0].id, "aa:bb:cc:dd:ee:01");
    }

    #[test]
    fn scan_merge_keeps_mac_detects_new_ports_and_tracks_status() {
        let db = Db::open_in_memory().unwrap();
        let base = now_ms();
        let mut a = sample_device(
            "aa:bb:cc:dd:ee:ff",
            "192.168.1.10",
            Some("aa:bb:cc:dd:ee:ff"),
            true,
        );
        a.last_seen = base - 5_000;
        a.open_ports = vec![PortInfo {
            port: 22,
            protocol: "tcp".into(),
            service: "ssh".into(),
            banner: None,
        }];
        let out = db.apply_scan_devices(&[a.clone()], true).unwrap();
        assert_eq!(out.new_devices.len(), 1);

        // A later scan that could not read the MAC keeps the stored MAC and ID.
        let mut no_mac = a.clone();
        no_mac.id = "ip:192.168.1.10".into();
        no_mac.mac = None;
        no_mac.is_randomized_mac = false;
        no_mac.open_ports.push(PortInfo {
            port: 80,
            protocol: "tcp".into(),
            service: "http".into(),
            banner: None,
        });
        no_mac.last_seen = base - 3_000;
        let out = db.apply_scan_devices(&[no_mac], true).unwrap();
        assert!(out.new_devices.is_empty());
        assert_eq!(out.total, 1);
        assert_eq!(out.port_changes.len(), 1);
        assert_eq!(out.port_changes[0].added_ports[0].port, 80);
        let all = db.list_devices().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "aa:bb:cc:dd:ee:ff");
        assert_eq!(all[0].mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));

        // Online -> offline -> online status transitions are recorded.
        let out = db.apply_scan_devices(&[], true).unwrap();
        assert_eq!(out.offline.len(), 1);
        let mut back = a.clone();
        back.last_seen = base + 5_000;
        db.apply_scan_devices(&[back], true).unwrap();
        let history = db.device_status_history(&a.id, 0).unwrap();
        let states: Vec<bool> = history.iter().map(|(_, on)| *on).collect();
        assert_eq!(states, vec![true, false, true]);

        // Old records can be pruned by cutoff.
        assert_eq!(db.prune_scans_before(i64::MAX).unwrap(), 0);
        let delivery = WebhookDelivery {
            id: "d1".into(),
            webhook_id: "w1".into(),
            event_kind: "device.new".into(),
            event_id: "e1".into(),
            ok: false,
            status: "failed: HTTP 500".into(),
            attempts: 3,
            duration_ms: 12,
            created_at: 100,
        };
        db.insert_webhook_delivery(&delivery).unwrap();
        let list = db.list_webhook_deliveries("w1", 10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].attempts, 3);
        assert_eq!(db.prune_webhook_deliveries_before(50).unwrap(), 0);
        assert_eq!(db.prune_webhook_deliveries_before(200).unwrap(), 1);
        assert!(db.list_webhook_deliveries("w1", 10).unwrap().is_empty());
    }

    #[test]
    fn scan_merge_absorbs_ip_keyed_duplicates() {
        let db = Db::open_in_memory().unwrap();
        let mac_dev = sample_device(
            "aa:bb:cc:dd:ee:ff",
            "192.168.1.50",
            Some("aa:bb:cc:dd:ee:ff"),
            true,
        );
        let mut twin = sample_device("ip:192.168.1.50", "192.168.1.50", None, false);
        twin.notes = "keep me".into();
        twin.tags = vec!["office".into()];
        twin.first_seen = 10;
        twin.online = false;
        db.upsert_device(&twin).unwrap();

        let out = db.apply_scan_devices(&[mac_dev], true).unwrap();
        assert!(out.new_devices.is_empty());
        let all = db.list_devices().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "aa:bb:cc:dd:ee:ff");
        assert_eq!(all[0].notes, "keep me");
        assert_eq!(all[0].tags, vec!["office".to_string()]);
        assert_eq!(all[0].first_seen, 10);
        assert!(all[0].online);
    }

    #[test]
    fn scan_without_mac_updates_mac_keyed_device_and_removes_stale_twins() {
        let db = Db::open_in_memory().unwrap();
        let mac_dev = sample_device(
            "aa:bb:cc:dd:ee:01",
            "192.168.1.60",
            Some("aa:bb:cc:dd:ee:01"),
            false,
        );
        db.upsert_device(&mac_dev).unwrap();
        let mut obs = sample_device("ip:192.168.1.60", "192.168.1.60", None, true);
        obs.id = "ip:192.168.1.60".into();
        let out = db.apply_scan_devices(&[obs], true).unwrap();
        assert!(out.new_devices.is_empty());
        let all = db.list_devices().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "aa:bb:cc:dd:ee:01");
        assert_eq!(all[0].mac.as_deref(), Some("aa:bb:cc:dd:ee:01"));
        assert!(all[0].online);

        // An OFFLINE MAC device with an old IP-keyed twin at the same address is
        // cleaned up even when the device is not part of this scan.
        let other = sample_device(
            "11:22:33:44:55:66",
            "192.168.1.61",
            Some("11:22:33:44:55:66"),
            true,
        );
        let mut twin = sample_device("ip:192.168.1.61", "192.168.1.61", None, false);
        twin.id = "ip:192.168.1.61".into();
        twin.notes = "kept".into();
        twin.online = false;
        db.upsert_device(&other).unwrap();
        db.upsert_device(&twin).unwrap();
        let out = db.apply_scan_devices(&[], true).unwrap();
        assert!(out.new_devices.is_empty());
        let all = db.list_devices().unwrap();
        assert_eq!(all.len(), 2);
        let kept = all.iter().find(|d| d.id == "11:22:33:44:55:66").unwrap();
        assert_eq!(kept.notes, "kept");
        assert!(all.iter().all(|d| !d.id.starts_with("ip:")));
    }

    #[test]
    fn events_can_be_read_and_marked() {
        let db = Db::open_in_memory().unwrap();
        for i in 0..3 {
            db.insert_event(&EventRecord {
                id: format!("e{i}"),
                kind: "system".into(),
                severity: "info".into(),
                title: format!("Event {i}"),
                message: "hello".into(),
                device_id: None,
                created_at: 100 + i,
                read: false,
                data: None,
            })
            .unwrap();
        }
        assert_eq!(db.unread_event_count().unwrap(), 3);
        let list = db.list_events(10, true, None).unwrap();
        assert_eq!(list.len(), 3);
        db.mark_event_read("e1").unwrap();
        assert_eq!(db.unread_event_count().unwrap(), 2);
        assert_eq!(db.mark_all_events_read().unwrap(), 2);
        assert_eq!(db.unread_event_count().unwrap(), 0);
    }

    #[test]
    fn profiles_and_settings_roundtrip() {
        let db = Db::open_in_memory().unwrap();
        let mut p = ScanProfile::builtin("quick").unwrap();
        p.id = "custom-1".into();
        p.name = "My scan".into();
        p.builtin = false;
        db.save_profile(&p).unwrap();
        assert_eq!(db.list_all_profiles().unwrap().len(), 6);
        assert_eq!(db.get_profile("custom-1").unwrap().unwrap().name, "My scan");
        assert!(db.delete_profile("quick").is_err());
        assert!(db.delete_profile("custom-1").unwrap());

        db.set_setting("theme", "midnight").unwrap();
        assert_eq!(
            db.get_setting("theme").unwrap().as_deref(),
            Some("midnight")
        );
    }
}
