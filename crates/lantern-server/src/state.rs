//! Shared application state for the agent and relay modes.

use crate::relay::RelayHub;
use crate::relay_client::RelayClient;
use lantern_core::model::{
    now_ms, FeatureFlags, GeneralSettings, LiveEvent, NetworkInfo, RelayStatus, StunReport,
};
use lantern_core::Db;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{broadcast, Mutex, Notify, RwLock};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerMode {
    Agent,
    Relay,
}

impl ServerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ServerMode::Agent => "agent",
            ServerMode::Relay => "relay",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub mode: ServerMode,
    pub bind: IpAddr,
    pub port: u16,
    pub data_dir: PathBuf,
    pub disable_auth: bool,
    pub trust_proxy: bool,
    pub public_url: Option<String>,
}

impl ServerConfig {
    pub fn new(mode: ServerMode, bind: IpAddr, port: u16, data_dir: PathBuf) -> Self {
        Self {
            mode,
            bind,
            port,
            data_dir,
            disable_auth: false,
            trust_proxy: false,
            public_url: None,
        }
    }
}

/// Relay client settings stored on the agent (`settings.relay`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RelayConfig {
    pub enabled: bool,
    pub relay_url: String,
    pub token: String,
    pub agent_name: String,
}

pub struct CachedNetwork {
    pub info: NetworkInfo,
    pub stun: Option<StunReport>,
    pub fetched_at: Instant,
}

pub struct AppState {
    pub db: Db,
    pub config: ServerConfig,
    pub features: RwLock<FeatureFlags>,
    pub general: RwLock<GeneralSettings>,
    pub scan_guard: Mutex<()>,
    pub cancel: Mutex<HashMap<String, CancellationToken>>,
    /// Recent failed sign-in times (ms since epoch) per lower-cased username.
    pub login_failures: Mutex<HashMap<String, Vec<i64>>>,
    pub events_tx: broadcast::Sender<LiveEvent>,
    pub http: reqwest::Client,
    /// Client used for loopback tunnel requests; it must never use a system proxy.
    pub local_http: reqwest::Client,
    /// Streaming loopback client for relay tunnel responses (no total timeout).
    pub stream_http: reqwest::Client,
    /// True while a speed test is running (manual or scheduled).
    pub speedtest_running: AtomicBool,
    pub internal_secret: String,
    pub relay_client: Arc<RelayClient>,
    pub relay_hub: Option<Arc<RelayHub>>,
    pub net_cache: Mutex<Option<CachedNetwork>>,
    pub scheduler_started: AtomicBool,
    pub scheduler_wake: Notify,
    /// Optional host hook (used by the Android app) that runs when scan or schedule activity changes.
    pub activity_hook: std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub started_at: i64,
    pub version: String,
}

impl AppState {
    pub fn new(config: ServerConfig, db: Db) -> Arc<Self> {
        let features: FeatureFlags = db
            .get_setting_json::<FeatureFlags>("features")
            .ok()
            .flatten()
            .unwrap_or_default();
        let general: GeneralSettings = db
            .get_setting_json::<GeneralSettings>("general")
            .ok()
            .flatten()
            .unwrap_or_default();
        let (events_tx, _) = broadcast::channel(512);
        let mut secret_bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut secret_bytes);
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .connect_timeout(std::time::Duration::from_secs(4))
            .user_agent(format!("Lantern/{}", lantern_core::APP_VERSION))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let local_http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(45))
            .connect_timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let stream_http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let relay_hub = if config.mode == ServerMode::Relay {
            Some(Arc::new(RelayHub::new()))
        } else {
            None
        };
        Arc::new(Self {
            db,
            config,
            features: RwLock::new(features),
            general: RwLock::new(general),
            scan_guard: Mutex::new(()),
            cancel: Mutex::new(HashMap::new()),
            login_failures: Mutex::new(HashMap::new()),
            events_tx,
            http,
            local_http,
            stream_http,
            speedtest_running: AtomicBool::new(false),
            internal_secret: hex::encode(secret_bytes),
            relay_client: Arc::new(RelayClient::new()),
            relay_hub,
            net_cache: Mutex::new(None),
            scheduler_started: AtomicBool::new(false),
            scheduler_wake: Notify::new(),
            activity_hook: std::sync::Mutex::new(None),
            started_at: now_ms(),
            version: lantern_core::APP_VERSION.to_string(),
        })
    }

    pub fn mode(&self) -> ServerMode {
        self.config.mode
    }

    pub fn broadcast(&self, kind: &str, data: serde_json::Value) {
        let _ = self.events_tx.send(LiveEvent {
            kind: kind.to_string(),
            data,
            at: now_ms(),
        });
    }

    pub async fn flags(&self) -> FeatureFlags {
        self.features.read().await.clone()
    }

    /// Install a hook that runs (from any thread) when scan or schedule activity changes.
    pub fn set_activity_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        *self.activity_hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// Tell the host, if any, to re-check scans and schedules.
    pub fn notify_activity_changed(&self) {
        let hook = self
            .activity_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// True while a scan is queued or running.
    pub fn scan_active(&self) -> bool {
        self.db
            .list_scans(10)
            .map(|scans| {
                scans
                    .into_iter()
                    .any(|s| s.status == "queued" || s.status == "running")
            })
            .unwrap_or(false)
    }

    /// Epoch milliseconds of the next enabled scheduled scan, or 0 when none is
    /// pending. Returns 0 while the "Scheduled scans" feature flag is off.
    pub fn next_scheduled_run_at(&self) -> i64 {
        let flags: FeatureFlags = self
            .db
            .get_setting_json("features")
            .ok()
            .flatten()
            .unwrap_or_default();
        if !flags.schedules {
            return 0;
        }
        self.db
            .list_schedules()
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.enabled)
            .map(|s| s.next_run_at.filter(|t| *t > 0).unwrap_or(1))
            .min()
            .unwrap_or(0)
    }

    pub fn relay_config(&self) -> RelayConfig {
        self.db
            .get_setting_json::<RelayConfig>("relay")
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub async fn relay_status(&self) -> RelayStatus {
        self.relay_client.status().await
    }
}
