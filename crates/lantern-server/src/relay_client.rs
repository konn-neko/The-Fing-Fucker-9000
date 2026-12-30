//! Outbound tunnel client used by the agent when it is enrolled in a cloud relay.
//! It dials the relay over WebSocket, then serves relayed HTTP requests and
//! bridges WebSocket streams to the agent's own local API.

use crate::state::{AppState, RelayConfig};
use crate::tunnel::{b64_decode, b64_encode, AgentFrame, RelayFrame};
use futures::{SinkExt, StreamExt};
use lantern_core::model::{now_ms, AgentMeta, RelayStatus};
use lantern_core::net_info::{default_gateway, local_ipv4_interfaces};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tokio_util::sync::CancellationToken;

type TunnelWs = WebSocketStream<MaybeTlsStream<TcpStream>>;
type TunnelSink = futures::stream::SplitSink<TunnelWs, Message>;

pub struct RelayClient {
    inner: Mutex<RelayInner>,
}

struct RelayInner {
    status: RelayStatus,
    cancel: Option<CancellationToken>,
    generation: u64,
}

impl RelayClient {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(RelayInner {
                status: RelayStatus {
                    configured: false,
                    enabled: false,
                    connected: false,
                    relay_url: None,
                    agent_id: None,
                    agent_name: None,
                    last_error: None,
                    last_connected_at: None,
                    has_token: false,
                },
                cancel: None,
                generation: 0,
            }),
        }
    }

    pub async fn status(&self) -> RelayStatus {
        self.inner.lock().await.status.clone()
    }

    pub async fn generation(&self) -> u64 {
        self.inner.lock().await.generation
    }

    async fn update_status(&self, generation: u64, f: impl FnOnce(&mut RelayStatus)) -> bool {
        let mut inner = self.inner.lock().await;
        if inner.generation != generation {
            return false;
        }
        f(&mut inner.status);
        true
    }
}

impl Default for RelayClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Normalize a relay URL to a ws:// or wss:// base URL without a trailing slash.
/// Accepts user-friendly https:// and http:// URLs and strips a trailing
/// `/relay/v1/agent` path if the operator pasted the full endpoint.
pub fn normalize_relay_url(input: &str) -> Result<String, String> {
    let raw = input.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err("relay URL is empty".into());
    }
    let (scheme, rest) = raw.split_once("://").ok_or_else(|| {
        "relay URL must start with wss://, ws://, https:// or http://".to_string()
    })?;
    let ws_scheme = match scheme.to_ascii_lowercase().as_str() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        other => return Err(format!("unsupported relay URL scheme '{other}'")),
    };
    let parsed = reqwest::Url::parse(raw).map_err(|e| format!("invalid relay URL: {e}"))?;
    if parsed.host_str().is_none() {
        return Err("relay URL must include a host".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("relay URL must not contain credentials".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("relay URL must not contain a query string or fragment".into());
    }
    let mut rest = rest.trim_end_matches('/').to_string();
    if let Some(stripped) = rest.strip_suffix("/relay/v1/agent") {
        rest = stripped.trim_end_matches('/').to_string();
    }
    Ok(format!("{ws_scheme}://{rest}"))
}

pub fn is_plausible_relay_token(token: &str) -> bool {
    token.starts_with("lr_")
        && token.len() >= 24
        && token.len() <= 200
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn tunnel_url(base: &str) -> String {
    format!("{}/relay/v1/agent", base.trim_end_matches('/'))
}

/// Apply a relay configuration: cancel any existing tunnel and start a new one
/// when enabled and complete.
pub async fn apply_config(state: &Arc<AppState>, cfg: RelayConfig) {
    let normalized = if cfg.relay_url.trim().is_empty() {
        None
    } else {
        normalize_relay_url(&cfg.relay_url).ok()
    };
    let have_token = !cfg.token.trim().is_empty();
    let agent_name = if cfg.agent_name.trim().is_empty() {
        lantern_core::hostname_string()
    } else {
        cfg.agent_name.trim().to_string()
    };
    let mut inner = state.relay_client.inner.lock().await;
    if let Some(cancel) = inner.cancel.take() {
        cancel.cancel();
    }
    inner.generation += 1;
    let generation = inner.generation;
    inner.status = RelayStatus {
        configured: normalized.is_some() && have_token,
        enabled: cfg.enabled,
        connected: false,
        relay_url: normalized.clone(),
        agent_id: state.db.get_setting("relay_agent_id").ok().flatten(),
        agent_name: Some(agent_name.clone()),
        last_error: None,
        last_connected_at: None,
        has_token: have_token,
    };
    let Some(base) = normalized else {
        if cfg.enabled && !cfg.relay_url.trim().is_empty() {
            inner.status.last_error = Some("Invalid relay URL".into());
        }
        drop(inner);
        state.broadcast(
            "relay.updated",
            serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
        );
        return;
    };
    if !cfg.enabled {
        drop(inner);
        state.broadcast(
            "relay.updated",
            serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
        );
        return;
    }
    if !have_token {
        inner.status.last_error = Some("An enrollment token is required to connect".into());
        drop(inner);
        state.broadcast(
            "relay.updated",
            serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
        );
        return;
    }
    let cancel = CancellationToken::new();
    inner.cancel = Some(cancel.clone());
    drop(inner);

    let weak = Arc::downgrade(state);
    tokio::spawn(async move {
        relay_client_loop(weak, base, cfg.token, generation, cancel).await;
    });
    state.broadcast(
        "relay.updated",
        serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
    );
}

#[derive(Debug)]
enum TunnelExit {
    /// Configuration changed or the server is shutting down.
    Stopped,
    /// Retrying will not help without a configuration change (bad/revoked token, removed from relay).
    Fatal(String),
}

async fn relay_client_loop(
    weak: Weak<AppState>,
    base: String,
    token: String,
    generation: u64,
    cancel: CancellationToken,
) {
    let url = tunnel_url(&base);
    let mut backoff = 1u64;
    loop {
        if cancel.is_cancelled() {
            break;
        }
        let Some(state) = weak.upgrade() else { break };
        let meta = build_agent_meta(&state).await;
        let result = run_tunnel(&state, &url, &token, meta, generation, &cancel).await;
        match result {
            Ok(TunnelExit::Stopped) => {
                let _ = state
                    .relay_client
                    .update_status(generation, |s| s.connected = false)
                    .await;
                break;
            }
            Ok(TunnelExit::Fatal(reason)) => {
                let updated = state
                    .relay_client
                    .update_status(generation, |s| {
                        s.connected = false;
                        s.last_error = Some(reason.clone());
                    })
                    .await;
                if updated {
                    state.broadcast(
                        "relay.updated",
                        serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
                    );
                }
                break;
            }
            Err(err) => {
                tracing::warn!("relay tunnel disconnected: {err}");
                let updated = state
                    .relay_client
                    .update_status(generation, |s| {
                        s.connected = false;
                        s.last_error = Some(err.clone());
                    })
                    .await;
                if !updated {
                    break;
                }
                state.broadcast(
                    "relay.updated",
                    serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
                );
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                    _ = cancel.cancelled() => break,
                }
                backoff = (backoff * 2).min(30);
            }
        }
    }
}

async fn build_agent_meta(state: &AppState) -> AgentMeta {
    let cfg = state.relay_config();
    let cache = state.net_cache.lock().await;
    let ifaces = local_ipv4_interfaces();
    let local_ips: Vec<String> = ifaces
        .iter()
        .filter(|i| !i.is_loopback)
        .map(|i| i.ip.to_string())
        .collect();
    let (gateway, subnet) = match &*cache {
        Some(c) => (c.info.gateway.clone(), c.info.subnet.clone()),
        None => {
            let (gw, _) = default_gateway();
            let subnet = ifaces
                .iter()
                .find(|i| !i.is_loopback && !i.ip.is_link_local())
                .and_then(|i| i.network().map(|n| n.trunc().to_string()));
            (gw.map(|g| g.to_string()), subnet)
        }
    };
    let (public_ip, stun_mapped, nat_type) = match &*cache {
        Some(c) => (
            c.info.public_ip.clone(),
            c.stun.as_ref().and_then(|s| s.mapped_address.clone()),
            c.stun.as_ref().map(|s| s.nat_type.clone()),
        ),
        None => (None, None, None),
    };
    drop(cache);
    let device_count = state.db.list_devices().ok().map(|d| d.len());
    let relay_name = if cfg.agent_name.trim().is_empty() {
        lantern_core::hostname_string()
    } else {
        cfg.agent_name.trim().to_string()
    };
    AgentMeta {
        name: relay_name,
        version: state.version.clone(),
        os: lantern_core::os_name().to_string(),
        arch: lantern_core::arch_name().to_string(),
        hostname: lantern_core::hostname_string(),
        local_ips,
        gateway,
        subnet,
        public_ip,
        stun_mapped,
        nat_type,
        device_count,
    }
}

fn local_host_for(state: &AppState) -> String {
    match state.config.bind {
        IpAddr::V4(ip) if ip.is_unspecified() => "127.0.0.1".to_string(),
        IpAddr::V6(ip) if ip.is_unspecified() => "127.0.0.1".to_string(),
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    }
}

fn local_http_base(state: &AppState) -> String {
    format!("http://{}:{}", local_host_for(state), state.config.port)
}

fn local_ws_base(state: &AppState) -> String {
    format!("ws://{}:{}", local_host_for(state), state.config.port)
}

async fn ws_send(sink: &Arc<Mutex<TunnelSink>>, frame: &AgentFrame) -> Result<(), String> {
    let text = serde_json::to_string(frame).map_err(|e| e.to_string())?;
    sink.lock()
        .await
        .send(Message::text(text))
        .await
        .map_err(|e| format!("cannot write to relay tunnel: {e}"))
}

async fn run_tunnel(
    state: &Arc<AppState>,
    url: &str,
    token: &str,
    hello_meta: AgentMeta,
    generation: u64,
    cancel: &CancellationToken,
) -> Result<TunnelExit, String> {
    let mut request = url
        .into_client_request()
        .map_err(|e| format!("invalid relay URL: {e}"))?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|e| e.to_string())?,
    );
    request.headers_mut().insert(
        "User-Agent",
        HeaderValue::from_str(&format!("Lantern-Agent/{}", state.version))
            .map_err(|e| e.to_string())?,
    );
    let connect_fut = connect_async(request);
    let ws = tokio::select! {
        res = connect_fut => match res {
            Ok((ws, _resp)) => ws,
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                let status = resp.status().as_u16();
                if status == 401 || status == 403 {
                    return Ok(TunnelExit::Fatal(
                        "The relay rejected the enrollment token. Create a new agent token in the relay portal and enroll again.".into(),
                    ));
                }
                return Err(format!("relay refused the connection with HTTP {status}"));
            }
            Err(e) => return Err(format!("could not connect to relay: {e}")),
        },
        _ = cancel.cancelled() => return Ok(TunnelExit::Stopped),
    };

    let (sink_half, mut read_half) = ws.split();
    let sink: Arc<Mutex<TunnelSink>> = Arc::new(Mutex::new(sink_half));
    ws_send(&sink, &AgentFrame::Hello { meta: hello_meta }).await?;

    let conn_cancel = CancellationToken::new();
    let local_ws: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<LocalWsCmd>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let local_http_tasks: Arc<Mutex<HashMap<String, CancellationToken>>> =
        Arc::new(Mutex::new(HashMap::new()));

    let loop_result: Result<TunnelExit, String> = async {
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        heartbeat.tick().await; // first tick is immediate
        let mut last_ack = Instant::now();
        let mut acknowledged = false;

        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = sink.lock().await.close().await;
                    return Ok(TunnelExit::Stopped);
                }
                _ = conn_cancel.cancelled() => {
                    return Ok(TunnelExit::Stopped);
                }
                _ = heartbeat.tick() => {
                    let meta = build_agent_meta(state).await;
                    ws_send(&sink, &AgentFrame::Heartbeat { meta }).await?;
                    if acknowledged && last_ack.elapsed() > Duration::from_secs(55) {
                        return Err("relay stopped answering heartbeats".into());
                    }
                }
                incoming = read_half.next() => {
                    match incoming {
                        None => return Err("relay closed the tunnel".into()),
                        Some(Err(e)) => return Err(format!("relay tunnel error: {e}")),
                        Some(Ok(Message::Close(_))) => {
                            return Err("relay closed the tunnel".into());
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            let _ = sink.lock().await.send(Message::Pong(payload)).await;
                        }
                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Frame(_))) => {}
                        Some(Ok(Message::Binary(_))) => {}
                        Some(Ok(Message::Text(text))) => {
                            let frame: RelayFrame = match serde_json::from_str(text.as_str()) {
                                Ok(f) => f,
                                Err(e) => {
                                    tracing::warn!("ignoring malformed relay frame: {e}");
                                    continue;
                                }
                            };
                            match frame {
                                RelayFrame::HelloAck { agent_id, name, .. } => {
                                    acknowledged = true;
                                    last_ack = Instant::now();
                                    let _ = state.db.set_setting("relay_agent_id", &agent_id);
                                    let changed = state.relay_client
                                        .update_status(generation, |s| {
                                            s.connected = true;
                                            s.agent_id = Some(agent_id.clone());
                                            s.agent_name = Some(name.clone());
                                            s.last_error = None;
                                            s.last_connected_at = Some(now_ms());
                                        })
                                        .await;
                                    if changed {
                                        state.broadcast(
                                            "relay.updated",
                                            serde_json::to_value(state.relay_client.status().await).unwrap_or_default(),
                                        );
                                    }
                                }
                                RelayFrame::HeartbeatAck { .. } => {
                                    last_ack = Instant::now();
                                }
                                RelayFrame::HttpRequest { id, method, path, headers, body } => {
                                    let state = state.clone();
                                    let sink = sink.clone();
                                    let tasks = local_http_tasks.clone();
                                    let cancel = conn_cancel.child_token();
                                    local_http_tasks.lock().await.insert(id.clone(), cancel.clone());
                                    tokio::spawn(async move {
                                        serve_local_http(state, sink, id, method, path, headers, body, cancel, tasks).await;
                                    });
                                }
                                RelayFrame::HttpCancel { id } => {
                                    if let Some(token) = local_http_tasks.lock().await.remove(&id) {
                                        token.cancel();
                                    }
                                }
                                RelayFrame::WsOpen { id, path, headers } => {
                                    let (tx, rx) = mpsc::unbounded_channel();
                                    local_ws.lock().await.insert(id.clone(), tx);
                                    spawn_local_ws(
                                        state.clone(),
                                        sink.clone(),
                                        local_ws.clone(),
                                        id,
                                        path,
                                        headers,
                                        rx,
                                        conn_cancel.child_token(),
                                    );
                                }
                                RelayFrame::WsMessage { id, data, binary } => {
                                    let decoded = match b64_decode(&data) {
                                        Ok(d) => d,
                                        Err(_) => continue,
                                    };
                                    if let Some(tx) = local_ws.lock().await.get(&id) {
                                        let _ = tx.send(LocalWsCmd::Message { data: decoded, binary });
                                    }
                                }
                                RelayFrame::WsClose { id } => {
                                    if let Some(tx) = local_ws.lock().await.remove(&id) {
                                        let _ = tx.send(LocalWsCmd::Close);
                                    }
                                }
                                RelayFrame::Disconnect { reason } => {
                                    let _ = sink.lock().await.close().await;
                                    return Ok(TunnelExit::Fatal(reason));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    .await;
    conn_cancel.cancel();
    local_ws.lock().await.clear();
    loop_result
}

const FORWARD_RESPONSE_HEADERS: &[&str] = &[
    "content-type",
    "content-disposition",
    "cache-control",
    "etag",
    "last-modified",
    "x-total-count",
];

#[allow(clippy::too_many_arguments)]
async fn serve_local_http(
    state: Arc<AppState>,
    sink: Arc<Mutex<TunnelSink>>,
    id: String,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body_b64: String,
    cancel: CancellationToken,
    tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
) {
    struct TaskGuard {
        id: String,
        tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
    }
    impl Drop for TaskGuard {
        fn drop(&mut self) {
            let id = self.id.clone();
            let tasks = self.tasks.clone();
            // Drop runs inside the async task; remove synchronously via try_lock
            // when possible, otherwise leave a stale entry that is cancelled on
            // tunnel close.
            let mut guard = tasks.try_lock();
            if let Ok(map) = guard.as_mut() {
                map.remove(&id);
            }
            drop(guard);
        }
    }
    let _guard = TaskGuard {
        id: id.clone(),
        tasks,
    };
    let url = format!("{}{}", local_http_base(&state), path);
    let method = match reqwest::Method::from_bytes(method.as_bytes()) {
        Ok(m) => m,
        Err(_) => {
            let frame = error_response_frame(&id, 400, "Invalid HTTP method");
            let _ = ws_send(&sink, &frame).await;
            return;
        }
    };
    let body = match b64_decode(&body_b64) {
        Ok(b) => b,
        Err(_) => {
            let frame = error_response_frame(&id, 400, "Invalid request body encoding");
            let _ = ws_send(&sink, &frame).await;
            return;
        }
    };
    let mut builder = state.stream_http.request(method, &url);
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if lower == "host" || lower == "content-length" || lower == "x-lantern-internal" {
            continue;
        }
        builder = builder.header(name, value);
    }
    builder = builder.header("x-lantern-internal", &state.internal_secret);
    if !body.is_empty() {
        builder = builder.body(body);
    }
    let resp = match builder.send().await {
        Ok(resp) => resp,
        Err(e) => {
            let frame = error_response_frame(
                &id,
                502,
                &format!("The agent tunnel could not reach the agent API: {e}"),
            );
            let _ = ws_send(&sink, &frame).await;
            return;
        }
    };
    let status = resp.status().as_u16();
    let mut out_headers = Vec::new();
    for name in FORWARD_RESPONSE_HEADERS {
        if let Some(v) = resp.headers().get(*name).and_then(|v| v.to_str().ok()) {
            out_headers.push((name.to_string(), v.to_string()));
        }
    }
    let start = AgentFrame::HttpResponseStart {
        id: id.clone(),
        status,
        headers: out_headers,
    };
    if ws_send(&sink, &start).await.is_err() {
        return;
    }
    let mut stream = resp.bytes_stream();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            next = stream.next() => match next {
                Some(Ok(bytes)) => {
                    let frame = AgentFrame::HttpResponseChunk {
                        id: id.clone(),
                        data: b64_encode(&bytes),
                    };
                    if ws_send(&sink, &frame).await.is_err() {
                        return;
                    }
                }
                Some(Err(e)) => {
                    tracing::warn!("tunnel response stream failed: {e}");
                    break;
                }
                None => break,
            },
        }
    }
    let _ = ws_send(&sink, &AgentFrame::HttpResponseEnd { id }).await;
}

fn error_response_frame(id: &str, status: u16, message: &str) -> AgentFrame {
    let body = serde_json::json!({ "error": message }).to_string();
    AgentFrame::HttpResponse {
        id: id.to_string(),
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: b64_encode(body.as_bytes()),
    }
}

enum LocalWsCmd {
    Message { data: Vec<u8>, binary: bool },
    Close,
}

#[allow(clippy::too_many_arguments)]
fn spawn_local_ws(
    state: Arc<AppState>,
    relay_sink: Arc<Mutex<TunnelSink>>,
    local_ws: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<LocalWsCmd>>>>,
    id: String,
    path: String,
    headers: Vec<(String, String)>,
    mut rx: mpsc::UnboundedReceiver<LocalWsCmd>,
    cancel: CancellationToken,
) {
    tokio::spawn(async move {
        let url = format!("{}{}", local_ws_base(&state), path);
        let mut request = match url.as_str().into_client_request() {
            Ok(r) => r,
            Err(e) => {
                let _ = ws_send(
                    &relay_sink,
                    &AgentFrame::WsClosed {
                        id,
                        reason: Some(e.to_string()),
                    },
                )
                .await;
                return;
            }
        };
        if let Ok(v) = HeaderValue::from_str(&state.internal_secret) {
            request.headers_mut().insert("x-lantern-internal", v);
        }
        for (name, value) in &headers {
            if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("x-lantern-internal")
            {
                continue;
            }
            if let (Ok(hn), Ok(hv)) = (
                tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(value),
            ) {
                request.headers_mut().insert(hn, hv);
            }
        }
        let ws = match connect_async(request).await {
            Ok((ws, _)) => ws,
            Err(e) => {
                let _ = ws_send(
                    &relay_sink,
                    &AgentFrame::WsClosed {
                        id: id.clone(),
                        reason: Some(format!("local WebSocket failed: {e}")),
                    },
                )
                .await;
                local_ws.lock().await.remove(&id);
                return;
            }
        };
        let (mut local_tx, mut local_rx) = ws.split();
        let mut closed_sent = false;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                cmd = rx.recv() => {
                    match cmd {
                        Some(LocalWsCmd::Message { data, binary }) => {
                            let msg = if binary {
                                Message::binary(data)
                            } else {
                                Message::text(String::from_utf8_lossy(&data).to_string())
                            };
                            if local_tx.send(msg).await.is_err() {
                                break;
                            }
                        }
                        Some(LocalWsCmd::Close) | None => {
                            let _ = local_tx.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                incoming = local_rx.next() => {
                    match incoming {
                        Some(Ok(Message::Text(text))) => {
                            let frame = AgentFrame::WsMessage {
                                id: id.clone(),
                                data: b64_encode(text.as_str().as_bytes()),
                                binary: false,
                            };
                            if ws_send(&relay_sink, &frame).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Binary(data))) => {
                            let frame = AgentFrame::WsMessage {
                                id: id.clone(),
                                data: b64_encode(&data),
                                binary: true,
                            };
                            if ws_send(&relay_sink, &frame).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            let _ = ws_send(&relay_sink, &AgentFrame::WsClosed { id: id.clone(), reason: None }).await;
                            closed_sent = true;
                            break;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(_)) => break,
                    }
                }
            }
        }
        local_ws.lock().await.remove(&id);
        if !closed_sent {
            let _ = ws_send(
                &relay_sink,
                &AgentFrame::WsClosed {
                    id: id.clone(),
                    reason: None,
                },
            )
            .await;
        }
    });
}

/// Bind helper used by tests: connect to a local port and check that it accepts.
pub async fn tcp_reachable(addr: SocketAddr) -> bool {
    tokio::time::timeout(Duration::from_millis(500), TcpStream::connect(addr))
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_user_friendly_urls() {
        assert_eq!(
            normalize_relay_url("https://relay.example.com/").unwrap(),
            "wss://relay.example.com"
        );
        assert_eq!(
            normalize_relay_url("http://192.168.1.5:9000").unwrap(),
            "ws://192.168.1.5:9000"
        );
        assert_eq!(
            normalize_relay_url("wss://relay.example.com/net/relay/v1/agent").unwrap(),
            "wss://relay.example.com/net"
        );
        assert!(normalize_relay_url("ftp://x").is_err());
        assert!(normalize_relay_url("relay.example.com").is_err());
        assert!(normalize_relay_url("https://user:pass@relay.example.com").is_err());
    }

    #[test]
    fn validates_relay_tokens() {
        assert!(is_plausible_relay_token(&format!("lr_{}", "a".repeat(64))));
        assert!(!is_plausible_relay_token("short"));
        assert!(!is_plausible_relay_token("lt_aaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    }
}
