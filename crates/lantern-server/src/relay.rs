//! Cloud relay: enrolled agents hold outbound WebSocket tunnels to this server.
//! The relay portal proxies HTTP requests and WebSocket streams through them.

use crate::auth::{bearer_token, sha256_hex};
use crate::error::ApiError;
use crate::relay_client::normalize_relay_url;
use crate::state::AppState;
use crate::tunnel::{b64_decode, b64_encode, AgentFrame, RelayFrame};
use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::{SinkExt, StreamExt};
use lantern_core::model::{new_id, now_ms, AgentMeta, RelayAgent, RelayEnrollResponse};
use rand::RngCore;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::{mpsc, RwLock};
use tokio::time::timeout;

/// Streamed HTTP response events sent from the tunnel reader to one proxy call.
#[derive(Debug)]
pub enum HttpStreamEvent {
    Head {
        status: u16,
        headers: Vec<(String, String)>,
    },
    Chunk(Vec<u8>),
    End,
    Error(String),
}

/// Maximum streamed HTTP events buffered per proxied request. When a client
/// reads slowly, the tunnel reader waits for space instead of buffering the
/// whole response in memory.
const HTTP_STREAM_BUFFER: usize = 32;

type PendingHttp = mpsc::Sender<HttpStreamEvent>;

/// Removes a pending tunnel request when the response stream ends or the caller
/// disconnects, and asks the agent to stop streaming in that case.
struct StreamGuard {
    pending: Arc<StdMutex<HashMap<String, PendingHttp>>>,
    tx: mpsc::UnboundedSender<RelayFrame>,
    id: String,
    cancel: bool,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        if self.cancel {
            let _ = self.tx.send(RelayFrame::HttpCancel {
                id: self.id.clone(),
            });
        }
    }
}

#[derive(Clone)]
pub struct AgentConn {
    pub conn_id: String,
    pub tx: mpsc::UnboundedSender<RelayFrame>,
    pub pending: Arc<StdMutex<HashMap<String, PendingHttp>>>,
    pub ws: Arc<StdMutex<HashMap<String, mpsc::UnboundedSender<WsBridgeEvent>>>>,
    pub connected_at: i64,
    pub meta: Arc<RwLock<AgentMeta>>,
}

#[derive(Debug)]
pub enum WsBridgeEvent {
    Message { data: Vec<u8>, binary: bool },
}

impl AgentConn {
    /// Wake every waiting HTTP caller and close every bridged browser socket.
    pub fn shutdown(&self, reason: &str) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.ws.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = self.tx.send(RelayFrame::Disconnect {
            reason: reason.to_string(),
        });
    }
}

pub struct RelayHub {
    pub agents: RwLock<HashMap<String, AgentConn>>,
}

impl RelayHub {
    pub fn new() -> Self {
        Self {
            agents: RwLock::new(HashMap::new()),
        }
    }

    pub async fn get(&self, agent_id: &str) -> Option<AgentConn> {
        self.agents.read().await.get(agent_id).cloned()
    }
}

impl Default for RelayHub {
    fn default() -> Self {
        Self::new()
    }
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

// ---------------------------------------------------------------------------
// Relay DB helpers
// ---------------------------------------------------------------------------

fn db_rows_to_agents(rows: Vec<(String, String, i64, Option<i64>, String)>) -> Vec<RelayAgent> {
    rows.into_iter()
        .map(|(id, name, created_at, last_seen_at, meta)| {
            let mut meta: AgentMeta = serde_json::from_str(&meta).unwrap_or_default();
            if meta.name.trim().is_empty() {
                meta.name = name.clone();
            }
            RelayAgent {
                id,
                name,
                online: false,
                created_at,
                last_seen_at,
                connected_at: None,
                meta,
            }
        })
        .collect()
}

fn db_agent_by_id(state: &AppState, id: &str) -> Result<Option<RelayAgent>, String> {
    let conn = state.db.lock();
    let row = conn
        .query_row(
            "SELECT id, name, created_at, last_seen_at, meta FROM relay_agents WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(row.map(|r| db_rows_to_agents(vec![r]).remove(0)))
}

fn db_list_agents(state: &AppState) -> Result<Vec<RelayAgent>, String> {
    let conn = state.db.lock();
    let mut stmt = conn
        .prepare("SELECT id, name, created_at, last_seen_at, meta FROM relay_agents ORDER BY created_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    Ok(db_rows_to_agents(rows))
}

fn validate_agent_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("agent name must not be empty".into());
    }
    if name.chars().count() > 64 {
        return Err("agent name must be at most 64 characters".into());
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("agent name contains control characters".into());
    }
    Ok(name.to_string())
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn public_ws_base(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(url) = &state.config.public_url {
        if let Ok(normalized) = normalize_relay_url(url) {
            return normalized;
        }
    }
    let forwarded_proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().to_ascii_lowercase());
    let secure = state.config.trust_proxy && forwarded_proto.as_deref() == Some("https");
    let forwarded_host = headers
        .get("x-forwarded-host")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().to_string());
    let host_header = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string());
    let host = if state.config.trust_proxy {
        forwarded_host.or(host_header)
    } else {
        host_header
    }
    .filter(|h| !h.is_empty())
    .unwrap_or_else(|| format!("localhost:{}", state.config.port));
    format!("{}://{}", if secure { "wss" } else { "ws" }, host)
}

// ---------------------------------------------------------------------------
// Agent-facing WebSocket tunnel endpoint
// ---------------------------------------------------------------------------

pub async fn agent_tunnel_ws(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(hub) = state.relay_hub.clone() else {
        return json_error(
            StatusCode::NOT_FOUND,
            "This server is not running in relay mode",
        );
    };
    let Some(token) = bearer_token(&headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "Missing enrollment token");
    };
    let token_hash = sha256_hex(&token);
    let row = {
        let conn = state.db.lock();
        conn.query_row(
            "SELECT id, name FROM relay_agents WHERE token_hash = ?1",
            params![token_hash],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
    };
    let (agent_id, name) = match row {
        Ok(Some(v)) => v,
        Ok(None) => {
            return json_error(
                StatusCode::UNAUTHORIZED,
                "Invalid or revoked enrollment token",
            )
        }
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    ws.max_message_size(24 * 1024 * 1024)
        .max_frame_size(24 * 1024 * 1024)
        .on_upgrade(move |socket| agent_tunnel_loop(state, hub, socket, agent_id, name))
}

async fn agent_tunnel_loop(
    state: Arc<AppState>,
    hub: Arc<RelayHub>,
    socket: WebSocket,
    agent_id: String,
    db_name: String,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    // The first frame must be a Hello with agent metadata.
    let first = timeout(Duration::from_secs(12), ws_rx.next()).await;
    let mut meta = match first {
        Ok(Some(Ok(Message::Text(text)))) => {
            match serde_json::from_str::<AgentFrame>(text.as_str()) {
                Ok(AgentFrame::Hello { meta }) => meta,
                _ => {
                    let _ = ws_tx.send(Message::Close(None)).await;
                    return;
                }
            }
        }
        _ => {
            let _ = ws_tx.send(Message::Close(None)).await;
            return;
        }
    };
    meta.name = db_name.clone();
    let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".into());
    {
        let conn = state.db.lock();
        let _ = conn.execute(
            "UPDATE relay_agents SET meta = ?1, last_seen_at = ?2 WHERE id = ?3",
            params![meta_json, now_ms(), agent_id],
        );
    }

    let (conn_tx, mut conn_rx) = mpsc::unbounded_channel::<RelayFrame>();
    let conn_id = new_id();
    let conn = AgentConn {
        conn_id: conn_id.clone(),
        tx: conn_tx,
        pending: Arc::new(StdMutex::new(HashMap::new())),
        ws: Arc::new(StdMutex::new(HashMap::new())),
        connected_at: now_ms(),
        meta: Arc::new(RwLock::new(meta)),
    };
    {
        let mut agents = hub.agents.write().await;
        if let Some(old) = agents.insert(agent_id.clone(), conn.clone()) {
            old.shutdown(
                "This agent connected again from another tunnel; the older tunnel was closed.",
            );
        }
    }
    let ack = RelayFrame::HelloAck {
        agent_id: agent_id.clone(),
        name: db_name.clone(),
        relay_time: now_ms(),
    };
    if let Ok(text) = serde_json::to_string(&ack) {
        if ws_tx.send(Message::text(text)).await.is_err() {
            cleanup_agent(&state, &hub, &agent_id, &conn).await;
            return;
        }
    }

    let mut last_db_update = std::time::Instant::now();
    let mut close_reason: Option<String> = None;
    loop {
        tokio::select! {
            outgoing = conn_rx.recv() => {
                match outgoing {
                    Some(frame) => {
                        let Ok(text) = serde_json::to_string(&frame) else { continue };
                        if ws_tx.send(Message::text(text)).await.is_err() {
                            break;
                        }
                        if matches!(frame, RelayFrame::Disconnect { .. }) {
                            close_reason = Some("removed".into());
                            break;
                        }
                    }
                    None => break,
                }
            }
            incoming = ws_rx.next() => {
                match incoming {
                    None => break,
                    Some(Err(_)) => break,
                    Some(Ok(Message::Close(_))) => break,
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = ws_tx.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {}
                    Some(Ok(Message::Text(text))) => {
                        let frame: AgentFrame = match serde_json::from_str(text.as_str()) {
                            Ok(f) => f,
                            Err(_) => continue,
                        };
                        match frame {
                            AgentFrame::Hello { .. } => {}
                            AgentFrame::Heartbeat { mut meta } => {
                                meta.name = db_name.clone();
                                *conn.meta.write().await = meta.clone();
                                if last_db_update.elapsed() >= Duration::from_secs(10) {
                                    last_db_update = std::time::Instant::now();
                                    let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".into());
                                    let conn_db = state.db.lock();
                                    let _ = conn_db.execute(
                                        "UPDATE relay_agents SET meta = ?1, last_seen_at = ?2 WHERE id = ?3",
                                        params![meta_json, now_ms(), agent_id],
                                    );
                                }
                                let ack = RelayFrame::HeartbeatAck { relay_time: now_ms() };
                                if let Ok(text) = serde_json::to_string(&ack) {
                                    if ws_tx.send(Message::text(text)).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            AgentFrame::HttpResponse { id, status, headers, body } => {
                                let body = b64_decode(&body).unwrap_or_default();
                                let waiter = conn.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                                if let Some(tx) = waiter {
                                    let _ = tx.send(HttpStreamEvent::Head { status, headers }).await;
                                    let _ = tx.send(HttpStreamEvent::Chunk(body)).await;
                                    let _ = tx.send(HttpStreamEvent::End).await;
                                }
                            }
                            AgentFrame::HttpResponseStart { id, status, headers } => {
                                let sender = conn
                                    .pending
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .get(&id)
                                    .cloned();
                                if let Some(tx) = sender {
                                    let _ = tx.send(HttpStreamEvent::Head { status, headers }).await;
                                }
                            }
                            AgentFrame::HttpResponseChunk { id, data } => {
                                if let Ok(data) = b64_decode(&data) {
                                    let sender = conn
                                        .pending
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .get(&id)
                                        .cloned();
                                    if let Some(tx) = sender {
                                        let _ = tx.send(HttpStreamEvent::Chunk(data)).await;
                                    }
                                }
                            }
                            AgentFrame::HttpResponseEnd { id } => {
                                let sender = conn.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                                if let Some(tx) = sender {
                                    let _ = tx.send(HttpStreamEvent::End).await;
                                }
                            }
                            AgentFrame::WsMessage { id, data, binary } => {
                                if let Ok(data) = b64_decode(&data) {
                                    let sender = conn.ws.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned();
                                    if let Some(tx) = sender {
                                        let _ = tx.send(WsBridgeEvent::Message { data, binary });
                                    }
                                }
                            }
                            AgentFrame::WsClosed { id, .. } => {
                                conn.ws.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                            }
                        }
                    }
                }
            }
        }
    }
    if close_reason.is_none() {
        // Make sure the tunnel is actually gone before cleaning up.
        let _ = ws_tx.send(Message::Close(None)).await;
    }
    cleanup_agent(&state, &hub, &agent_id, &conn).await;
}

async fn cleanup_agent(state: &AppState, hub: &RelayHub, agent_id: &str, conn: &AgentConn) {
    {
        let mut agents = hub.agents.write().await;
        if agents
            .get(agent_id)
            .map(|c| c.conn_id == conn.conn_id)
            .unwrap_or(false)
        {
            if let Some(removed) = agents.remove(agent_id) {
                let pending = removed
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .drain()
                    .map(|(_, tx)| tx)
                    .collect::<Vec<_>>();
                for tx in pending {
                    // The channel can be full when the client is slow. Dropping
                    // the sender ends the body stream with an error then.
                    let _ = tx.try_send(HttpStreamEvent::Error(
                        "The agent tunnel closed before it answered".into(),
                    ));
                }
                removed.ws.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
        }
    }
    let conn_db = state.db.lock();
    let _ = conn_db.execute(
        "UPDATE relay_agents SET last_seen_at = ?1 WHERE id = ?2",
        params![now_ms(), agent_id],
    );
}

// ---------------------------------------------------------------------------
// Relay portal management API
// ---------------------------------------------------------------------------

pub async fn list_relay_agents(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<RelayAgent>>, ApiError> {
    let mut agents = db_list_agents(&state).map_err(ApiError::internal)?;
    if let Some(hub) = &state.relay_hub {
        for agent in &mut agents {
            if let Some(conn) = hub.get(&agent.id).await {
                agent.online = true;
                agent.connected_at = Some(conn.connected_at);
                let mut meta = conn.meta.read().await.clone();
                meta.name = agent.name.clone();
                agent.meta = meta;
                if agent.last_seen_at.is_none() || agent.last_seen_at < Some(conn.connected_at) {
                    agent.last_seen_at = Some(conn.connected_at);
                }
            }
        }
    }
    Ok(Json(agents))
}

#[derive(Deserialize, Default)]
pub struct CreateAgentRequest {
    #[serde(default)]
    pub name: String,
}

pub async fn create_relay_agent(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateAgentRequest>,
) -> Result<Json<RelayEnrollResponse>, ApiError> {
    let raw_name = if req.name.trim().is_empty() {
        "New agent".to_string()
    } else {
        req.name.clone()
    };
    let name = validate_agent_name(&raw_name).map_err(ApiError::bad_request)?;
    let id = new_id();
    let mut token_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut token_bytes);
    let token = format!("lr_{}", hex::encode(token_bytes));
    let token_hash = sha256_hex(&token);
    let created_at = now_ms();
    {
        let conn = state.db.lock();
        conn.execute(
            "INSERT INTO relay_agents (id, name, token_hash, created_at, meta) VALUES (?1, ?2, ?3, ?4, '{}')",
            params![id, name, token_hash, created_at],
        )
        .map_err(|e| ApiError::internal(e.to_string()))?;
    }
    let base = public_ws_base(&state, &headers);
    let enroll_command = format!(
        "lantern enroll --relay {} --token {} --name {}",
        shell_quote(&base),
        token,
        shell_quote(&name)
    );
    let agent = db_agent_by_id(&state, &id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::internal("agent was not saved"))?;
    Ok(Json(RelayEnrollResponse {
        agent,
        token,
        enroll_command,
    }))
}

#[derive(Deserialize)]
pub struct RenameAgentRequest {
    pub name: String,
}

pub async fn rename_relay_agent(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<RenameAgentRequest>,
) -> Result<Json<RelayAgent>, ApiError> {
    let name = validate_agent_name(&req.name).map_err(ApiError::bad_request)?;
    {
        let conn = state.db.lock();
        let n = conn
            .execute(
                "UPDATE relay_agents SET name = ?1 WHERE id = ?2",
                params![name, id],
            )
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if n == 0 {
            return Err(ApiError::not_found("Agent not found"));
        }
    }
    let mut agent = db_agent_by_id(&state, &id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("Agent not found"))?;
    if let Some(hub) = &state.relay_hub {
        if let Some(conn) = hub.get(&id).await {
            agent.online = true;
            agent.connected_at = Some(conn.connected_at);
            conn.meta.write().await.name = name;
            agent.meta = conn.meta.read().await.clone();
        }
    }
    Ok(Json(agent))
}

pub async fn delete_relay_agent(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let deleted = {
        let conn = state.db.lock();
        conn.execute("DELETE FROM relay_agents WHERE id = ?1", params![id])
            .map_err(|e| ApiError::internal(e.to_string()))?
    };
    if deleted == 0 {
        return Err(ApiError::not_found("Agent not found"));
    }
    if let Some(hub) = &state.relay_hub {
        if let Some(conn) = hub.agents.write().await.remove(&id) {
            conn.shutdown("This agent was removed from the relay portal.");
        }
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// HTTP proxy and WebSocket bridge through the tunnel
// ---------------------------------------------------------------------------

const HOP_HEADERS: &[&str] = &[
    "host",
    "authorization",
    "cookie",
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "content-length",
    "accept-encoding",
    "origin",
    "referer",
    "x-lantern-internal",
];

pub async fn relay_proxy(
    State(state): State<Arc<AppState>>,
    Path((agent_id, _rest)): Path<(String, String)>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(hub) = state.relay_hub.clone() else {
        return json_error(StatusCode::NOT_FOUND, "Relay mode is not enabled");
    };
    let Some(conn) = hub.get(&agent_id).await else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "This agent is offline. Start the agent or check its relay connection.",
        );
    };
    let prefix = format!("/api/relay/agents/{agent_id}/proxy");
    let suffix = uri.path().strip_prefix(&prefix).unwrap_or("/");
    let suffix = if suffix.is_empty() { "/" } else { suffix };
    let path = match uri.query() {
        Some(q) => format!("/api{suffix}?{q}"),
        None => format!("/api{suffix}"),
    };
    let mut out_headers: Vec<(String, String)> = Vec::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if HOP_HEADERS.contains(&lower.as_str())
            || lower.starts_with("sec-websocket")
            || lower.starts_with("sec-fetch")
        {
            continue;
        }
        if let Ok(v) = value.to_str() {
            out_headers.push((lower, v.to_string()));
        }
    }
    let id = new_id();
    let (tx, mut rx) = mpsc::channel::<HttpStreamEvent>(HTTP_STREAM_BUFFER);
    conn.pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id.clone(), tx);
    // One guard owns the pending entry from this point on: if the client goes
    // away during the wait for the response head, the drop cancels the agent
    // request and removes the pending sender. Normal completion disarms it.
    let mut guard = StreamGuard {
        pending: conn.pending.clone(),
        tx: conn.tx.clone(),
        id: id.clone(),
        cancel: true,
    };
    let frame = RelayFrame::HttpRequest {
        id: id.clone(),
        method: method.as_str().to_string(),
        path,
        headers: out_headers,
        body: b64_encode(&body),
    };
    if conn.tx.send(frame).is_err() {
        guard.cancel = false;
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "The agent tunnel closed before the request could be sent",
        );
    }
    // Wait for the response head. Long tool calls can take a while, so this is
    // generous; the body itself streams afterwards without a total timeout.
    let first = match timeout(Duration::from_secs(300), rx.recv()).await {
        Ok(Some(ev)) => ev,
        Ok(None) => {
            guard.cancel = false;
            return json_error(
                StatusCode::BAD_GATEWAY,
                "The agent tunnel closed before it answered",
            );
        }
        Err(_) => {
            return json_error(
                StatusCode::GATEWAY_TIMEOUT,
                "The agent did not answer within 5 minutes",
            );
        }
    };
    let (status, headers) = match first {
        HttpStreamEvent::Head { status, headers } => (status, headers),
        HttpStreamEvent::Error(message) => {
            guard.cancel = false;
            return json_error(StatusCode::BAD_GATEWAY, &message);
        }
        _ => {
            guard.cancel = false;
            return json_error(StatusCode::BAD_GATEWAY, "Invalid response from agent");
        }
    };
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut resp = Response::builder().status(status);
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if lower == "set-cookie"
            || lower == "content-length"
            || lower == "content-encoding"
            || HOP_HEADERS.contains(&lower.as_str())
        {
            continue;
        }
        if let (Ok(hn), Ok(hv)) = (
            header::HeaderName::from_bytes(name.as_bytes()),
            header::HeaderValue::from_str(&value),
        ) {
            resp = resp.header(hn, hv);
        }
    }
    let stream = futures::stream::unfold((rx, Some(guard)), |(mut rx, mut guard)| async move {
        match rx.recv().await {
            Some(HttpStreamEvent::Chunk(bytes)) => {
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(bytes)), (rx, guard)))
            }
            Some(HttpStreamEvent::Head { .. }) => Some((Ok(Bytes::new()), (rx, guard))),
            Some(HttpStreamEvent::Error(message)) => {
                let err = std::io::Error::other(message);
                if let Some(g) = guard.as_mut() {
                    g.cancel = false;
                }
                Some((Err(err), (rx, None)))
            }
            Some(HttpStreamEvent::End) => {
                if let Some(g) = guard.as_mut() {
                    g.cancel = false;
                }
                None
            }
            None => {
                // The sender was dropped without End: the tunnel closed or the
                // stream was cancelled. Do not report a clean end.
                if let Some(mut g) = guard.take() {
                    if g.cancel {
                        g.cancel = false;
                        drop(g);
                        let err = std::io::Error::other(
                            "The agent tunnel closed before it finished the response",
                        );
                        return Some((Err(err), (rx, None)));
                    }
                }
                None
            }
        }
    });
    resp.body(Body::from_stream(stream))
        .unwrap_or_else(|_| json_error(StatusCode::BAD_GATEWAY, "Invalid response from agent"))
}

pub async fn relay_ws_bridge(
    State(state): State<Arc<AppState>>,
    Path(agent_id): Path<String>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(hub) = state.relay_hub.clone() else {
        return json_error(StatusCode::NOT_FOUND, "Relay mode is not enabled");
    };
    let Some(conn) = hub.get(&agent_id).await else {
        return json_error(StatusCode::SERVICE_UNAVAILABLE, "This agent is offline");
    };
    let path = match uri.query() {
        Some(q) => format!("/api/ws?{q}"),
        None => "/api/ws".to_string(),
    };
    ws.max_message_size(16 * 1024 * 1024)
        .max_frame_size(16 * 1024 * 1024)
        .on_upgrade(move |socket| relay_ws_loop(socket, conn, path))
}

async fn relay_ws_loop(mut socket: WebSocket, conn: AgentConn, path: String) {
    let id = new_id();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<WsBridgeEvent>();
    conn.ws
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id.clone(), ev_tx);
    if conn
        .tx
        .send(RelayFrame::WsOpen {
            id: id.clone(),
            path,
            headers: Vec::new(),
        })
        .is_err()
    {
        conn.ws
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        let _ = socket.close().await;
        return;
    }
    let (mut ws_tx, mut ws_rx) = socket.split();
    loop {
        tokio::select! {
            incoming = ws_rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let frame = RelayFrame::WsMessage {
                            id: id.clone(),
                            data: b64_encode(text.as_str().as_bytes()),
                            binary: false,
                        };
                        if conn.tx.send(frame).is_err() { break; }
                    }
                    Some(Ok(Message::Binary(data))) => {
                        let frame = RelayFrame::WsMessage {
                            id: id.clone(),
                            data: b64_encode(&data),
                            binary: true,
                        };
                        if conn.tx.send(frame).is_err() { break; }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        let _ = conn.tx.send(RelayFrame::WsClose { id: id.clone() });
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => {
                        let _ = conn.tx.send(RelayFrame::WsClose { id: id.clone() });
                        break;
                    }
                }
            }
            event = ev_rx.recv() => {
                match event {
                    Some(WsBridgeEvent::Message { data, binary }) => {
                        let msg = if binary {
                            Message::Binary(data.into())
                        } else {
                            match String::from_utf8(data) {
                                Ok(text) => Message::text(text),
                                Err(e) => Message::Binary(e.into_bytes().into()),
                            }
                        };
                        if ws_tx.send(msg).await.is_err() {
                            let _ = conn.tx.send(RelayFrame::WsClose { id: id.clone() });
                            break;
                        }
                    }
                    None => {
                        let _ = ws_tx.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
        }
    }
    conn.ws
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ServerConfig, ServerMode};
    use crate::tunnel::b64_encode;
    use lantern_core::model::RelayEnrollResponse;
    use lantern_core::Db;
    use std::path::PathBuf;
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    use tokio_tungstenite::tungstenite::Message as WsMessage;
    use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

    type TestTunnel = WebSocketStream<MaybeTlsStream<TcpStream>>;

    async fn send_agent(
        tx: &mut futures::stream::SplitSink<TestTunnel, WsMessage>,
        frame: &AgentFrame,
    ) {
        let text = serde_json::to_string(frame).unwrap();
        tx.send(WsMessage::text(text)).await.unwrap();
    }

    async fn next_relay_frame(
        rx: &mut futures::stream::SplitStream<TestTunnel>,
        wait: Duration,
    ) -> RelayFrame {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for a relay frame");
            let msg = timeout(remaining, rx.next())
                .await
                .expect("timed out waiting for a relay frame")
                .expect("agent tunnel closed")
                .expect("agent tunnel read failed");
            match msg {
                WsMessage::Text(text) => {
                    let frame: RelayFrame = serde_json::from_str(text.as_str()).unwrap();
                    if matches!(frame, RelayFrame::HeartbeatAck { .. }) {
                        continue;
                    }
                    return frame;
                }
                WsMessage::Ping(_) | WsMessage::Pong(_) | WsMessage::Frame(_) => continue,
                other => panic!("unexpected tunnel message: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn relay_proxy_streams_and_cancels_end_to_end() {
        let mut config = ServerConfig::new(
            ServerMode::Relay,
            "127.0.0.1".parse().unwrap(),
            0,
            PathBuf::from("/tmp/lantern-unused"),
        );
        config.disable_auth = true;
        let state = AppState::new(config, Db::open_in_memory().unwrap());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = crate::serve_listener(state, listener).await;
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .no_gzip()
            .build()
            .unwrap();
        let created = client
            .post(format!("http://{addr}/api/relay/agents"))
            .json(&serde_json::json!({ "name": "stream-test" }))
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::OK);
        let enroll: RelayEnrollResponse = created.json().await.unwrap();
        let agent_id = enroll.agent.id.clone();

        let mut request = format!("ws://{addr}/relay/v1/agent")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {}", enroll.token)).unwrap(),
        );
        let (ws, _) = connect_async(request).await.unwrap();
        let (mut ws_tx, mut ws_rx) = ws.split();
        send_agent(
            &mut ws_tx,
            &AgentFrame::Hello {
                meta: AgentMeta::default(),
            },
        )
        .await;
        match next_relay_frame(&mut ws_rx, Duration::from_secs(10)).await {
            RelayFrame::HelloAck { agent_id: id, .. } => assert_eq!(id, agent_id),
            other => panic!("expected HelloAck, got {other:?}"),
        }

        // Phase 1: the proxy forwards chunks before the agent ends the stream.
        let proxy_url = format!("http://{addr}/api/relay/agents/{agent_id}/proxy/stream");
        let (first_seen_tx, first_seen_rx) = oneshot::channel::<Vec<u8>>();
        let stream_task = tokio::spawn({
            let client = client.clone();
            let url = proxy_url.clone();
            async move {
                let resp = client.get(&url).send().await.expect("request failed");
                let status = resp.status();
                let content_type = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let mut stream = resp.bytes_stream();
                let mut body = Vec::new();
                let mut first_seen_tx = Some(first_seen_tx);
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.expect("body chunk failed");
                    body.extend_from_slice(&chunk);
                    if let Some(tx) = first_seen_tx.take() {
                        if !chunk.is_empty() {
                            let _ = tx.send(chunk.to_vec());
                        } else {
                            first_seen_tx = Some(tx);
                        }
                    }
                }
                (status, content_type, body)
            }
        });

        let request_id = match next_relay_frame(&mut ws_rx, Duration::from_secs(10)).await {
            RelayFrame::HttpRequest { id, path, .. } => {
                assert_eq!(path, "/api/stream");
                id
            }
            other => panic!("expected HttpRequest, got {other:?}"),
        };
        send_agent(
            &mut ws_tx,
            &AgentFrame::HttpResponseStart {
                id: request_id.clone(),
                status: 200,
                headers: vec![("content-type".into(), "text/plain".into())],
            },
        )
        .await;
        send_agent(
            &mut ws_tx,
            &AgentFrame::HttpResponseChunk {
                id: request_id.clone(),
                data: b64_encode(b"part-1"),
            },
        )
        .await;
        let first = timeout(Duration::from_secs(10), first_seen_rx)
            .await
            .expect("client did not receive the first chunk while the stream was open")
            .unwrap();
        assert_eq!(first, b"part-1".to_vec());
        send_agent(
            &mut ws_tx,
            &AgentFrame::HttpResponseChunk {
                id: request_id.clone(),
                data: b64_encode(b"part-2"),
            },
        )
        .await;
        send_agent(&mut ws_tx, &AgentFrame::HttpResponseEnd { id: request_id }).await;
        let (status, content_type, body) = timeout(Duration::from_secs(10), stream_task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("text/plain"));
        assert_eq!(body, b"part-1part-2");

        // Phase 2: dropping the client stream makes the relay cancel the agent request.
        let (dropped_tx, dropped_rx) = oneshot::channel::<()>();
        let cancel_task = tokio::spawn({
            let client = client.clone();
            let url = proxy_url.clone();
            async move {
                let resp = client.get(&url).send().await.expect("request failed");
                assert_eq!(resp.status(), StatusCode::OK);
                let mut stream = resp.bytes_stream();
                let chunk = stream
                    .next()
                    .await
                    .expect("missing first chunk")
                    .expect("first chunk failed");
                assert_eq!(&chunk[..], b"first");
                // Drop the response stream before the agent sends End.
                drop(stream);
                let _ = dropped_tx.send(());
            }
        });
        let cancel_id = match next_relay_frame(&mut ws_rx, Duration::from_secs(10)).await {
            RelayFrame::HttpRequest { id, .. } => id,
            other => panic!("expected HttpRequest, got {other:?}"),
        };
        send_agent(
            &mut ws_tx,
            &AgentFrame::HttpResponseStart {
                id: cancel_id.clone(),
                status: 200,
                headers: vec![("content-type".into(), "text/plain".into())],
            },
        )
        .await;
        send_agent(
            &mut ws_tx,
            &AgentFrame::HttpResponseChunk {
                id: cancel_id.clone(),
                data: b64_encode(b"first"),
            },
        )
        .await;
        timeout(Duration::from_secs(10), dropped_rx)
            .await
            .expect("client did not drop the stream")
            .unwrap();
        match next_relay_frame(&mut ws_rx, Duration::from_secs(10)).await {
            RelayFrame::HttpCancel { id } => assert_eq!(id, cancel_id),
            other => panic!("expected HttpCancel, got {other:?}"),
        }
        timeout(Duration::from_secs(10), cancel_task)
            .await
            .unwrap()
            .unwrap();

        let _ = ws_tx.close().await;
        server.abort();
    }
}
