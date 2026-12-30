//! HTTP/WebSocket API and router for both agent and relay modes.

use crate::assets;
use crate::auth::{self, AuthContext};
use crate::error::ApiError;
use crate::relay;
use crate::relay_client::{self, is_plausible_relay_token, normalize_relay_url};
use crate::state::{AppState, CachedNetwork, ServerMode};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Extension, Json, Router};
use futures::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use lantern_core::model::*;
use lantern_core::scanner::{
    self, resolve_scan_targets, validate_profile, ProgressFn, ScanError, ScanOptions,
};
use lantern_core::vendor;
use lantern_core::{nat, stun, tools};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time::sleep;

// ===========================================================================
// Router
// ===========================================================================

pub fn build_router(state: Arc<AppState>) -> Router {
    let mut public = Router::new()
        .route("/api/health", get(health))
        .route("/api/system/bootstrap", get(auth::bootstrap))
        .route("/api/auth/setup", post(auth::setup))
        .route("/api/auth/login", post(auth::login));

    let mut protected = Router::new()
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/sessions", get(auth::list_sessions_handler))
        .route(
            "/api/auth/sessions/{id}",
            delete(auth::delete_session_handler),
        )
        .route(
            "/api/auth/tokens",
            get(auth::list_tokens).post(auth::create_token),
        )
        .route("/api/auth/tokens/{id}", delete(auth::delete_token))
        .route("/api/ws", get(ws_events))
        .route("/api/system/meta", get(system_meta))
        .route("/api/settings/features", patch(update_features))
        .route(
            "/api/settings/general",
            get(get_general).patch(update_general),
        )
        .route(
            "/api/settings/relay",
            get(get_relay_settings).put(update_relay_settings),
        );

    if state.mode() == ServerMode::Agent {
        public = public.route("/metrics", get(metrics));
        protected = protected.merge(agent_routes());
    } else {
        public = public.route("/relay/v1/agent", get(relay::agent_tunnel_ws));
        protected = protected
            .route(
                "/api/relay/agents",
                get(relay::list_relay_agents).post(relay::create_relay_agent),
            )
            .route(
                "/api/relay/agents/{id}",
                patch(relay::rename_relay_agent).delete(relay::delete_relay_agent),
            )
            .route(
                "/api/relay/agents/{id}/tunnel-ws",
                get(relay::relay_ws_bridge),
            )
            .route(
                "/api/relay/agents/{id}/proxy/{*path}",
                axum::routing::any(relay_proxy_any),
            );
    }

    let protected = protected.route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));

    Router::new()
        .merge(public)
        .merge(protected)
        .fallback(assets::static_handler)
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(middleware::from_fn(assets::security_headers))
        .with_state(state)
}

fn agent_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/dashboard", get(dashboard))
        .route("/api/devices", get(list_devices))
        .route(
            "/api/devices/{id}",
            get(get_device).patch(patch_device).delete(delete_device),
        )
        .route("/api/devices/{id}/wake", post(wake_device))
        .route("/api/devices/{id}/events", get(device_events))
        .route("/api/devices/{id}/uptime", get(device_uptime))
        .route("/api/scans", get(list_scans).post(start_scan))
        .route("/api/scans/{id}", get(get_scan).delete(delete_scan))
        .route("/api/scans/{id}/cancel", post(cancel_scan))
        .route("/api/profiles", get(list_profiles).post(create_profile))
        .route(
            "/api/profiles/{id}",
            put(update_profile).delete(delete_profile),
        )
        .route("/api/schedules", get(list_schedules).post(create_schedule))
        .route(
            "/api/schedules/{id}",
            patch(update_schedule).delete(delete_schedule),
        )
        .route("/api/events", get(list_events).delete(clear_events))
        .route("/api/events/read-all", post(read_all_events))
        .route("/api/events/{id}/read", post(read_event))
        .route("/api/webhooks", get(list_webhooks).post(create_webhook))
        .route(
            "/api/webhooks/{id}",
            put(update_webhook).delete(delete_webhook),
        )
        .route("/api/webhooks/{id}/test", post(test_webhook))
        .route("/api/webhooks/{id}/deliveries", get(webhook_deliveries))
        .route("/api/network", get(get_network).post(refresh_network))
        .route("/api/network/stun", post(run_stun))
        .route("/api/network/nat-map", post(run_nat_map))
        .route("/api/tools/ping", post(tool_ping))
        .route("/api/tools/traceroute", post(tool_traceroute))
        .route("/api/tools/dns", post(tool_dns))
        .route("/api/tools/portscan", post(tool_portscan))
        .route("/api/tools/whois", post(tool_whois))
        .route("/api/tools/wol", post(tool_wol))
        .route("/api/tools/speedtest", post(tool_speedtest))
        .route("/api/speedtests", get(list_speedtests))
        .route("/api/export", get(export_data))
        .route("/api/import", post(import_data))
}

async fn relay_proxy_any(
    state: State<Arc<AppState>>,
    path: Path<(String, String)>,
    uri: axum::extract::OriginalUri,
    method: axum::http::Method,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    relay::relay_proxy(state, path, uri, method, headers, body).await
}

// ===========================================================================
// Small helpers
// ===========================================================================

async fn require_flag<F: Fn(&FeatureFlags) -> bool>(
    state: &AppState,
    name: &str,
    check: F,
) -> Result<(), ApiError> {
    let flags = state.flags().await;
    if check(&flags) {
        Ok(())
    } else {
        Err(ApiError::feature_disabled(name))
    }
}

fn truthy(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "mode": state.mode().as_str(),
        "version": state.version,
        "time": now_ms(),
    }))
}

async fn system_meta(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let general = state.general.read().await.clone();
    let flags = state.flags().await;
    Ok(Json(json!({
        "version": state.version,
        "mode": state.mode().as_str(),
        "os": lantern_core::os_name(),
        "os_label": lantern_core::os_label(),
        "arch": lantern_core::arch_name(),
        "hostname": lantern_core::hostname_string(),
        "data_dir": state.config.data_dir.to_string_lossy(),
        "oui_vendors": vendor::database_size(),
        "started_at": state.started_at,
        "uptime_secs": ((now_ms() - state.started_at) / 1000).max(0),
        "auth_enabled": !state.config.disable_auth,
        "trust_proxy": state.config.trust_proxy,
        "public_url": state.config.public_url,
        "network_name": general.network_name,
        "default_profile": general.default_profile,
        "features": flags,
        "relay": state.relay_status().await,
    })))
}

// ===========================================================================
// Events & webhooks
// ===========================================================================

type HmacSha256 = Hmac<Sha256>;

/// Build the request body and content type for a webhook format.
fn webhook_payload(
    state: &AppState,
    hook: &Webhook,
    ev: &EventRecord,
    network_name: &str,
) -> Result<(String, &'static str), String> {
    match hook.format.as_str() {
        "slack" | "discord" => {
            let text = format!("{}: {}", ev.title, ev.message);
            let key = if hook.format == "slack" {
                "text"
            } else {
                "content"
            };
            let payload = json!({ key: text });
            Ok((
                serde_json::to_string(&payload).map_err(|e| e.to_string())?,
                "application/json",
            ))
        }
        "ntfy" => {
            let body = format!("{}: {}", ev.title, ev.message);
            Ok((body, "text/plain; charset=utf-8"))
        }
        _ => {
            let payload = json!({
                "event": ev,
                "agent": {
                    "name": network_name,
                    "hostname": lantern_core::hostname_string(),
                    "version": state.version,
                },
                "sent_at": now_ms(),
            });
            Ok((
                serde_json::to_string(&payload).map_err(|e| e.to_string())?,
                "application/json",
            ))
        }
    }
}

async fn send_webhook_once(
    state: &AppState,
    hook: &Webhook,
    ev: &EventRecord,
) -> Result<String, String> {
    let general = state.general.read().await.clone();
    let (body, content_type) = webhook_payload(state, hook, ev, &general.network_name)?;
    let mut req = state
        .http
        .post(&hook.url)
        .timeout(Duration::from_secs(6))
        .header(header::CONTENT_TYPE, content_type)
        .header("X-Lantern-Event", &ev.kind)
        .header("X-Lantern-Delivery", &ev.id)
        .body(body.clone());
    if hook.format == "ntfy" {
        let title: String = ev
            .title
            .chars()
            .filter(|c| c.is_ascii() && !c.is_control())
            .collect();
        if !title.is_empty() {
            req = req.header("Title", title);
        }
    }
    if let Some(secret) = hook.secret.as_deref().filter(|s| !s.is_empty()) {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
        mac.update(body.as_bytes());
        req = req.header(
            "X-Lantern-Signature",
            format!("sha256={}", hex::encode(mac.finalize().into_bytes())),
        );
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if status.is_success() {
        Ok(format!("HTTP {}", status.as_u16()))
    } else {
        Err(format!("HTTP {}", status.as_u16()))
    }
}

const WEBHOOK_RETRY_DELAYS_MS: [u64; 3] = [0, 2_000, 8_000];

/// Send with retries (3 attempts total) and store a delivery record.
async fn deliver_webhook(
    state: &Arc<AppState>,
    hook: &mut Webhook,
    ev: &EventRecord,
    retry: bool,
) -> bool {
    let started = Instant::now();
    let delays: &[u64] = if retry {
        &WEBHOOK_RETRY_DELAYS_MS
    } else {
        &[0]
    };
    let mut attempts = 0u32;
    let mut result = Err("not delivered".to_string());
    for (i, delay) in delays.iter().enumerate() {
        if i > 0 && *delay > 0 {
            sleep(Duration::from_millis(*delay)).await;
        }
        attempts += 1;
        result = send_webhook_once(state, hook, ev).await;
        if result.is_ok() {
            break;
        }
    }
    let status = match &result {
        Ok(s) => format!("ok: {s}"),
        Err(e) => format!("failed: {e}"),
    };
    let ok = result.is_ok();
    hook.last_status = Some(status.clone());
    hook.last_triggered_at = Some(now_ms());
    let _ = state.db.save_webhook(hook);
    let delivery = WebhookDelivery {
        id: new_id(),
        webhook_id: hook.id.clone(),
        event_kind: ev.kind.clone(),
        event_id: ev.id.clone(),
        ok,
        status,
        attempts,
        duration_ms: started.elapsed().as_millis() as u64,
        created_at: now_ms(),
    };
    let _ = state.db.insert_webhook_delivery(&delivery);
    state.broadcast("webhooks.updated", json!({ "id": hook.id }));
    ok
}

fn dispatch_webhooks(state: Arc<AppState>, ev: EventRecord) {
    let hooks = match state.db.list_webhooks() {
        Ok(h) => h,
        Err(_) => return,
    };
    for mut hook in hooks {
        if !hook.enabled {
            continue;
        }
        if !hook.events.is_empty() && !hook.events.iter().any(|e| e == &ev.kind) {
            continue;
        }
        let state = state.clone();
        let ev = ev.clone();
        tokio::spawn(async move {
            let _ = deliver_webhook(&state, &mut hook, &ev, true).await;
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn record_event(
    state: &Arc<AppState>,
    kind: &str,
    severity: &str,
    title: impl Into<String>,
    message: impl Into<String>,
    device_id: Option<String>,
    read: bool,
    data: Option<Value>,
) -> EventRecord {
    let ev = EventRecord {
        id: new_id(),
        kind: kind.to_string(),
        severity: severity.to_string(),
        title: title.into(),
        message: message.into(),
        device_id,
        created_at: now_ms(),
        read,
        data,
    };
    if let Err(e) = state.db.insert_event(&ev) {
        tracing::warn!("could not store event: {e}");
    }
    let _ = state.db.prune_events(2000);
    state.broadcast(
        "event.created",
        serde_json::to_value(&ev).unwrap_or_default(),
    );
    dispatch_webhooks(state.clone(), ev.clone());
    ev
}

// ===========================================================================
// Settings
// ===========================================================================

async fn update_features(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<Value>,
) -> Result<Json<FeatureFlags>, ApiError> {
    let mut flags = state.features.read().await.clone();
    flags.apply_patch(&patch).map_err(ApiError::bad_request)?;
    state
        .db
        .set_setting_json("features", &flags)
        .map_err(ApiError::internal)?;
    *state.features.write().await = flags.clone();
    state.broadcast("settings.updated", json!({ "features": flags }));
    state.notify_activity_changed();
    Ok(Json(flags))
}

async fn get_general(State(state): State<Arc<AppState>>) -> Json<GeneralSettings> {
    Json(state.general.read().await.clone())
}

#[derive(Deserialize, Default)]
pub struct GeneralPatch {
    pub network_name: Option<String>,
    pub default_profile: Option<String>,
    pub scan_retention_days: Option<u32>,
    pub event_retention_days: Option<u32>,
    pub speedtest_retention_days: Option<u32>,
}

fn validate_retention_days(label: &str, days: u32) -> Result<u32, String> {
    if days > 3650 {
        return Err(format!("{label} must be between 0 and 3650 days"));
    }
    Ok(days)
}

/// Delete old scans, events, uptime samples and speed tests according to the
/// retention settings. A value of 0 keeps that kind of data forever.
async fn run_retention(state: &AppState) -> Result<usize, String> {
    let general = state.general.read().await.clone();
    let now = now_ms();
    let day = 24 * 60 * 60 * 1000i64;
    let mut removed = 0usize;
    if general.scan_retention_days > 0 {
        let cutoff = now - general.scan_retention_days as i64 * day;
        removed += state.db.prune_scans_before(cutoff).unwrap_or(0);
    }
    if general.speedtest_retention_days > 0 {
        let cutoff = now - general.speedtest_retention_days as i64 * day;
        removed += state.db.prune_speedtests_before(cutoff).unwrap_or(0);
    }
    if general.event_retention_days > 0 {
        let cutoff = now - general.event_retention_days as i64 * day;
        removed += state.db.prune_events_before(cutoff).unwrap_or(0);
        removed += state.db.prune_status_history_before(cutoff).unwrap_or(0);
        removed += state
            .db
            .prune_webhook_deliveries_before(cutoff)
            .unwrap_or(0);
    }
    if removed > 0 {
        tracing::info!("retention removed {removed} old record(s)");
    }
    Ok(removed)
}

async fn update_general(
    State(state): State<Arc<AppState>>,
    Json(patch): Json<GeneralPatch>,
) -> Result<Json<GeneralSettings>, ApiError> {
    let mut general = state.general.read().await.clone();
    if let Some(name) = patch.network_name {
        let name = name.trim().chars().take(48).collect::<String>();
        if name.is_empty() {
            return Err(ApiError::bad_request("network name must not be empty"));
        }
        general.network_name = name;
    }
    if let Some(profile) = patch.default_profile {
        if state
            .db
            .get_profile(&profile)
            .map_err(ApiError::internal)?
            .is_none()
        {
            return Err(ApiError::bad_request("default profile does not exist"));
        }
        general.default_profile = profile;
    }
    if let Some(days) = patch.scan_retention_days {
        general.scan_retention_days =
            validate_retention_days("scan retention", days).map_err(ApiError::bad_request)?;
    }
    if let Some(days) = patch.event_retention_days {
        general.event_retention_days =
            validate_retention_days("event retention", days).map_err(ApiError::bad_request)?;
    }
    if let Some(days) = patch.speedtest_retention_days {
        general.speedtest_retention_days =
            validate_retention_days("speed test retention", days).map_err(ApiError::bad_request)?;
    }
    state
        .db
        .set_setting_json("general", &general)
        .map_err(ApiError::internal)?;
    *state.general.write().await = general.clone();
    if let Err(e) = run_retention(&state).await {
        tracing::warn!("retention cleanup failed: {e}");
    }
    state.broadcast("settings.updated", json!({ "general": general }));
    Ok(Json(general))
}

async fn get_relay_settings(State(state): State<Arc<AppState>>) -> Json<RelayStatus> {
    Json(state.relay_status().await)
}

#[derive(Deserialize)]
pub struct RelaySettingsRequest {
    pub enabled: bool,
    #[serde(default)]
    pub relay_url: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
}

async fn update_relay_settings(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RelaySettingsRequest>,
) -> Result<Json<RelayStatus>, ApiError> {
    if req.enabled {
        require_flag(&state, "Cloud relay", |f| f.cloud_relay).await?;
    }
    let mut cfg = state.relay_config();
    let url_trim = req.relay_url.trim().to_string();
    if url_trim.is_empty() {
        if req.enabled {
            return Err(ApiError::bad_request("Relay URL is required to connect"));
        }
        cfg.relay_url.clear();
    } else {
        cfg.relay_url = normalize_relay_url(&url_trim).map_err(ApiError::bad_request)?;
    }
    if let Some(token) = req
        .token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if !is_plausible_relay_token(token) {
            return Err(ApiError::bad_request(
                "That does not look like a relay enrollment token. Tokens start with 'lr_' and are shown once when you create an agent in the relay portal.",
            ));
        }
        cfg.token = token.to_string();
    }
    let name = req
        .agent_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(cfg.agent_name.as_str())
        .chars()
        .take(64)
        .collect::<String>();
    cfg.agent_name = if name.is_empty() {
        lantern_core::hostname_string()
    } else {
        name
    };
    if cfg.agent_name.chars().any(|c| c.is_control()) {
        return Err(ApiError::bad_request(
            "agent name contains control characters",
        ));
    }
    if req.enabled && cfg.token.is_empty() {
        return Err(ApiError::bad_request(
            "An enrollment token is required. Create an agent in the relay portal, then paste its token here.",
        ));
    }
    cfg.enabled = req.enabled;
    state
        .db
        .set_setting_json("relay", &cfg)
        .map_err(ApiError::internal)?;
    relay_client::apply_config(&state, cfg).await;
    let status = state.relay_status().await;
    state.broadcast("settings.updated", json!({ "relay": status }));
    Ok(Json(status))
}

// ===========================================================================
// Network
// ===========================================================================

#[derive(Serialize)]
struct NetworkBundle {
    info: NetworkInfo,
    stun: Option<StunReport>,
}

async fn get_network_cached(
    state: &Arc<AppState>,
    refresh: bool,
) -> (NetworkInfo, Option<StunReport>) {
    if !refresh {
        let cache = state.net_cache.lock().await;
        if let Some(c) = cache.as_ref() {
            if c.fetched_at.elapsed() < Duration::from_secs(300) {
                return (c.info.clone(), c.stun.clone());
            }
        }
    }
    let flags = state.flags().await;
    let (info, stun) = stun::collect_network_info(flags.stun).await;
    {
        let mut cache = state.net_cache.lock().await;
        *cache = Some(CachedNetwork {
            info: info.clone(),
            stun: stun.clone(),
            fetched_at: Instant::now(),
        });
    }
    (info, stun)
}

async fn get_network(State(state): State<Arc<AppState>>) -> Json<NetworkBundle> {
    let (info, stun) = get_network_cached(&state, false).await;
    Json(NetworkBundle { info, stun })
}

async fn refresh_network(State(state): State<Arc<AppState>>) -> Json<NetworkBundle> {
    let (info, stun) = get_network_cached(&state, true).await;
    Json(NetworkBundle { info, stun })
}

#[derive(Deserialize, Default)]
pub struct StunRequest {
    #[serde(default)]
    pub server: Option<String>,
}

async fn run_stun(
    State(state): State<Arc<AppState>>,
    Json(req): Json<StunRequest>,
) -> Result<Json<StunReport>, ApiError> {
    require_flag(&state, "STUN diagnostics", |f| f.stun).await?;
    let servers = match req
        .server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(server) => {
            if server.len() > 255 || server.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(ApiError::bad_request(
                    "STUN server must be a hostname[:port]",
                ));
            }
            vec![server.to_string()]
        }
        None => stun::default_servers(),
    };
    let report = stun::stun_report(&servers, 2200).await;
    if req
        .server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none()
    {
        let mut cache = state.net_cache.lock().await;
        if let Some(c) = cache.as_mut() {
            c.stun = Some(report.clone());
            if let Some(ip) = &report.public_ip {
                c.info.public_ip = Some(ip.clone());
                c.info.public_ip_source = Some("STUN".into());
            }
        }
    }
    Ok(Json(report))
}

#[derive(Deserialize)]
pub struct NatMapRequest {
    pub port: u16,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub lifetime_secs: Option<u32>,
    #[serde(default)]
    pub method: Option<String>,
}

async fn run_nat_map(
    State(state): State<Arc<AppState>>,
    Json(req): Json<NatMapRequest>,
) -> Result<Json<PortMappingResult>, ApiError> {
    require_flag(&state, "NAT port mapping", |f| f.nat_mapping).await?;
    if req.port == 0 {
        return Err(ApiError::bad_request("port must be between 1 and 65535"));
    }
    let protocol = req
        .protocol
        .as_deref()
        .unwrap_or("tcp")
        .to_ascii_lowercase();
    if protocol != "tcp" && protocol != "udp" {
        return Err(ApiError::bad_request("protocol must be tcp or udp"));
    }
    let method = req.method.as_deref().unwrap_or("auto").to_ascii_lowercase();
    if !matches!(method.as_str(), "auto" | "upnp" | "natpmp") {
        return Err(ApiError::bad_request("method must be auto, upnp or natpmp"));
    }
    let result = nat::map_port(
        req.port,
        &protocol,
        req.lifetime_secs.unwrap_or(3600),
        &method,
    )
    .await;
    Ok(Json(result))
}

// ===========================================================================
// Dashboard & devices
// ===========================================================================

async fn dashboard(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let devices = state.db.list_devices().map_err(ApiError::internal)?;
    let events = state
        .db
        .list_events(8, false, None)
        .map_err(ApiError::internal)?;
    let unread = state.db.unread_event_count().map_err(ApiError::internal)?;
    let scans = state.db.list_scans(6).map_err(ApiError::internal)?;
    let latest_scan = scans.first().cloned();
    let running_scan = scans
        .iter()
        .find(|s| s.status == "running" || s.status == "queued")
        .cloned();
    let latest_speedtest = state
        .db
        .list_speedtests(1)
        .map_err(ApiError::internal)?
        .into_iter()
        .next();
    let general = state.general.read().await.clone();
    let (network, stun) = get_network_cached(&state, false).await;
    let week_ago = now_ms() - 7 * 24 * 60 * 60 * 1000;
    let mut type_counts: HashMap<String, usize> = HashMap::new();
    for d in &devices {
        *type_counts
            .entry(d.effective_type().to_string())
            .or_insert(0) += 1;
    }
    let online = devices.iter().filter(|d| d.online).count();
    let untrusted = devices
        .iter()
        .filter(|d| !d.ignored && d.trusted != Some(true))
        .count();
    let new_week = devices.iter().filter(|d| d.first_seen >= week_ago).count();
    let favorites = devices.iter().filter(|d| d.favorite).count();
    Ok(Json(json!({
        "network_name": general.network_name,
        "devices_total": devices.len(),
        "devices_online": online,
        "devices_offline": devices.len().saturating_sub(online),
        "untrusted": untrusted,
        "new_this_week": new_week,
        "favorites": favorites,
        "unread_events": unread,
        "type_counts": type_counts,
        "recent_events": events,
        "latest_scan": latest_scan,
        "running_scan": running_scan,
        "latest_speedtest": latest_speedtest,
        "network": network,
        "public_ip": network.public_ip,
        "stun": stun,
        "relay": state.relay_status().await,
        "version": state.version,
        "hostname": lantern_core::hostname_string(),
        "unread_only_alert_kinds": ["device.new", "device.offline", "device.back_online", "scan.failed"],
    })))
}

#[derive(Deserialize, Default)]
pub struct DeviceQuery {
    pub search: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "type")]
    pub dtype: Option<String>,
    pub trusted: Option<String>,
    pub favorite: Option<String>,
    pub ignored: Option<String>,
    pub sort: Option<String>,
}

fn ip_sort_key(d: &Device) -> u32 {
    d.ip.as_deref()
        .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
        .map(u32::from)
        .unwrap_or(u32::MAX)
}

async fn list_devices(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DeviceQuery>,
) -> Result<Json<Vec<Device>>, ApiError> {
    let mut devices = state.db.list_devices().map_err(ApiError::internal)?;
    let search_tokens: Vec<String> = q
        .search
        .as_deref()
        .unwrap_or("")
        .to_lowercase()
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let dtype = q.dtype.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    devices.retain(|d| {
        if !search_tokens.is_empty() {
            let hay = format!(
                "{} {} {} {} {} {} {} {} {} {} {}",
                d.display_name(),
                d.hostname.as_deref().unwrap_or(""),
                d.ip.as_deref().unwrap_or(""),
                d.mac.as_deref().unwrap_or(""),
                d.vendor.as_deref().unwrap_or(""),
                d.os_guess.as_deref().unwrap_or(""),
                d.model.as_deref().unwrap_or(""),
                d.notes,
                d.tags.join(" "),
                d.http_title.as_deref().unwrap_or(""),
                d.services
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
            .to_lowercase();
            if !search_tokens.iter().all(|t| hay.contains(t)) {
                return false;
            }
        }
        match q.status.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("online") if !d.online => return false,
            Some("offline") if d.online => return false,
            _ => {}
        }
        if !dtype.is_empty() && dtype != "all" && d.effective_type() != dtype {
            return false;
        }
        match q.trusted.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("true") | Some("trusted") if d.trusted != Some(true) => return false,
            Some("false") | Some("untrusted") if d.trusted == Some(true) => return false,
            Some("unknown") if d.trusted.is_some() => return false,
            _ => {}
        }
        if truthy(q.favorite.as_deref()) && !d.favorite {
            return false;
        }
        match q.ignored.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("true") if !d.ignored => return false,
            Some("false") if d.ignored => return false,
            _ => {}
        }
        true
    });
    match q.sort.as_deref().unwrap_or("last_seen") {
        "name" => devices.sort_by(|a, b| {
            a.display_name()
                .to_lowercase()
                .cmp(&b.display_name().to_lowercase())
        }),
        "first_seen" => devices.sort_by_key(|a| std::cmp::Reverse(a.first_seen)),
        "ip" => devices.sort_by_key(ip_sort_key),
        "type" => devices.sort_by(|a, b| {
            a.effective_type().cmp(b.effective_type()).then_with(|| {
                a.display_name()
                    .to_lowercase()
                    .cmp(&b.display_name().to_lowercase())
            })
        }),
        "online" => devices.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| ip_sort_key(a).cmp(&ip_sort_key(b)))
        }),
        _ => devices.sort_by_key(|a| std::cmp::Reverse(a.last_seen)),
    }
    Ok(Json(devices))
}

async fn get_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Device>, ApiError> {
    state
        .db
        .get_device(&id)
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Device not found"))
}

async fn patch_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(patch): Json<DevicePatch>,
) -> Result<Json<Device>, ApiError> {
    let device = state
        .db
        .patch_device(&id, &patch)
        .map_err(ApiError::bad_request)?;
    state.broadcast(
        "device.updated",
        serde_json::to_value(&device).unwrap_or_default(),
    );
    Ok(Json(device))
}

async fn delete_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let existing = state.db.get_device(&id).map_err(ApiError::internal)?;
    if existing.is_none() {
        return Err(ApiError::not_found("Device not found"));
    }
    state.db.delete_device(&id).map_err(ApiError::internal)?;
    state.broadcast("device.removed", json!({ "id": id }));
    Ok(Json(json!({ "ok": true })))
}

async fn wake_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Wake-on-LAN", |f| f.tool_wol).await?;
    let started = Instant::now();
    let device = state
        .db
        .get_device(&id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("Device not found"))?;
    let Some(mac) = device.mac.clone() else {
        return Err(ApiError::bad_request(
            "This device has no known MAC address, so Wake-on-LAN is not possible. (Randomized MACs and some Android devices do not expose one.)",
        ));
    };
    match tools::wake_on_lan(&mac, None).await {
        Ok(targets) => Ok(Json(ToolResult {
            ok: true,
            summary: format!("Magic packet sent to {} broadcast target(s)", targets.len()),
            output: format!(
                "Wake-on-LAN packet for {mac} sent to: {}",
                targets.join(", ")
            ),
            data: Some(json!({ "mac": mac, "targets": targets })),
            duration_ms: started.elapsed().as_millis() as u64,
        })),
        Err(e) => Ok(Json(ToolResult {
            ok: false,
            summary: e.clone(),
            output: e,
            data: None,
            duration_ms: started.elapsed().as_millis() as u64,
        })),
    }
}

async fn device_events(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<EventRecord>>, ApiError> {
    let events = state
        .db
        .list_events(80, false, Some(&id))
        .map_err(ApiError::internal)?;
    Ok(Json(events))
}

/// Uptime percentage from status transitions. `samples` holds (timestamp ms,
/// online) transitions, oldest first, and may include one row at or before
/// `since` that gives the starting state.
pub fn uptime_percent(samples: &[(i64, bool)], since: i64, now: i64) -> Option<f64> {
    if now <= since || samples.is_empty() {
        return None;
    }
    let mut start = since;
    if samples.iter().all(|(ts, _)| *ts > since) {
        // History starts after the requested window begins.
        start = samples
            .iter()
            .map(|(ts, _)| *ts)
            .min()
            .unwrap_or(since)
            .max(since);
    }
    if start >= now {
        return None;
    }
    let mut state: Option<bool> = None;
    let mut state_since = start;
    let mut online_ms: i64 = 0;
    for (ts, online) in samples {
        let ts = (*ts).clamp(start, now);
        if let Some(prev) = state {
            if prev {
                online_ms += (ts - state_since).max(0);
            }
            state_since = ts;
        }
        state = Some(*online);
        if state_since < start {
            state_since = start;
        }
    }
    if let Some(prev) = state {
        if prev {
            online_ms += (now - state_since).max(0);
        }
    }
    let total = (now - start) as f64;
    if total <= 0.0 {
        return None;
    }
    Some(((online_ms as f64 / total) * 100.0).clamp(0.0, 100.0))
}

#[derive(Deserialize, Default)]
pub struct UptimeQuery {
    pub days: Option<u32>,
}

async fn device_uptime(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<UptimeQuery>,
) -> Result<Json<Value>, ApiError> {
    let device = state
        .db
        .get_device(&id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("Device not found"))?;
    let days = q.days.unwrap_or(7).clamp(1, 90);
    let now = now_ms();
    let since = now - days as i64 * 24 * 60 * 60 * 1000;
    let history = state
        .db
        .device_status_history(&id, since)
        .map_err(ApiError::internal)?;
    let percent = uptime_percent(&history, since, now);
    let recent: Vec<(i64, bool)> = history
        .iter()
        .filter(|(ts, _)| *ts >= since)
        .copied()
        .collect();
    let skip = recent.len().saturating_sub(100);
    let samples: Vec<Value> = recent[skip..]
        .iter()
        .map(|(ts, online)| json!({ "ts": ts, "online": online }))
        .collect();
    Ok(Json(json!({
        "device_id": id,
        "days": days,
        "since": since,
        "now": now,
        "online": device.online,
        "uptime_percent": percent,
        "samples": samples,
    })))
}

// ===========================================================================
// Scans
// ===========================================================================

async fn list_scans(State(state): State<Arc<AppState>>) -> Result<Json<Vec<ScanRecord>>, ApiError> {
    let scans = state.db.list_scans(60).map_err(ApiError::internal)?;
    Ok(Json(scans))
}

async fn get_scan(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ScanRecord>, ApiError> {
    state
        .db
        .get_scan(&id)
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Scan not found"))
}

async fn start_scan(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Json(req): Json<PendingScan>,
) -> Result<Json<ScanRecord>, ApiError> {
    let record = enqueue_scan(&state, req, format!("user:{}", ctx.username)).await?;
    Ok(Json(record))
}

pub async fn enqueue_scan(
    state: &Arc<AppState>,
    req: PendingScan,
    triggered_by: String,
) -> Result<ScanRecord, ApiError> {
    let _guard = state.scan_guard.lock().await;
    if let Some(running) = state
        .db
        .list_scans(10)
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|s| s.status == "queued" || s.status == "running")
    {
        return Err(ApiError::conflict(format!(
            "A scan is already running ({}). Wait for it to finish or cancel it first.",
            running.profile_name
        )));
    }
    let inline = req.profile;
    let profile_id_requested = req.profile_id.clone();
    let mut profile = match inline {
        Some(p) => p,
        None => {
            let pid = match profile_id_requested {
                Some(id) => id,
                None => state.general.read().await.default_profile.clone(),
            };
            state
                .db
                .get_profile(&pid)
                .map_err(ApiError::internal)?
                .ok_or_else(|| ApiError::not_found(format!("Scan profile '{pid}' was not found")))?
        }
    };
    validate_profile(&mut profile).map_err(ApiError::bad_request)?;
    let targets = req.targets;
    let auto_scope = (targets.is_empty()
        && profile
            .target
            .as_deref()
            .map(|t| t.trim().is_empty() || t.eq_ignore_ascii_case("auto"))
            .unwrap_or(true))
        || targets.iter().any(|t| t.eq_ignore_ascii_case("auto"));
    let features = state.flags().await;
    let preflight = resolve_scan_targets(&profile, &targets)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let profile_id = if profile.id.trim().is_empty() {
        "custom".to_string()
    } else {
        profile.id.clone()
    };
    let created_at = now_ms();
    let record = ScanRecord {
        id: new_id(),
        profile_id,
        profile_name: profile.name.clone(),
        kind: profile.kind.clone(),
        targets: preflight.1.clone(),
        status: "queued".into(),
        created_at,
        started_at: None,
        finished_at: None,
        progress: ScanProgress {
            phase: "queued".into(),
            percent: 0,
            message: format!("Scan queued for {}", preflight.1.join(", ")),
            hosts_found: 0,
            hosts_total: preflight.0.len(),
            open_ports: 0,
        },
        devices_found: 0,
        devices_online: 0,
        devices_new: 0,
        error: None,
        triggered_by,
    };
    state.db.save_scan(&record).map_err(ApiError::internal)?;
    state.broadcast(
        "scan.updated",
        serde_json::to_value(&record).unwrap_or_default(),
    );
    drop(_guard);
    state.notify_activity_changed();

    let options = ScanOptions {
        profile,
        targets,
        features,
    };
    let task_state = state.clone();
    let scan_id = record.id.clone();
    tokio::spawn(async move {
        run_scan_task(task_state, scan_id, options, auto_scope).await;
    });
    Ok(record)
}

async fn run_scan_task(
    state: Arc<AppState>,
    scan_id: String,
    options: ScanOptions,
    mark_missing_offline: bool,
) {
    let Some(mut record) = state.db.get_scan(&scan_id).ok().flatten() else {
        state.notify_activity_changed();
        return;
    };
    let cancel_token = tokio_util::sync::CancellationToken::new();
    state
        .cancel
        .lock()
        .await
        .insert(scan_id.clone(), cancel_token.clone());
    let started = now_ms();
    record.status = "running".into();
    record.started_at = Some(started);
    record.progress.phase = "resolving".into();
    record.progress.message = "Starting scan".into();
    let _ = state.db.save_scan(&record);
    state.broadcast(
        "scan.updated",
        serde_json::to_value(&record).unwrap_or_default(),
    );

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<ScanProgress>();
    let ptx = progress_tx.clone();
    let progress_cb: ProgressFn = Arc::new(move |p: ScanProgress| {
        let _ = ptx.send(p);
    });
    drop(progress_tx);

    let scan_future = scanner::run_scan(&options, Some(progress_cb), Some(cancel_token));
    tokio::pin!(scan_future);
    let result = loop {
        tokio::select! {
            p = progress_rx.recv() => {
                if let Some(p) = p {
                    let is_done = p.phase == "done";
                    record.progress = p;
                    record.devices_found = record.progress.hosts_found;
                    record.devices_online = record.progress.hosts_found;
                    let _ = state.db.save_scan(&record);
                    state.broadcast("scan.progress", serde_json::to_value(&record).unwrap_or_default());
                    if is_done {
                        // Keep polling the scan future for its final result.
                        continue;
                    }
                }
            }
            res = &mut scan_future => break res,
        }
    };
    let finished = now_ms();

    match result {
        Ok(outcome) => {
            let merge = state
                .db
                .apply_scan_devices(&outcome.devices, mark_missing_offline)
                .unwrap_or_default();
            record.status = "done".into();
            record.finished_at = Some(outcome.finished_at);
            record.targets = outcome.targets.clone();
            record.devices_found = outcome.devices.len();
            record.devices_online = outcome.devices.iter().filter(|d| d.online).count();
            record.devices_new = merge.new_devices.len();
            record.progress = ScanProgress {
                phase: "done".into(),
                percent: 100,
                message: format!(
                    "Scan complete: {} device(s) found ({} new) in {:.1}s",
                    outcome.devices.len(),
                    merge.new_devices.len(),
                    (outcome.finished_at - outcome.started_at).max(0) as f32 / 1000.0
                ),
                hosts_found: outcome.devices.len(),
                hosts_total: outcome.scanned_hosts,
                open_ports: outcome.open_ports,
            };
            let _ = state.db.save_scan(&record);

            for d in &merge.new_devices {
                if d.ignored {
                    continue;
                }
                let trusted = d.trusted == Some(true);
                let details = [
                    d.ip.clone().unwrap_or_default(),
                    d.vendor.clone().unwrap_or_default(),
                    d.effective_type().to_string(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                record_event(
                    &state,
                    "device.new",
                    if trusted { "info" } else { "warning" },
                    format!("New device: {}", d.display_name()),
                    format!("{} joined the network · {}", d.display_name(), details),
                    Some(d.id.clone()),
                    trusted,
                    Some(
                        json!({ "ip": d.ip, "mac": d.mac, "vendor": d.vendor, "device_type": d.effective_type(), "scan_id": scan_id }),
                    ),
                );
            }
            for d in &merge.back_online {
                if d.ignored {
                    continue;
                }
                record_event(
                    &state,
                    "device.back_online",
                    "success",
                    format!("Back online: {}", d.display_name()),
                    format!(
                        "{} ({}) is online again.",
                        d.display_name(),
                        d.ip.clone().unwrap_or_default()
                    ),
                    Some(d.id.clone()),
                    false,
                    Some(json!({ "ip": d.ip, "scan_id": scan_id })),
                );
            }
            for d in &merge.offline {
                if d.ignored {
                    continue;
                }
                record_event(
                    &state,
                    "device.offline",
                    "warning",
                    format!("Device offline: {}", d.display_name()),
                    format!(
                        "{} ({}) did not answer during the latest scan of the local network.",
                        d.display_name(),
                        d.ip.clone().unwrap_or_default()
                    ),
                    Some(d.id.clone()),
                    false,
                    Some(json!({ "ip": d.ip, "scan_id": scan_id })),
                );
            }
            for change in &merge.port_changes {
                let d = &change.device;
                if d.ignored {
                    continue;
                }
                let list = change
                    .added_ports
                    .iter()
                    .map(|p| {
                        if p.service.is_empty() || p.service == "unknown" {
                            format!(
                                "{}/{} ({})",
                                p.port,
                                p.protocol,
                                d.ip.clone().unwrap_or_default()
                            )
                        } else {
                            format!("{}/{} ({})", p.port, p.protocol, p.service)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                record_event(
                    &state,
                    "device.ports",
                    "warning",
                    format!("New open ports: {}", d.display_name()),
                    format!(
                        "{} now answers on {}. Check that this is expected.",
                        d.display_name(),
                        list
                    ),
                    Some(d.id.clone()),
                    false,
                    Some(json!({
                        "ip": d.ip,
                        "scan_id": scan_id,
                        "ports": change.added_ports,
                    })),
                );
            }
            let duration_ms = (outcome.finished_at - outcome.started_at).max(0);
            record_event(
                &state,
                "scan.completed",
                "info",
                format!("Scan complete: {}", record.profile_name),
                format!(
                    "{} device(s) found, {} new, {} offline · {:.1}s · {} target(s)",
                    outcome.devices.len(),
                    merge.new_devices.len(),
                    merge.offline.len(),
                    duration_ms as f32 / 1000.0,
                    outcome.scanned_hosts
                ),
                None,
                true,
                Some(json!({
                    "scan_id": scan_id,
                    "devices_found": outcome.devices.len(),
                    "devices_new": merge.new_devices.len(),
                    "devices_offline": merge.offline.len(),
                    "duration_ms": duration_ms,
                })),
            );
            state.broadcast(
                "scan.updated",
                serde_json::to_value(&record).unwrap_or_default(),
            );
            state.broadcast(
                "device.updated",
                json!({ "scan_id": scan_id, "total": merge.total, "online": merge.online }),
            );
        }
        Err(ScanError::Cancelled) => {
            record.status = "cancelled".into();
            record.finished_at = Some(finished);
            record.progress.phase = "cancelled".into();
            record.progress.message = "Scan cancelled by user".into();
            let _ = state.db.save_scan(&record);
            state.broadcast(
                "scan.updated",
                serde_json::to_value(&record).unwrap_or_default(),
            );
        }
        Err(e) => {
            let message = e.to_string();
            record.status = "failed".into();
            record.finished_at = Some(finished);
            record.error = Some(message.clone());
            record.progress.phase = "failed".into();
            record.progress.message = message.clone();
            let _ = state.db.save_scan(&record);
            record_event(
                &state,
                "scan.failed",
                "critical",
                format!("Scan failed: {}", record.profile_name),
                message,
                None,
                false,
                Some(json!({ "scan_id": scan_id })),
            );
            state.broadcast(
                "scan.updated",
                serde_json::to_value(&record).unwrap_or_default(),
            );
        }
    }
    state.cancel.lock().await.remove(&scan_id);
    state.notify_activity_changed();
}

async fn cancel_scan(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let token = state.cancel.lock().await.get(&id).cloned();
    match token {
        Some(token) => {
            token.cancel();
            Ok(Json(
                json!({ "ok": true, "message": "Cancellation requested" }),
            ))
        }
        None => Err(ApiError::conflict("This scan is not running")),
    }
}

async fn delete_scan(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let scan = state
        .db
        .get_scan(&id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("Scan not found"))?;
    if scan.status == "queued" || scan.status == "running" {
        return Err(ApiError::conflict("Cancel the scan before deleting it"));
    }
    state.db.delete_scan(&id).map_err(ApiError::internal)?;
    Ok(Json(json!({ "ok": true })))
}

// ===========================================================================
// Profiles
// ===========================================================================

async fn list_profiles(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ScanProfile>>, ApiError> {
    Ok(Json(
        state.db.list_all_profiles().map_err(ApiError::internal)?,
    ))
}

async fn create_profile(
    State(state): State<Arc<AppState>>,
    Json(mut profile): Json<ScanProfile>,
) -> Result<Json<ScanProfile>, ApiError> {
    profile.id = format!("custom-{}", &new_id()[..8]);
    profile.builtin = false;
    validate_profile(&mut profile).map_err(ApiError::bad_request)?;
    state
        .db
        .save_profile(&profile)
        .map_err(ApiError::internal)?;
    Ok(Json(profile))
}

async fn update_profile(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(mut profile): Json<ScanProfile>,
) -> Result<Json<ScanProfile>, ApiError> {
    if ScanProfile::builtin(&id).is_some() {
        return Err(ApiError::bad_request(
            "Built-in profiles cannot be edited. Duplicate it to make a custom profile.",
        ));
    }
    if state
        .db
        .get_profile(&id)
        .map_err(ApiError::internal)?
        .is_none()
    {
        return Err(ApiError::not_found("Profile not found"));
    }
    profile.id = id;
    profile.builtin = false;
    validate_profile(&mut profile).map_err(ApiError::bad_request)?;
    state
        .db
        .save_profile(&profile)
        .map_err(ApiError::internal)?;
    Ok(Json(profile))
}

async fn delete_profile(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if ScanProfile::builtin(&id).is_some() {
        return Err(ApiError::bad_request("Built-in profiles cannot be deleted"));
    }
    let removed = state.db.delete_profile(&id).map_err(ApiError::internal)?;
    if !removed {
        return Err(ApiError::not_found("Profile not found"));
    }
    let mut general = state.general.read().await.clone();
    if general.default_profile == id {
        general.default_profile = "balanced".into();
        let _ = state.db.set_setting_json("general", &general);
        *state.general.write().await = general;
    }
    Ok(Json(json!({ "ok": true })))
}

// ===========================================================================
// Schedules
// ===========================================================================

fn clean_schedule_name(name: Option<&str>, fallback: &str) -> String {
    let name = name
        .unwrap_or("")
        .trim()
        .chars()
        .take(64)
        .collect::<String>();
    if name.is_empty() {
        fallback.to_string()
    } else {
        name
    }
}

fn next_run_for(schedule: &Schedule, now: i64) -> Option<i64> {
    if !schedule.enabled {
        return None;
    }
    if let Some(daily) = schedule
        .daily_time
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        next_daily_run_ms(daily, schedule.utc_offset_minutes, now)
    } else {
        Some(now + schedule.interval_minutes.max(1) as i64 * 60_000)
    }
}

fn normalize_daily_time(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => {
            let (h, m) = parse_daily_time(v)
                .ok_or_else(|| "daily time must use HH:MM (24-hour clock)".to_string())?;
            Ok(Some(format!("{h:02}:{m:02}")))
        }
    }
}

fn validate_utc_offset(offset: Option<i32>) -> Result<Option<i32>, String> {
    match offset {
        Some(v) if !(-720..=840).contains(&v) => {
            Err("time zone offset must be between -12:00 and +14:00".into())
        }
        other => Ok(other),
    }
}

fn normalize_schedule_kind(kind: Option<&str>, fallback: &str) -> Result<String, String> {
    let value = kind
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .unwrap_or(fallback)
        .to_ascii_lowercase();
    match value.as_str() {
        "scan" => Ok("scan".into()),
        "speedtest" | "speed_test" | "speed-test" => Ok("speedtest".into()),
        _ => Err("schedule kind must be 'scan' or 'speedtest'".into()),
    }
}

async fn list_schedules(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Schedule>>, ApiError> {
    require_flag(&state, "Scheduled scans", |f| f.schedules).await?;
    let mut list = state.db.list_schedules().map_err(ApiError::internal)?;
    // Fill a next-run estimate for older records.
    let now = now_ms();
    for s in &mut list {
        if s.enabled && s.next_run_at.is_none() {
            s.next_run_at = next_run_for(s, now);
        }
    }
    Ok(Json(list))
}

#[derive(Deserialize)]
pub struct ScheduleCreate {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub interval_minutes: Option<u64>,
    #[serde(default)]
    pub daily_time: Option<String>,
    #[serde(default)]
    pub utc_offset_minutes: Option<i32>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

async fn create_schedule(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ScheduleCreate>,
) -> Result<Json<Schedule>, ApiError> {
    require_flag(&state, "Scheduled scans", |f| f.schedules).await?;
    let kind =
        normalize_schedule_kind(req.kind.as_deref(), "scan").map_err(ApiError::bad_request)?;
    let daily_time =
        normalize_daily_time(req.daily_time.as_deref()).map_err(ApiError::bad_request)?;
    let utc_offset_minutes =
        validate_utc_offset(req.utc_offset_minutes).map_err(ApiError::bad_request)?;
    let interval_minutes = match req.interval_minutes {
        Some(v) => {
            if !(1..=43_200).contains(&v) {
                return Err(ApiError::bad_request(
                    "interval must be between 1 minute and 30 days (43200 minutes)",
                ));
            }
            v
        }
        None if daily_time.is_some() => 1_440,
        None => {
            return Err(ApiError::bad_request(
                "interval must be between 1 minute and 30 days (43200 minutes)",
            ))
        }
    };
    let (profile_id, default_name) = if kind == "speedtest" {
        (String::new(), "Speed test schedule".to_string())
    } else {
        let pid = req
            .profile_id
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .ok_or_else(|| {
                ApiError::bad_request("A scan profile is required for scan schedules")
            })?;
        let profile = state
            .db
            .get_profile(pid)
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::not_found("Scan profile not found"))?;
        (profile.id, format!("{} schedule", profile.name))
    };
    let enabled = req.enabled.unwrap_or(true);
    let now = now_ms();
    let target = if kind == "speedtest" {
        None
    } else {
        req.target
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(64).collect::<String>())
    };
    let mut schedule = Schedule {
        id: new_id(),
        name: clean_schedule_name(req.name.as_deref(), &default_name),
        kind,
        profile_id,
        target,
        interval_minutes,
        daily_time,
        utc_offset_minutes,
        enabled,
        created_at: now,
        last_run_at: None,
        next_run_at: None,
    };
    schedule.next_run_at = next_run_for(&schedule, now);
    state
        .db
        .save_schedule(&schedule)
        .map_err(ApiError::internal)?;
    state.scheduler_wake.notify_one();
    state.notify_activity_changed();
    Ok(Json(schedule))
}

/// Distinguish an omitted field (`None`) from JSON `null` (`Some(None)`), so a
/// PATCH can clear a nullable field by sending `null`.
fn deserialize_present_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

#[derive(Deserialize, Default)]
pub struct SchedulePatch {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    /// `null` or `""` clears the scan target; omit it to keep the current one.
    #[serde(default, deserialize_with = "deserialize_present_option")]
    pub target: Option<Option<String>>,
    #[serde(default)]
    pub interval_minutes: Option<u64>,
    /// Send `""` to clear a daily time and go back to a fixed interval.
    #[serde(default)]
    pub daily_time: Option<String>,
    #[serde(default)]
    pub utc_offset_minutes: Option<i32>,
    #[serde(default)]
    pub clear_utc_offset: Option<bool>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

async fn update_schedule(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(patch): Json<SchedulePatch>,
) -> Result<Json<Schedule>, ApiError> {
    require_flag(&state, "Scheduled scans", |f| f.schedules).await?;
    let mut schedule = state
        .db
        .list_schedules()
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| ApiError::not_found("Schedule not found"))?;
    let mut timing_changed = false;
    if let Some(name) = patch.name {
        schedule.name = clean_schedule_name(Some(&name), &schedule.name);
    }
    if let Some(kind) = patch.kind {
        schedule.kind =
            normalize_schedule_kind(Some(&kind), &schedule.kind).map_err(ApiError::bad_request)?;
        timing_changed = true;
    }
    if schedule.kind == "scan" {
        if let Some(profile_id) = patch.profile_id {
            if state
                .db
                .get_profile(&profile_id)
                .map_err(ApiError::internal)?
                .is_none()
            {
                return Err(ApiError::not_found("Scan profile not found"));
            }
            schedule.profile_id = profile_id;
        }
    } else {
        schedule.profile_id.clear();
        schedule.target = None;
    }
    if let Some(target) = patch.target {
        schedule.target = target
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(64).collect());
    }
    if let Some(daily) = patch.daily_time {
        schedule.daily_time = normalize_daily_time(Some(&daily)).map_err(ApiError::bad_request)?;
        timing_changed = true;
    }
    if let Some(offset) = patch.utc_offset_minutes {
        schedule.utc_offset_minutes =
            validate_utc_offset(Some(offset)).map_err(ApiError::bad_request)?;
        timing_changed = true;
    }
    if patch.clear_utc_offset == Some(true) {
        schedule.utc_offset_minutes = None;
        timing_changed = true;
    }
    if let Some(interval) = patch.interval_minutes {
        if !(1..=43_200).contains(&interval) {
            return Err(ApiError::bad_request(
                "interval must be between 1 minute and 30 days",
            ));
        }
        schedule.interval_minutes = interval;
        timing_changed = true;
    }
    if schedule.daily_time.is_none() && schedule.interval_minutes == 0 {
        schedule.interval_minutes = 60;
    }
    if let Some(enabled) = patch.enabled {
        let was = schedule.enabled;
        schedule.enabled = enabled;
        if enabled && !was {
            timing_changed = true;
        }
    }
    if !schedule.enabled {
        schedule.next_run_at = None;
    } else if timing_changed || schedule.next_run_at.is_none() {
        schedule.next_run_at = next_run_for(&schedule, now_ms());
    }
    state
        .db
        .save_schedule(&schedule)
        .map_err(ApiError::internal)?;
    state.scheduler_wake.notify_one();
    state.notify_activity_changed();
    Ok(Json(schedule))
}

async fn delete_schedule(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_flag(&state, "Scheduled scans", |f| f.schedules).await?;
    let removed = state.db.delete_schedule(&id).map_err(ApiError::internal)?;
    if !removed {
        return Err(ApiError::not_found("Schedule not found"));
    }
    state.notify_activity_changed();
    Ok(Json(json!({ "ok": true })))
}

// ===========================================================================
// Events
// ===========================================================================

#[derive(Deserialize, Default)]
pub struct EventQuery {
    pub limit: Option<usize>,
    pub unread: Option<String>,
    pub device_id: Option<String>,
}

async fn list_events(
    State(state): State<Arc<AppState>>,
    Query(q): Query<EventQuery>,
) -> Result<Json<Vec<EventRecord>>, ApiError> {
    let events = state
        .db
        .list_events(
            q.limit.unwrap_or(100),
            truthy(q.unread.as_deref()),
            q.device_id.as_deref(),
        )
        .map_err(ApiError::internal)?;
    Ok(Json(events))
}

async fn read_event(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    state.db.mark_event_read(&id).map_err(|e| {
        if e.contains("not found") {
            ApiError::not_found(e)
        } else {
            ApiError::internal(e)
        }
    })?;
    state.broadcast("events.updated", json!({ "id": id }));
    Ok(Json(json!({ "ok": true })))
}

async fn read_all_events(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let marked = state
        .db
        .mark_all_events_read()
        .map_err(ApiError::internal)?;
    state.broadcast("events.updated", json!({ "marked": marked }));
    Ok(Json(json!({ "ok": true, "marked": marked })))
}

async fn clear_events(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    // Keep the most recent scan.completed entries? Clearing activity hides alerts;
    // this is an explicit user action from the Activity page.
    let conn = state.db.lock();
    conn.execute("DELETE FROM events", [])
        .map_err(|e| ApiError::internal(e.to_string()))?;
    drop(conn);
    state.broadcast("events.updated", json!({ "cleared": true }));
    Ok(Json(json!({ "ok": true })))
}

// ===========================================================================
// Webhooks
// ===========================================================================

#[derive(Deserialize)]
pub struct WebhookInput {
    #[serde(default)]
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

const WEBHOOK_EVENT_KINDS: &[&str] = &[
    "device.new",
    "device.offline",
    "device.back_online",
    "device.ports",
    "scan.completed",
    "scan.failed",
    "speedtest.completed",
    "system",
];

fn validate_webhook(input: &WebhookInput, id: &str, created_at: i64) -> Result<Webhook, String> {
    let url = input.url.trim();
    let parsed = reqwest::Url::parse(url).map_err(|_| "webhook URL is not valid".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("webhook URL must start with http:// or https://".into());
    }
    if parsed.host_str().is_none() {
        return Err("webhook URL must include a host".into());
    }
    if url.len() > 2048 {
        return Err("webhook URL is too long".into());
    }
    let format = match input
        .format
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .unwrap_or("json")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => "json",
        "slack" => "slack",
        "discord" => "discord",
        "ntfy" => "ntfy",
        other => {
            return Err(format!(
                "unknown webhook format '{other}'; use json, slack, discord or ntfy"
            ))
        }
    };
    let mut events: Vec<String> = Vec::new();
    for ev in &input.events {
        if !WEBHOOK_EVENT_KINDS.contains(&ev.as_str()) {
            return Err(format!("unknown webhook event '{ev}'"));
        }
        if !events.contains(ev) {
            events.push(ev.clone());
        }
    }
    let name = input.name.trim();
    let name = if name.is_empty() {
        parsed.host_str().unwrap_or("Webhook").to_string()
    } else {
        name.chars().take(64).collect()
    };
    let secret = input
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(256).collect::<String>());
    Ok(Webhook {
        id: id.to_string(),
        name,
        url: url.to_string(),
        secret,
        format: format.to_string(),
        events,
        enabled: input.enabled,
        created_at,
        last_status: None,
        last_triggered_at: None,
    })
}

async fn list_webhooks(State(state): State<Arc<AppState>>) -> Result<Json<Vec<Webhook>>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    Ok(Json(state.db.list_webhooks().map_err(ApiError::internal)?))
}

async fn create_webhook(
    State(state): State<Arc<AppState>>,
    Json(input): Json<WebhookInput>,
) -> Result<Json<Webhook>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    let count = state.db.list_webhooks().map_err(ApiError::internal)?.len();
    if count >= 20 {
        return Err(ApiError::bad_request("webhook limit reached (20)"));
    }
    let hook = validate_webhook(&input, &new_id(), now_ms()).map_err(ApiError::bad_request)?;
    state.db.save_webhook(&hook).map_err(ApiError::internal)?;
    Ok(Json(hook))
}

async fn update_webhook(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<WebhookInput>,
) -> Result<Json<Webhook>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    let existing = state
        .db
        .list_webhooks()
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| ApiError::not_found("Webhook not found"))?;
    let mut hook =
        validate_webhook(&input, &id, existing.created_at).map_err(ApiError::bad_request)?;
    hook.last_status = existing.last_status;
    hook.last_triggered_at = existing.last_triggered_at;
    if input
        .format
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        hook.format = existing.format;
    }
    // An omitted/empty secret preserves the existing secret; use a single space to clear it explicitly.
    if input.secret.as_deref() == Some(" ") {
        hook.secret = None;
    } else if input
        .secret
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        hook.secret = existing.secret;
    }
    state.db.save_webhook(&hook).map_err(ApiError::internal)?;
    Ok(Json(hook))
}

async fn webhook_deliveries(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<WebhookDelivery>>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    let exists = state
        .db
        .list_webhooks()
        .map_err(ApiError::internal)?
        .iter()
        .any(|w| w.id == id);
    if !exists {
        return Err(ApiError::not_found("Webhook not found"));
    }
    let list = state
        .db
        .list_webhook_deliveries(&id, 25)
        .map_err(ApiError::internal)?;
    Ok(Json(list))
}

async fn delete_webhook(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    let removed = state.db.delete_webhook(&id).map_err(ApiError::internal)?;
    if !removed {
        return Err(ApiError::not_found("Webhook not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn test_webhook(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_flag(&state, "Webhooks", |f| f.webhooks).await?;
    let mut hook = state
        .db
        .list_webhooks()
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| ApiError::not_found("Webhook not found"))?;
    let now = now_ms();
    let ev = EventRecord {
        id: new_id(),
        kind: "webhook.test".into(),
        severity: "info".into(),
        title: "Webhook test".into(),
        message: format!(
            "This is a test delivery from Lantern ({}).",
            lantern_core::hostname_string()
        ),
        device_id: None,
        created_at: now,
        read: true,
        data: Some(json!({ "test": true })),
    };
    let ok = deliver_webhook(&state, &mut hook, &ev, true).await;
    let status = hook.last_status.clone().unwrap_or_default();
    if ok {
        let http = status.trim_start_matches("ok: ");
        Ok(Json(
            json!({ "ok": true, "message": format!("Webhook delivered ({http})"), "status": status }),
        ))
    } else {
        let err = status.trim_start_matches("failed: ");
        Ok(Json(
            json!({ "ok": false, "message": format!("Webhook delivery failed: {err}"), "status": status }),
        ))
    }
}

// ===========================================================================
// Tools
// ===========================================================================

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

fn tool_error(message: String, started: Instant) -> Json<ToolResult> {
    Json(ToolResult {
        ok: false,
        summary: message.clone(),
        output: message,
        data: None,
        duration_ms: elapsed_ms(started),
    })
}

async fn tool_ping(
    State(state): State<Arc<AppState>>,
    Json(req): Json<HostRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Ping tool", |f| f.tool_ping).await?;
    let started = Instant::now();
    match tools::ping(&req.host, req.count).await {
        Ok(r) => {
            let avg = r
                .avg_ms
                .map(|v| format!("{v:.1} ms"))
                .unwrap_or_else(|| "n/a".into());
            let summary = if r.received == 0 {
                format!("No replies from {} ({} sent)", req.host, r.sent)
            } else {
                format!(
                    "{} of {} replies from {} · {}% loss · avg {}",
                    r.received, r.sent, req.host, r.loss_percent as u32, avg
                )
            };
            let ok = r.received > 0;
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok,
                summary,
                output: r.output.clone(),
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn tool_traceroute(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TracerouteRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Traceroute tool", |f| f.tool_traceroute).await?;
    let started = Instant::now();
    match tools::traceroute(&req.host, req.max_hops).await {
        Ok(r) => {
            let summary = format!("{} hop(s) to {}", r.hops.len(), r.host);
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok: !r.hops.is_empty(),
                summary,
                output: r.output.clone(),
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn tool_dns(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DnsRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "DNS lookup tool", |f| f.tool_dns).await?;
    let started = Instant::now();
    match tools::dns_lookup(&req.name, req.record_type.as_deref()).await {
        Ok(r) => {
            let output = r
                .answers
                .iter()
                .map(|a| format!("{:<6} {}", a.record_type, a.value))
                .collect::<Vec<_>>()
                .join("\n");
            let summary = format!(
                "{} {} record(s) for {}",
                r.answers.len(),
                r.record_type,
                r.name
            );
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok: true,
                summary,
                output,
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn tool_portscan(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PortScanRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Port scan tool", |f| f.tool_portscan).await?;
    let started = Instant::now();
    match tools::port_scan(
        &req.host,
        req.ports.as_deref(),
        req.timeout_ms,
        req.concurrency,
    )
    .await
    {
        Ok(r) => {
            let output = if r.ports.is_empty() {
                format!(
                    "No open TCP ports found on {} among {} scanned port(s).",
                    r.host, r.scanned
                )
            } else {
                r.ports
                    .iter()
                    .map(|p| {
                        let banner = p
                            .banner
                            .as_deref()
                            .map(|b| format!("  · {b}"))
                            .unwrap_or_default();
                        format!("{}/{}  {:<16}{}", p.port, p.protocol, p.service, banner)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let summary = format!(
                "{} open port(s) on {} ({} scanned in {} ms)",
                r.ports.len(),
                r.host,
                r.scanned,
                r.duration_ms
            );
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok: true,
                summary,
                output,
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn tool_whois(
    State(state): State<Arc<AppState>>,
    Json(req): Json<WhoisRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "WHOIS tool", |f| f.tool_whois).await?;
    let started = Instant::now();
    match tools::whois(&req.query).await {
        Ok(r) => {
            let summary = format!("WHOIS response for {} from {}", r.query, r.server);
            let output = r.output.clone();
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok: true,
                summary,
                output,
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn tool_wol(
    State(state): State<Arc<AppState>>,
    Json(req): Json<WolRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Wake-on-LAN", |f| f.tool_wol).await?;
    let started = Instant::now();
    match tools::wake_on_lan(&req.mac, req.broadcast.as_deref()).await {
        Ok(targets) => {
            let summary = format!("Magic packet sent to {} broadcast target(s)", targets.len());
            let output = format!(
                "Wake-on-LAN packet for {} sent to:\n{}",
                req.mac,
                targets.join("\n")
            );
            let data = json!({ "mac": req.mac, "targets": targets });
            Ok(Json(ToolResult {
                ok: true,
                summary,
                output,
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

struct SpeedtestRunning<'a>(&'a AtomicBool);

impl Drop for SpeedtestRunning<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn record_speedtest(
    state: &Arc<AppState>,
    r: &SpeedTestResult,
    scheduled: bool,
) -> Result<(), ApiError> {
    state.db.insert_speedtest(r).map_err(ApiError::internal)?;
    state.broadcast(
        "speedtest.completed",
        serde_json::to_value(r).unwrap_or_default(),
    );
    record_event(
        state,
        "speedtest.completed",
        "info",
        if scheduled {
            "Scheduled speed test complete"
        } else {
            "Speed test complete"
        },
        format!(
            "↓ {:.1} Mbps · ↑ {:.1} Mbps · {} ms ping",
            r.download_mbps,
            r.upload_mbps,
            r.ping_ms.round() as u64
        ),
        None,
        true,
        Some(serde_json::to_value(r).unwrap_or_default()),
    );
    Ok(())
}

/// Run a speed test for a due schedule, then store it and record an event.
async fn run_scheduled_speedtest(state: Arc<AppState>) {
    let result = tools::speedtest(None).await;
    match result {
        Ok(r) => {
            if let Err(e) = record_speedtest(&state, &r, true).await {
                tracing::warn!("could not store scheduled speed test: {}", e.message);
            }
        }
        Err(e) => {
            tracing::warn!("scheduled speed test failed: {e}");
            record_event(
                &state,
                "speedtest.failed",
                "warning",
                "Scheduled speed test failed",
                e,
                None,
                false,
                None,
            );
        }
    }
    state.speedtest_running.store(false, Ordering::SeqCst);
}

async fn tool_speedtest(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SpeedtestRequest>,
) -> Result<Json<ToolResult>, ApiError> {
    require_flag(&state, "Speed test", |f| f.speedtest).await?;
    if state
        .speedtest_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(ApiError::conflict(
            "A speed test is already running. Wait for it to finish.",
        ));
    }
    let _running = SpeedtestRunning(&state.speedtest_running);
    let started = Instant::now();
    match tools::speedtest(req.duration_secs).await {
        Ok(r) => {
            record_speedtest(&state, &r, false).await?;
            let summary = format!(
                "↓ {:.1} Mbps · ↑ {:.1} Mbps · ping {:.0} ms",
                r.download_mbps, r.upload_mbps, r.ping_ms
            );
            let output = format!(
                "Download: {:.2} Mbps\nUpload:   {:.2} Mbps\nPing:     {:.1} ms (jitter {:.1} ms)\nServer:   {}\nData:     {:.1} MB down / {:.1} MB up",
                r.download_mbps,
                r.upload_mbps,
                r.ping_ms,
                r.jitter_ms,
                r.server,
                r.bytes_downloaded as f64 / 1_000_000.0,
                r.bytes_uploaded as f64 / 1_000_000.0
            );
            let data = serde_json::to_value(&r).unwrap_or_default();
            Ok(Json(ToolResult {
                ok: true,
                summary,
                output,
                data: Some(data),
                duration_ms: elapsed_ms(started),
            }))
        }
        Err(e) => Ok(tool_error(e, started)),
    }
}

async fn list_speedtests(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SpeedTestResult>>, ApiError> {
    require_flag(&state, "Speed test", |f| f.speedtest).await?;
    Ok(Json(
        state.db.list_speedtests(30).map_err(ApiError::internal)?,
    ))
}

async fn export_data(State(state): State<Arc<AppState>>) -> Result<Response, ApiError> {
    let devices = state.db.list_devices().map_err(ApiError::internal)?;
    let profiles = state.db.list_all_profiles().map_err(ApiError::internal)?;
    let scans = state.db.list_scans(200).map_err(ApiError::internal)?;
    let events = state
        .db
        .list_events(1000, false, None)
        .map_err(ApiError::internal)?;
    let speedtests = state.db.list_speedtests(100).map_err(ApiError::internal)?;
    let schedules = state.db.list_schedules().map_err(ApiError::internal)?;
    let webhooks = state.db.list_webhooks().map_err(ApiError::internal)?;
    let settings = json!({
        "features": state.flags().await,
        "general": state.general.read().await.clone(),
    });
    let export = json!({
        "exported_at": now_ms(),
        "format": "lantern-export-v1",
        "version": state.version,
        "hostname": lantern_core::hostname_string(),
        "devices": devices,
        "profiles": profiles,
        "scans": scans,
        "events": events,
        "speedtests": speedtests,
        "schedules": schedules,
        "webhooks": webhooks,
        "settings": settings,
    });
    let body = serde_json::to_string_pretty(&export).unwrap_or_default();
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let mut resp = body.into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Ok(v) = header::HeaderValue::from_str(&format!(
        "attachment; filename=\"lantern-export-{stamp}.json\""
    )) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(resp)
}

#[derive(Deserialize, Default)]
struct ImportSettings {
    #[serde(default)]
    features: Option<FeatureFlags>,
    #[serde(default)]
    general: Option<GeneralSettings>,
}

#[derive(Deserialize, Default)]
struct ImportPayload {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    devices: Vec<Device>,
    #[serde(default)]
    profiles: Vec<ScanProfile>,
    #[serde(default)]
    scans: Vec<ScanRecord>,
    #[serde(default)]
    events: Vec<EventRecord>,
    #[serde(default)]
    speedtests: Vec<SpeedTestResult>,
    #[serde(default)]
    schedules: Vec<Schedule>,
    #[serde(default)]
    webhooks: Vec<Webhook>,
    #[serde(default)]
    settings: Option<ImportSettings>,
}

/// Restore a backup made by `/api/export`. Items are added or updated by ID;
/// existing items that are not in the backup are kept.
async fn import_data(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ImportPayload>,
) -> Result<Json<Value>, ApiError> {
    if let Some(fmt) = payload.format.as_deref() {
        if fmt != "lantern-export-v1" {
            return Err(ApiError::bad_request(format!(
                "unsupported export format '{fmt}'; expected lantern-export-v1"
            )));
        }
    }
    let mut imported = serde_json::Map::new();
    let mut skipped = serde_json::Map::new();

    let (mut n, mut s) = (0usize, 0usize);
    for mut d in payload.devices {
        if d.id.trim().is_empty() {
            if let Some(mac) = d.mac.as_deref().filter(|m| !m.trim().is_empty()) {
                d.id = mac.to_string();
            } else if let Some(ip) = d.ip.as_deref().filter(|i| !i.trim().is_empty()) {
                d.id = format!("ip:{ip}");
            } else {
                s += 1;
                continue;
            }
        }
        match state.db.upsert_device(&d) {
            Ok(_) => n += 1,
            Err(_) => s += 1,
        }
    }
    imported.insert("devices".into(), json!(n));
    skipped.insert("devices".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for mut p in payload.profiles {
        if p.id.trim().is_empty() || ScanProfile::builtin(&p.id).is_some() {
            s += 1;
            continue;
        }
        p.builtin = false;
        if scanner::validate_profile(&mut p).is_err() || state.db.save_profile(&p).is_err() {
            s += 1;
        } else {
            n += 1;
        }
    }
    imported.insert("profiles".into(), json!(n));
    skipped.insert("profiles".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for sc in payload.scans {
        if sc.id.trim().is_empty() || state.db.save_scan(&sc).is_err() {
            s += 1;
        } else {
            n += 1;
        }
    }
    imported.insert("scans".into(), json!(n));
    skipped.insert("scans".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for mut ev in payload.events {
        if ev.id.trim().is_empty() {
            ev.id = new_id();
        }
        if state.db.upsert_event(&ev).is_err() {
            s += 1;
        } else {
            n += 1;
        }
    }
    imported.insert("events".into(), json!(n));
    skipped.insert("events".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for mut st in payload.speedtests {
        if st.id.trim().is_empty() {
            st.id = new_id();
        }
        if state.db.insert_speedtest(&st).is_err() {
            s += 1;
        } else {
            n += 1;
        }
    }
    imported.insert("speedtests".into(), json!(n));
    skipped.insert("speedtests".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for mut sch in payload.schedules {
        if sch.id.trim().is_empty() {
            sch.id = new_id();
        }
        let Ok(kind) = normalize_schedule_kind(Some(&sch.kind), "scan") else {
            s += 1;
            continue;
        };
        sch.kind = kind;
        if sch.daily_time.is_some() {
            match normalize_daily_time(sch.daily_time.as_deref()) {
                Ok(v) => sch.daily_time = v,
                Err(_) => {
                    s += 1;
                    continue;
                }
            }
        }
        if validate_utc_offset(sch.utc_offset_minutes).is_err() {
            s += 1;
            continue;
        }
        sch.interval_minutes = sch.interval_minutes.clamp(1, 43_200);
        if sch.kind == "scan"
            && state
                .db
                .get_profile(&sch.profile_id)
                .map_err(ApiError::internal)?
                .is_none()
        {
            s += 1;
            continue;
        }
        if sch.kind == "speedtest" {
            sch.profile_id.clear();
            sch.target = None;
        }
        if sch.enabled && sch.next_run_at.is_none() {
            sch.next_run_at = next_run_for(&sch, now_ms());
        }
        if state.db.save_schedule(&sch).is_err() {
            s += 1;
        } else {
            n += 1;
        }
    }
    imported.insert("schedules".into(), json!(n));
    skipped.insert("schedules".into(), json!(s));

    let (mut n, mut s) = (0usize, 0usize);
    for w in payload.webhooks {
        let id = if w.id.trim().is_empty() {
            new_id()
        } else {
            w.id.clone()
        };
        let created_at = if w.created_at > 0 {
            w.created_at
        } else {
            now_ms()
        };
        let input = WebhookInput {
            name: w.name.clone(),
            url: w.url.clone(),
            secret: w.secret.clone(),
            format: Some(w.format.clone()),
            events: w.events.clone(),
            enabled: w.enabled,
        };
        match validate_webhook(&input, &id, created_at) {
            Ok(mut hook) => {
                hook.last_status = w.last_status;
                hook.last_triggered_at = w.last_triggered_at;
                if state.db.save_webhook(&hook).is_err() {
                    s += 1;
                } else {
                    n += 1;
                }
            }
            Err(_) => s += 1,
        }
    }
    imported.insert("webhooks".into(), json!(n));
    skipped.insert("webhooks".into(), json!(s));

    if let Some(settings) = payload.settings {
        if let Some(features) = settings.features {
            state
                .db
                .set_setting_json("features", &features)
                .map_err(ApiError::internal)?;
            *state.features.write().await = features;
        }
        if let Some(mut general) = settings.general {
            let name = general
                .network_name
                .trim()
                .chars()
                .take(48)
                .collect::<String>();
            general.network_name = if name.is_empty() {
                "My Network".into()
            } else {
                name
            };
            if state
                .db
                .get_profile(&general.default_profile)
                .map_err(ApiError::internal)?
                .is_none()
            {
                general.default_profile = "balanced".into();
            }
            general.scan_retention_days = general.scan_retention_days.min(3650);
            general.event_retention_days = general.event_retention_days.min(3650);
            general.speedtest_retention_days = general.speedtest_retention_days.min(3650);
            state
                .db
                .set_setting_json("general", &general)
                .map_err(ApiError::internal)?;
            *state.general.write().await = general;
        }
    }
    state.broadcast("settings.updated", json!({ "imported": imported }));
    state.notify_activity_changed();
    Ok(Json(
        json!({ "ok": true, "imported": imported, "skipped": skipped }),
    ))
}

// ===========================================================================
// WebSocket live events
// ===========================================================================

async fn ws_events(State(state): State<Arc<AppState>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| ws_loop(socket, state))
}

async fn ws_loop(socket: WebSocket, state: Arc<AppState>) {
    let (mut tx, mut rx) = socket.split();
    let mut ev_rx = state.events_tx.subscribe();
    let hello = LiveEvent {
        kind: "hello".into(),
        data: json!({ "version": state.version, "mode": state.mode().as_str() }),
        at: now_ms(),
    };
    if let Ok(text) = serde_json::to_string(&hello) {
        if tx.send(Message::text(text)).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            ev = ev_rx.recv() => {
                match ev {
                    Ok(ev) => {
                        if let Ok(text) = serde_json::to_string(&ev) {
                            if tx.send(Message::text(text)).await.is_err() { break; }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let msg = json!({ "kind": "resync", "data": {}, "at": now_ms() }).to_string();
                        if tx.send(Message::text(msg)).await.is_err() { break; }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if text.as_str() == "ping" || text.as_str().contains("\"ping\"") {
                            let msg = json!({ "kind": "pong", "data": {}, "at": now_ms() }).to_string();
                            if tx.send(Message::text(msg)).await.is_err() { break; }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

// ===========================================================================
// Prometheus metrics
// ===========================================================================

async fn metrics(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    {
        let flags = state.flags().await;
        if !flags.prometheus {
            return (StatusCode::NOT_FOUND, "metrics are disabled\n").into_response();
        }
    }
    if !state.config.disable_auth && auth::optional_auth(&state, &headers).is_none() {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"lantern\"")],
            "authentication required: use an API token as a Bearer token\n",
        )
            .into_response();
    }
    let devices = state.db.list_devices().unwrap_or_default();
    let scans = state.db.list_scans(500).unwrap_or_default();
    let unread = state.db.unread_event_count().unwrap_or(0);
    let speeds = state.db.list_speedtests(1).unwrap_or_default();
    let online = devices.iter().filter(|d| d.online).count();
    let untrusted = devices
        .iter()
        .filter(|d| !d.ignored && d.trusted != Some(true))
        .count();
    let failed_scans = scans.iter().filter(|s| s.status == "failed").count();
    let mut out = String::new();
    use std::fmt::Write as _;
    let _ = writeln!(
        out,
        "# HELP lantern_build_info Build information for this Lantern agent."
    );
    let _ = writeln!(out, "# TYPE lantern_build_info gauge");
    let _ = writeln!(
        out,
        "lantern_build_info{{version=\"{}\"}} 1",
        state.version.replace('"', "")
    );
    let _ = writeln!(out, "# HELP lantern_devices_total Number of known devices.");
    let _ = writeln!(out, "# TYPE lantern_devices_total gauge");
    let _ = writeln!(out, "lantern_devices_total {}", devices.len());
    let _ = writeln!(
        out,
        "# HELP lantern_devices_online Number of devices online in the latest scan."
    );
    let _ = writeln!(out, "# TYPE lantern_devices_online gauge");
    let _ = writeln!(out, "lantern_devices_online {online}");
    let _ = writeln!(
        out,
        "# HELP lantern_devices_untrusted Number of non-ignored devices not marked trusted."
    );
    let _ = writeln!(out, "# TYPE lantern_devices_untrusted gauge");
    let _ = writeln!(out, "lantern_devices_untrusted {untrusted}");
    let _ = writeln!(
        out,
        "# HELP lantern_devices_by_type Number of devices by category."
    );
    let _ = writeln!(out, "# TYPE lantern_devices_by_type gauge");
    let mut by_type: HashMap<&str, usize> = HashMap::new();
    for d in &devices {
        *by_type.entry(d.effective_type()).or_insert(0) += 1;
    }
    for (k, v) in by_type {
        let _ = writeln!(
            out,
            "lantern_devices_by_type{{type=\"{}\"}} {}",
            k.replace('"', ""),
            v
        );
    }
    let _ = writeln!(
        out,
        "# HELP lantern_scans_total Number of stored scans (last 500)."
    );
    let _ = writeln!(out, "# TYPE lantern_scans_total gauge");
    let _ = writeln!(out, "lantern_scans_total {}", scans.len());
    let _ = writeln!(out, "lantern_scans_failed_total {failed_scans}");
    let _ = writeln!(out, "lantern_events_unread {unread}");
    let _ = writeln!(out, "# TYPE lantern_events_unread gauge");
    if let Some(s) = speeds.first() {
        let _ = writeln!(
            out,
            "# HELP lantern_speedtest_download_mbps Latest download speed in megabits per second."
        );
        let _ = writeln!(out, "# TYPE lantern_speedtest_download_mbps gauge");
        let _ = writeln!(
            out,
            "lantern_speedtest_download_mbps {:.3}",
            s.download_mbps
        );
        let _ = writeln!(out, "lantern_speedtest_upload_mbps {:.3}", s.upload_mbps);
        let _ = writeln!(out, "lantern_speedtest_ping_ms {:.3}", s.ping_ms);
        let _ = writeln!(
            out,
            "lantern_speedtest_timestamp_seconds {}",
            s.created_at / 1000
        );
    }
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        out,
    )
        .into_response()
}

// ===========================================================================
// Background scheduler + startup helpers
// ===========================================================================

/// Fresh agents get one default monitoring schedule so they watch the network
/// out of the box. It is seeded once: if the user deletes it, it stays deleted.
fn ensure_default_monitor(state: &Arc<AppState>) {
    if state.mode() != ServerMode::Agent {
        return;
    }
    if state
        .db
        .get_setting("default_monitor_seeded")
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let existing = state.db.list_schedules().unwrap_or_default();
    if existing.is_empty() {
        let now = now_ms();
        let interval_minutes = 30;
        let schedule = Schedule {
            id: new_id(),
            name: "Background monitor".into(),
            kind: "scan".into(),
            profile_id: "quick".into(),
            target: None,
            interval_minutes,
            daily_time: None,
            utc_offset_minutes: None,
            enabled: true,
            created_at: now,
            last_run_at: None,
            // Give the user a few minutes before the first automatic scan.
            next_run_at: Some(now + 5 * 60_000),
        };
        match state.db.save_schedule(&schedule) {
            Ok(_) => tracing::info!(
                "seeded default 'Background monitor' schedule (Quick scan every {interval_minutes} minutes)"
            ),
            Err(e) => tracing::warn!("could not seed default monitoring schedule: {e}"),
        }
    }
    let _ = state.db.set_setting("default_monitor_seeded", "1");
}

pub fn ensure_background_tasks(state: &Arc<AppState>) {
    if state.mode() != ServerMode::Agent {
        return;
    }
    ensure_default_monitor(state);
    if state.scheduler_started.swap(true, Ordering::SeqCst) {
        return;
    }
    let scheduler_state = state.clone();
    tokio::spawn(async move {
        scheduler_loop(scheduler_state).await;
    });
    let net_state = state.clone();
    tokio::spawn(async move {
        let _ = get_network_cached(&net_state, false).await;
    });
    let relay_state = state.clone();
    tokio::spawn(async move {
        let cfg = relay_state.relay_config();
        if !cfg.relay_url.trim().is_empty() || cfg.enabled || !cfg.token.is_empty() {
            relay_client::apply_config(&relay_state, cfg).await;
        }
    });
}

async fn scheduler_loop(state: Arc<AppState>) {
    let mut last_retention = Instant::now() - Duration::from_secs(3_600);
    loop {
        if last_retention.elapsed() >= Duration::from_secs(3_600) {
            last_retention = Instant::now();
            if let Err(e) = run_retention(&state).await {
                tracing::warn!("retention cleanup failed: {e}");
            }
        }
        // Respect the "Scheduled scans" feature flag: paused flag pauses all schedules.
        if state.flags().await.schedules {
            let now = now_ms();
            let due: Vec<Schedule> = state
                .db
                .list_schedules()
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.enabled && s.next_run_at.map(|t| t <= now).unwrap_or(true))
                .collect();
            for mut schedule in due {
                if schedule.kind == "speedtest" {
                    if !state.flags().await.speedtest {
                        schedule.next_run_at = Some(now_ms() + 60_000);
                        let _ = state.db.save_schedule(&schedule);
                        continue;
                    }
                    if state
                        .speedtest_running
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                    {
                        let speed_state = state.clone();
                        tokio::spawn(async move {
                            run_scheduled_speedtest(speed_state).await;
                        });
                        let now = now_ms();
                        schedule.last_run_at = Some(now);
                        schedule.next_run_at = next_run_for(&schedule, now);
                        let _ = state.db.save_schedule(&schedule);
                        state.broadcast(
                            "schedules.updated",
                            serde_json::to_value(&schedule).unwrap_or_default(),
                        );
                        state.notify_activity_changed();
                    } else {
                        schedule.next_run_at = Some(now_ms() + 60_000);
                        let _ = state.db.save_schedule(&schedule);
                    }
                    continue;
                }
                let running = state
                    .db
                    .list_scans(10)
                    .unwrap_or_default()
                    .iter()
                    .any(|s| s.status == "queued" || s.status == "running");
                if running {
                    break;
                }
                let req = PendingScan {
                    profile_id: Some(schedule.profile_id.clone()),
                    profile: None,
                    targets: schedule
                        .target
                        .iter()
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect(),
                };
                match enqueue_scan(&state, req, format!("schedule:{}", schedule.name)).await {
                    Ok(_) => {
                        let now = now_ms();
                        schedule.last_run_at = Some(now);
                        schedule.next_run_at = next_run_for(&schedule, now);
                        let _ = state.db.save_schedule(&schedule);
                        state.broadcast(
                            "schedules.updated",
                            serde_json::to_value(&schedule).unwrap_or_default(),
                        );
                        state.notify_activity_changed();
                    }
                    Err(e) => {
                        tracing::warn!(
                            "scheduled scan '{}' could not start: {}",
                            schedule.name,
                            e.message
                        );
                        schedule.next_run_at = Some(now_ms() + 60_000);
                        let _ = state.db.save_schedule(&schedule);
                        state.notify_activity_changed();
                    }
                }
            }
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(10)) => {}
            _ = state.scheduler_wake.notified() => {}
        }
    }
}

/// Create an `AppState` from disk settings and start background tasks.
pub fn create_state(config: crate::state::ServerConfig) -> Result<Arc<AppState>, String> {
    let db_path = config.data_dir.join("lantern.db");
    let db = lantern_core::Db::open(&db_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&config.data_dir, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = db.mark_interrupted_scans();
    if let Some(user) = auth::ensure_admin_from_env(&db)? {
        tracing::info!("created initial admin user '{user}' from LANTERN_ADMIN_PASSWORD");
    }
    let state = AppState::new(config, db);
    ensure_background_tasks(&state);
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_validation_rejects_bad_urls_and_events() {
        let base = WebhookInput {
            name: "".into(),
            url: "ftp://example.com/hook".into(),
            secret: None,
            format: None,
            events: vec![],
            enabled: true,
        };
        assert!(validate_webhook(&base, "id", 1).is_err());
        let mut good = base;
        good.url = "https://example.com/hook".into();
        good.events = vec!["device.new".into(), "nope".into()];
        assert!(validate_webhook(&good, "id", 1).is_err());
        good.events = vec!["device.new".into(), "device.new".into()];
        let hook = validate_webhook(&good, "id", 1).unwrap();
        assert_eq!(hook.name, "example.com");
        assert_eq!(hook.events, vec!["device.new".to_string()]);
        assert_eq!(hook.format, "json");

        good.format = Some("slack".into());
        assert_eq!(validate_webhook(&good, "id", 1).unwrap().format, "slack");
        good.format = Some("carrier-pigeon".into());
        assert!(validate_webhook(&good, "id", 1).is_err());
        good.format = None;
        good.events = vec!["device.ports".into(), "speedtest.completed".into()];
        assert!(validate_webhook(&good, "id", 1).is_ok());
    }

    #[test]
    fn uptime_percent_handles_transitions_and_partial_history() {
        let hour = 3_600_000i64;
        let now = 100 * hour;
        // Always online for 24 hours.
        assert_eq!(
            uptime_percent(&[(76 * hour, true)], 76 * hour, now),
            Some(100.0)
        );
        // Offline for the second half of the window.
        let p = uptime_percent(&[(76 * hour, true), (88 * hour, false)], 76 * hour, now).unwrap();
        assert!((p - 50.0).abs() < 0.01, "got {p}");
        // Only one transition, after the window starts: history starts there.
        let p = uptime_percent(&[(98 * hour, true)], 76 * hour, now).unwrap();
        assert_eq!(p, 100.0);
        // No samples at all.
        assert_eq!(uptime_percent(&[], 76 * hour, now), None);
        // Baseline before the window is counted from the window start.
        let p = uptime_percent(&[(70 * hour, false), (82 * hour, true)], 76 * hour, now).unwrap();
        assert!((p - 75.0).abs() < 0.01, "got {p}");
    }

    #[test]
    fn daily_schedule_helpers_validate_input() {
        assert_eq!(
            normalize_daily_time(Some("8:05")).unwrap().as_deref(),
            Some("08:05")
        );
        assert_eq!(normalize_daily_time(Some("  ")).unwrap(), None);
        assert!(normalize_daily_time(Some("25:00")).is_err());
        assert_eq!(normalize_schedule_kind(None, "scan").unwrap(), "scan");
        assert_eq!(
            normalize_schedule_kind(Some("speedtest"), "scan").unwrap(),
            "speedtest"
        );
        assert!(normalize_schedule_kind(Some("party"), "scan").is_err());
        assert!(validate_utc_offset(Some(900)).is_err());
        assert_eq!(validate_utc_offset(Some(-300)).unwrap(), Some(-300));
        assert_eq!(validate_retention_days("x", 3650).unwrap(), 3650);
        assert!(validate_retention_days("x", 3651).is_err());

        let now = 1_700_000_000_000i64;
        let next = next_daily_run_ms("08:00", Some(120), now).unwrap();
        assert!(next > now);
        let s = Schedule {
            id: "s".into(),
            name: "daily".into(),
            kind: "scan".into(),
            profile_id: "quick".into(),
            target: None,
            interval_minutes: 1440,
            daily_time: Some("08:00".into()),
            utc_offset_minutes: Some(120),
            enabled: true,
            created_at: now,
            last_run_at: None,
            next_run_at: Some(next),
        };
        assert_eq!(next_run_for(&s, now), Some(next));
    }

    fn test_state(disable_auth: bool) -> Arc<AppState> {
        let mut config = crate::state::ServerConfig::new(
            ServerMode::Agent,
            "127.0.0.1".parse().unwrap(),
            0,
            std::path::PathBuf::from("/tmp/lantern-unused"),
        );
        config.disable_auth = disable_auth;
        AppState::new(config, lantern_core::Db::open_in_memory().unwrap())
    }

    #[tokio::test]
    async fn export_and_import_roundtrip_keeps_schedules_and_webhooks() {
        use axum::body::Body;
        use tower::ServiceExt;

        let source = test_state(true);
        let device: Device = serde_json::from_value(json!({
            "id": "aa:bb:cc:dd:ee:ff",
            "mac": "aa:bb:cc:dd:ee:ff",
            "ip": "192.168.1.10",
            "hostname": "laptop",
            "first_seen": 1000,
            "last_seen": 2000,
            "online": true
        }))
        .unwrap();
        source.db.upsert_device(&device).unwrap();
        let now = now_ms();
        source
            .db
            .save_schedule(&Schedule {
                id: "sched-1".into(),
                name: "Nightly".into(),
                kind: "scan".into(),
                profile_id: "quick".into(),
                target: None,
                interval_minutes: 60,
                daily_time: Some("03:00".into()),
                utc_offset_minutes: Some(60),
                enabled: true,
                created_at: now,
                last_run_at: None,
                next_run_at: None,
            })
            .unwrap();
        source
            .db
            .save_webhook(&Webhook {
                id: "hook-1".into(),
                name: "Chat".into(),
                url: "https://example.com/hook".into(),
                secret: Some("s3cret".into()),
                format: "slack".into(),
                events: vec!["device.ports".into()],
                enabled: true,
                created_at: now,
                last_status: None,
                last_triggered_at: None,
            })
            .unwrap();

        let res = build_router(source.clone())
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/export")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let exported: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(exported["format"], "lantern-export-v1");
        assert_eq!(exported["schedules"].as_array().unwrap().len(), 1);
        assert_eq!(exported["webhooks"].as_array().unwrap().len(), 1);

        let target = test_state(true);
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/import")
            .header("content-type", "application/json")
            .body(Body::from(exported.to_string()))
            .unwrap();
        let res = build_router(target.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["imported"]["devices"], 1);
        assert_eq!(result["imported"]["schedules"], 1);
        assert_eq!(result["imported"]["webhooks"], 1);
        assert_eq!(target.db.list_devices().unwrap().len(), 1);
        let schedules = target.db.list_schedules().unwrap();
        assert_eq!(schedules.len(), 1);
        assert_eq!(schedules[0].daily_time.as_deref(), Some("03:00"));
        let hooks = target.db.list_webhooks().unwrap();
        assert_eq!(hooks.len(), 1);
        assert_eq!(hooks[0].format, "slack");
        assert_eq!(hooks[0].secret.as_deref(), Some("s3cret"));

        // Unknown formats are rejected.
        let bad = axum::http::Request::builder()
            .method("POST")
            .uri("/api/import")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"format":"something-else"}"#))
            .unwrap();
        let res = build_router(target).oneshot(bad).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn schedule_target_and_webhook_secret_can_be_cleared() {
        use axum::body::Body;
        use tower::ServiceExt;

        let state = test_state(true);
        let now = now_ms();
        state
            .db
            .save_schedule(&Schedule {
                id: "sched-clear".into(),
                name: "With target".into(),
                kind: "scan".into(),
                profile_id: "quick".into(),
                target: Some("192.168.1.0/24".into()),
                interval_minutes: 60,
                daily_time: None,
                utc_offset_minutes: None,
                enabled: true,
                created_at: now,
                last_run_at: None,
                next_run_at: None,
            })
            .unwrap();
        state
            .db
            .save_webhook(&Webhook {
                id: "hook-clear".into(),
                name: "Signed".into(),
                url: "https://example.com/hook".into(),
                secret: Some("topsecret".into()),
                format: "json".into(),
                events: vec![],
                enabled: true,
                created_at: now,
                last_status: None,
                last_triggered_at: None,
            })
            .unwrap();
        let router = build_router(state.clone());

        // Omitting target leaves it unchanged.
        let patch = axum::http::Request::builder()
            .method("PATCH")
            .uri("/api/schedules/sched-clear")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"enabled":true}"#))
            .unwrap();
        let res = router.clone().oneshot(patch).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            state.db.list_schedules().unwrap()[0].target.as_deref(),
            Some("192.168.1.0/24")
        );

        // JSON null clears the target.
        let patch = axum::http::Request::builder()
            .method("PATCH")
            .uri("/api/schedules/sched-clear")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"target":null}"#))
            .unwrap();
        let res = router.clone().oneshot(patch).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let schedules = state.db.list_schedules().unwrap();
        assert_eq!(schedules[0].target, None);

        // An empty string also clears the target.
        state
            .db
            .save_schedule(&Schedule {
                target: Some("10.0.0.0/24".into()),
                ..schedules[0].clone()
            })
            .unwrap();
        let patch = axum::http::Request::builder()
            .method("PATCH")
            .uri("/api/schedules/sched-clear")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"target":""}"#))
            .unwrap();
        let res = router.clone().oneshot(patch).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let schedules = state.db.list_schedules().unwrap();
        assert_eq!(schedules[0].target, None);

        let put = axum::http::Request::builder()
            .method("PUT")
            .uri("/api/webhooks/hook-clear")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"name":"Signed","url":"https://example.com/hook","secret":" ","format":"json","events":[],"enabled":true}"#,
            ))
            .unwrap();
        let res = router.clone().oneshot(put).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let hooks = state.db.list_webhooks().unwrap();
        assert_eq!(hooks[0].secret, None);

        // Omitting the secret keeps it unchanged.
        state
            .db
            .save_webhook(&Webhook {
                secret: Some("keepme".into()),
                ..hooks[0].clone()
            })
            .unwrap();
        let put = axum::http::Request::builder()
            .method("PUT")
            .uri("/api/webhooks/hook-clear")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"name":"Signed","url":"https://example.com/hook","format":"json","events":[],"enabled":true}"#,
            ))
            .unwrap();
        let res = router.oneshot(put).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let hooks = state.db.list_webhooks().unwrap();
        assert_eq!(hooks[0].secret.as_deref(), Some("keepme"));
    }

    #[tokio::test]
    async fn read_only_api_tokens_cannot_change_settings() {
        use axum::body::Body;
        use tower::ServiceExt;

        let state = test_state(false);
        let user =
            crate::auth::create_user(&state.db, "admin", "long-enough-secret", "admin").unwrap();
        let (read_token, _) =
            crate::auth::create_api_token(&state.db, &user.id, "dash", Some("read"), Some(30))
                .unwrap();
        let router = build_router(state.clone());
        let get = axum::http::Request::builder()
            .uri("/api/settings/general")
            .header("authorization", format!("Bearer {read_token}"))
            .body(Body::empty())
            .unwrap();
        let res = router.clone().oneshot(get).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let patch = axum::http::Request::builder()
            .method("PATCH")
            .uri("/api/settings/general")
            .header("authorization", format!("Bearer {read_token}"))
            .header("content-type", "application/json")
            .body(Body::from(r#"{"network_name":"Nope"}"#))
            .unwrap();
        let res = router.oneshot(patch).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(state.general.read().await.network_name, "My Network");
    }

    #[test]
    fn feature_flags_apply_partial_patches() {
        let mut flags = FeatureFlags::default();
        flags.apply_patch(&json!({"speedtest": false})).unwrap();
        assert!(!flags.speedtest);
        assert!(flags.stun);
        assert!(flags.apply_patch(&json!({"nope": true})).is_err());
        assert!(flags.apply_patch(&json!({"speedtest": "no"})).is_err());
    }

    #[test]
    fn schedule_name_fallbacks() {
        assert_eq!(clean_schedule_name(None, "Nightly"), "Nightly");
        assert_eq!(clean_schedule_name(Some("  "), "Nightly"), "Nightly");
        assert_eq!(
            clean_schedule_name(Some("  Morning  "), "Nightly"),
            "Morning"
        );
    }
}
