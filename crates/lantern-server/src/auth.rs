//! Authentication: Argon2 passwords, HttpOnly session cookies, API bearer
//! tokens, first-run setup and the auth middleware.

use crate::error::ApiError;
use crate::state::AppState;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use lantern_core::model::{new_id, now_ms, ApiSessionInfo, ApiTokenInfo, BootstrapInfo, UserInfo};
use rand::RngCore;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

pub const SESSION_COOKIE: &str = "lantern_session";
const SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Sign-in throttling: at most this many failures per username in the window,
/// and a higher cap per client address so one address cannot try many names.
const LOGIN_FAILURE_WINDOW_MS: i64 = 5 * 60 * 1000;
const LOGIN_MAX_FAILURES: usize = 10;
const LOGIN_IP_MAX_FAILURES: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthVia {
    Session(Option<String>), // raw cookie value (for keeping the current session)
    ApiToken,
    Open,
    Internal,
}

#[derive(Clone, Debug)]
pub struct AuthContext {
    pub user_id: String,
    pub username: String,
    pub role: String,
    pub via: AuthVia,
    /// API token scope ("full" or "read") when `via` is an API token.
    pub token_scope: Option<String>,
}

impl AuthContext {
    pub fn user(&self) -> UserInfo {
        UserInfo {
            id: self.user_id.clone(),
            username: self.username.clone(),
            role: self.role.clone(),
        }
    }
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt_bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt_bytes);
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|e| e.to_string())?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn validate_username(username: &str) -> Result<String, String> {
    let u = username.trim();
    if u.len() < 2 || u.len() > 32 {
        return Err("username must be 2 to 32 characters".into());
    }
    if !u
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Err(
            "username can only contain letters, numbers, dots, dashes and underscores".into(),
        );
    }
    Ok(u.to_string())
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.len() < 8 {
        return Err("password must be at least 8 characters long".into());
    }
    if password.len() > 256 {
        return Err("password must be at most 256 characters long".into());
    }
    let weak = [
        "password",
        "12345678",
        "qwerty123",
        "letmein",
        "admin123",
        "lantern",
    ];
    let lower = password.to_ascii_lowercase();
    if weak.iter().any(|w| lower == *w) {
        return Err("this password is too common; choose a stronger one".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Users & sessions (SQLite)
// ---------------------------------------------------------------------------

pub fn user_count(db: &lantern_core::Db) -> Result<usize, String> {
    let conn = db.lock();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(n as usize)
}

pub fn create_user(
    db: &lantern_core::Db,
    username: &str,
    password: &str,
    role: &str,
) -> Result<UserInfo, String> {
    let username = validate_username(username)?;
    validate_password(password)?;
    let hash = hash_password(password)?;
    let id = new_id();
    let conn = db.lock();
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE lower(username) = lower(?1)",
            params![username],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists > 0 {
        return Err("a user with that name already exists".into());
    }
    conn.execute(
        "INSERT INTO users (id, username, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, username, hash, role, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(UserInfo {
        id,
        username,
        role: role.to_string(),
    })
}

pub fn find_user_with_hash(
    db: &lantern_core::Db,
    username: &str,
) -> Result<Option<(UserInfo, String)>, String> {
    let conn = db.lock();
    conn.query_row(
        "SELECT id, username, role, password_hash FROM users WHERE lower(username) = lower(?1)",
        params![username.trim()],
        |r| {
            Ok((
                UserInfo {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    role: r.get(2)?,
                },
                r.get::<_, String>(3)?,
            ))
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn get_user(db: &lantern_core::Db, id: &str) -> Result<Option<UserInfo>, String> {
    let conn = db.lock();
    conn.query_row(
        "SELECT id, username, role FROM users WHERE id = ?1",
        params![id],
        |r| {
            Ok(UserInfo {
                id: r.get(0)?,
                username: r.get(1)?,
                role: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn update_password(
    db: &lantern_core::Db,
    user_id: &str,
    new_password: &str,
) -> Result<(), String> {
    validate_password(new_password)?;
    let hash = hash_password(new_password)?;
    let conn = db.lock();
    let n = conn
        .execute(
            "UPDATE users SET password_hash = ?1 WHERE id = ?2",
            params![hash, user_id],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("user not found".into());
    }
    Ok(())
}

pub fn create_session(db: &lantern_core::Db, user_id: &str) -> Result<String, String> {
    let raw = format!("ls_{}", random_hex(32));
    let hash = sha256_hex(&raw);
    let now = now_ms();
    let conn = db.lock();
    let _ = conn.execute("DELETE FROM sessions WHERE expires_at <= ?1", params![now]);
    conn.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![hash, user_id, now, now + SESSION_TTL_MS],
    )
    .map_err(|e| e.to_string())?;
    Ok(raw)
}

pub fn user_from_session(
    db: &lantern_core::Db,
    raw_token: &str,
) -> Result<Option<AuthContext>, String> {
    let hash = sha256_hex(raw_token);
    let conn = db.lock();
    let row: Option<(String, String, String, i64)> = conn
        .query_row(
            "SELECT u.id, u.username, u.role, s.expires_at FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?1",
            params![hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(row.and_then(|(id, username, role, expires)| {
        if expires > now_ms() {
            Some(AuthContext {
                user_id: id,
                username,
                role,
                via: AuthVia::Session(Some(raw_token.to_string())),
                token_scope: None,
            })
        } else {
            None
        }
    }))
}

/// Short, non-reversible public ID for a session (derived from its token hash).
pub fn session_public_id(token_hash: &str) -> String {
    token_hash.chars().take(16).collect()
}

pub fn list_sessions(
    db: &lantern_core::Db,
    user_id: &str,
    current_raw: Option<&str>,
) -> Result<Vec<ApiSessionInfo>, String> {
    let current_hash = current_raw.map(sha256_hex);
    let now = now_ms();
    let conn = db.lock();
    let _ = conn.execute("DELETE FROM sessions WHERE expires_at <= ?1", params![now]);
    let mut stmt = conn
        .prepare("SELECT token_hash, created_at, expires_at FROM sessions WHERE user_id = ?1 ORDER BY created_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![user_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows.flatten() {
        out.push(ApiSessionInfo {
            id: session_public_id(&row.0),
            created_at: row.1,
            expires_at: row.2,
            current: current_hash.as_deref() == Some(row.0.as_str()),
        });
    }
    Ok(out)
}

pub fn delete_session_by_public_id(
    db: &lantern_core::Db,
    user_id: &str,
    public_id: &str,
) -> Result<bool, String> {
    let conn = db.lock();
    let mut stmt = conn
        .prepare("SELECT token_hash FROM sessions WHERE user_id = ?1")
        .map_err(|e| e.to_string())?;
    let hashes: Vec<String> = stmt
        .query_map(params![user_id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|h| session_public_id(h) == public_id)
        .collect();
    let mut removed = false;
    for hash in hashes {
        let n = conn
            .execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash])
            .map_err(|e| e.to_string())?;
        removed = removed || n > 0;
    }
    Ok(removed)
}

pub fn delete_session(db: &lantern_core::Db, raw_token: &str) {
    let hash = sha256_hex(raw_token);
    if let Ok(conn) = Ok::<_, ()>(db.lock()) {
        let _ = conn.execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash]);
    }
}

pub fn delete_other_sessions(db: &lantern_core::Db, user_id: &str, keep_raw: Option<&str>) {
    let keep_hash = keep_raw.map(sha256_hex);
    let conn = db.lock();
    match keep_hash {
        Some(h) => {
            let _ = conn.execute(
                "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
                params![user_id, h],
            );
        }
        None => {
            let _ = conn.execute("DELETE FROM sessions WHERE user_id = ?1", params![user_id]);
        }
    }
}

// ---------------------------------------------------------------------------
// API tokens
// ---------------------------------------------------------------------------

type TokenAuthRow = (
    String,
    String,
    String,
    String,
    Option<i64>,
    String,
    Option<i64>,
);

pub fn api_token_auth(
    db: &lantern_core::Db,
    raw_token: &str,
) -> Result<Option<AuthContext>, String> {
    let hash = sha256_hex(raw_token);
    let now = now_ms();
    let conn = db.lock();
    let row: Option<TokenAuthRow> = conn
        .query_row(
            "SELECT t.id, u.id, u.username, u.role, t.last_used_at, t.scope, t.expires_at FROM api_tokens t JOIN users u ON u.id = t.user_id WHERE t.token_hash = ?1",
            params![hash],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((token_id, id, username, role, last_used, scope, expires_at)) = row {
        if expires_at.map(|exp| exp <= now).unwrap_or(false) {
            return Ok(None);
        }
        if last_used.map(|t| now - t > 60_000).unwrap_or(true) {
            let _ = conn.execute(
                "UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2",
                params![now, token_id],
            );
        }
        let scope = if scope == "read" { "read" } else { "full" };
        return Ok(Some(AuthContext {
            user_id: id,
            username,
            role,
            via: AuthVia::ApiToken,
            token_scope: Some(scope.to_string()),
        }));
    }
    Ok(None)
}

pub fn list_api_tokens(db: &lantern_core::Db, user_id: &str) -> Result<Vec<ApiTokenInfo>, String> {
    let conn = db.lock();
    let mut stmt = conn
        .prepare("SELECT id, name, prefix, scope, expires_at, created_at, last_used_at FROM api_tokens WHERE user_id = ?1 ORDER BY created_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![user_id], |r| {
            Ok(ApiTokenInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                prefix: r.get(2)?,
                scope: r.get(3)?,
                expires_at: r.get(4)?,
                created_at: r.get(5)?,
                last_used_at: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn create_api_token(
    db: &lantern_core::Db,
    user_id: &str,
    name: &str,
    scope: Option<&str>,
    expires_in_days: Option<u32>,
) -> Result<(String, ApiTokenInfo), String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 64 {
        return Err("token name must be 1 to 64 characters".into());
    }
    let scope = match scope.unwrap_or("full").trim().to_ascii_lowercase().as_str() {
        "full" | "readwrite" | "write" => "full",
        "read" | "readonly" | "read-only" => "read",
        other => {
            return Err(format!(
                "unknown token scope '{other}'; use 'full' or 'read'"
            ))
        }
    };
    let created_at = now_ms();
    let expires_at = match expires_in_days {
        Some(days) => {
            if days == 0 || days > 3650 {
                return Err("token lifetime must be between 1 and 3650 days".into());
            }
            Some(created_at + days as i64 * 24 * 60 * 60 * 1000)
        }
        None => None,
    };
    let count = list_api_tokens(db, user_id)?.len();
    if count >= 50 {
        return Err("token limit reached (50); delete an unused token first".into());
    }
    let raw = format!("lt_{}", random_hex(24));
    let prefix = format!("{}…", &raw[..10]);
    let hash = sha256_hex(&raw);
    let info = ApiTokenInfo {
        id: new_id(),
        name: name.to_string(),
        prefix,
        scope: scope.to_string(),
        expires_at,
        created_at,
        last_used_at: None,
    };
    let conn = db.lock();
    conn.execute(
        "INSERT INTO api_tokens (id, user_id, name, prefix, token_hash, scope, expires_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![info.id, user_id, info.name, info.prefix, hash, info.scope, info.expires_at, info.created_at],
    )
    .map_err(|e| e.to_string())?;
    Ok((raw, info))
}

pub fn delete_api_token(
    db: &lantern_core::Db,
    user_id: &str,
    token_id: &str,
) -> Result<bool, String> {
    let conn = db.lock();
    let n = conn
        .execute(
            "DELETE FROM api_tokens WHERE id = ?1 AND user_id = ?2",
            params![token_id, user_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

// ---------------------------------------------------------------------------
// Request authentication helpers
// ---------------------------------------------------------------------------

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE).iter() {
        let Ok(text) = value.to_str() else { continue };
        for part in text.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k == name {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    if value.len() > 7 && value[..7].eq_ignore_ascii_case("bearer ") {
        Some(value[7..].trim().to_string())
    } else {
        None
    }
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

pub fn is_secure_request(state: &AppState, headers: &HeaderMap) -> bool {
    if state
        .config
        .public_url
        .as_deref()
        .map(|u| u.starts_with("https://"))
        .unwrap_or(false)
    {
        return true;
    }
    if state.config.trust_proxy {
        if let Some(proto) = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
        {
            if proto
                .split(',')
                .next()
                .map(|p| p.trim().eq_ignore_ascii_case("https"))
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        SESSION_TTL_MS / 1000,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_session_cookie(secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn optional_auth(state: &AppState, headers: &HeaderMap) -> Option<AuthContext> {
    if state.config.disable_auth {
        return Some(AuthContext {
            user_id: "local".into(),
            username: "local".into(),
            role: "admin".into(),
            via: AuthVia::Open,
            token_scope: None,
        });
    }
    if let Some(token) = bearer_token(headers) {
        if let Ok(Some(ctx)) = api_token_auth(&state.db, &token) {
            return Some(ctx);
        }
        return None;
    }
    if let Some(cookie) = cookie_value(headers, SESSION_COOKIE) {
        if let Ok(Some(ctx)) = user_from_session(&state.db, &cookie) {
            return Some(ctx);
        }
    }
    None
}

/// Middleware for all protected API routes. Inserts `AuthContext` as an extension.
pub async fn require_auth(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    // Internal loopback calls from the relay tunnel bypass user auth using a
    // per-process secret that never leaves the machine.
    if let Some(secret) = req
        .headers()
        .get("x-lantern-internal")
        .and_then(|v| v.to_str().ok())
    {
        if constant_time_eq(secret, &state.internal_secret) {
            req.extensions_mut().insert(AuthContext {
                user_id: "internal".into(),
                username: "relay".into(),
                role: "admin".into(),
                via: AuthVia::Internal,
                token_scope: None,
            });
            return Ok(next.run(req).await);
        }
    }
    if state.config.disable_auth {
        req.extensions_mut().insert(AuthContext {
            user_id: "local".into(),
            username: "local".into(),
            role: "admin".into(),
            via: AuthVia::Open,
            token_scope: None,
        });
        return Ok(next.run(req).await);
    }
    if let Some(token) = bearer_token(req.headers()) {
        return match api_token_auth(&state.db, &token) {
            Ok(Some(ctx)) => {
                if ctx.via == AuthVia::ApiToken
                    && ctx.token_scope.as_deref() == Some("read")
                    && !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
                {
                    return Err(ApiError::forbidden(
                        "This API token is read-only. Use a token with full access to make changes.",
                    ));
                }
                req.extensions_mut().insert(ctx);
                Ok(next.run(req).await)
            }
            Ok(None) => Err(ApiError::unauthorized("Invalid or expired API token")),
            Err(e) => Err(ApiError::internal(e)),
        };
    }
    if let Some(cookie) = cookie_value(req.headers(), SESSION_COOKIE) {
        if let Some(ctx) = user_from_session(&state.db, &cookie).map_err(ApiError::internal)? {
            req.extensions_mut().insert(ctx);
            return Ok(next.run(req).await);
        }
    }
    Err(ApiError::unauthorized("Authentication required"))
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

pub async fn bootstrap(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<BootstrapInfo>, ApiError> {
    let needs_setup = user_count(&state.db).map_err(ApiError::internal)? == 0;
    let ctx = optional_auth(&state, &headers);
    // Both modes use the same UI appearance/feature flags (the relay portal
    // does not run scans, but appearance/UI flags still apply there).
    let features = state.flags().await;
    Ok(Json(BootstrapInfo {
        mode: state.mode().as_str().to_string(),
        app_name: lantern_core::APP_NAME.to_string(),
        version: state.version.clone(),
        auth_enabled: !state.config.disable_auth,
        auth_disabled: state.config.disable_auth,
        needs_setup: if state.config.disable_auth {
            false
        } else {
            needs_setup
        },
        authenticated: ctx.is_some(),
        user: ctx.map(|c| c.user()),
        features,
    }))
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub password: String,
}

pub async fn setup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SetupRequest>,
) -> Result<Response, ApiError> {
    if state.config.disable_auth {
        return Err(ApiError::bad_request(
            "Authentication is disabled for this server",
        ));
    }
    let count = user_count(&state.db).map_err(ApiError::internal)?;
    if count > 0 {
        return Err(ApiError::conflict(
            "Setup is already complete. Sign in instead.",
        ));
    }
    let user = create_user(&state.db, &req.username, &req.password, "admin")
        .map_err(ApiError::bad_request)?;
    let token = create_session(&state.db, &user.id).map_err(ApiError::internal)?;
    let secure = is_secure_request(&state, &headers);
    let mut resp = Json(json!({ "user": user })).into_response();
    if let Ok(v) = HeaderValue::from_str(&session_cookie(&token, secure)) {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(resp)
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

async fn login_is_limited(state: &AppState, key: &str, max: usize) -> bool {
    let now = now_ms();
    let mut map = state.login_failures.lock().await;
    map.retain(|_, times| {
        times.retain(|t| now - *t < LOGIN_FAILURE_WINDOW_MS);
        !times.is_empty()
    });
    map.get(key)
        .map(|times| times.len() >= max)
        .unwrap_or(false)
}

async fn record_login_failure(state: &AppState, key: &str, cap: usize) {
    let now = now_ms();
    let mut map = state.login_failures.lock().await;
    let times = map.entry(key.to_string()).or_default();
    times.push(now);
    if times.len() > cap * 2 {
        let excess = times.len() - cap;
        times.drain(0..excess);
    }
}

async fn clear_login_failures(state: &AppState, key: &str) {
    state.login_failures.lock().await.remove(key);
}

/// Client address for sign-in throttling: the first forwarded address when a
/// trusted proxy is configured, otherwise the direct peer address.
pub fn client_ip_key(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Option<String> {
    if state.config.trust_proxy {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = xff
                .split(',')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if let Ok(ip) = first.parse::<IpAddr>() {
                    return Some(ip.to_string());
                }
            }
        }
    }
    peer.map(|ip| ip.to_string())
}

fn ip_throttle_key(ip: Option<String>) -> Option<String> {
    ip.filter(|ip| {
        let parsed = ip.parse::<IpAddr>().ok();
        // Loopback carries the local UI and relay tunnel traffic; throttling it
        // per address would lock out every relay user at once.
        !parsed.map(|a| a.is_loopback()).unwrap_or(false)
    })
    .map(|ip| format!("ip:{ip}"))
}

/// Direct peer address from the connection, when the server was started with
/// `into_make_service_with_connect_info`. Missing in tests and in-process calls.
pub struct PeerIp(pub Option<IpAddr>);

impl<S> axum::extract::FromRequestParts<S> for PeerIp
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(PeerIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip()),
        ))
    }
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    PeerIp(peer_ip): PeerIp,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    if state.config.disable_auth {
        return Err(ApiError::bad_request(
            "Authentication is disabled for this server",
        ));
    }
    let throttle_key = req.username.trim().to_ascii_lowercase();
    let ip_key = ip_throttle_key(client_ip_key(&state, &headers, peer_ip));
    if login_is_limited(&state, &throttle_key, LOGIN_MAX_FAILURES).await
        || match &ip_key {
            Some(key) => login_is_limited(&state, key, LOGIN_IP_MAX_FAILURES).await,
            None => false,
        }
    {
        return Err(ApiError::too_many_requests(
            "Too many failed sign-in attempts. Try again in a few minutes.",
        ));
    }
    let found = find_user_with_hash(&state.db, &req.username).map_err(ApiError::internal)?;
    let Some((user, hash)) = found else {
        record_login_failure(&state, &throttle_key, LOGIN_MAX_FAILURES).await;
        if let Some(key) = &ip_key {
            record_login_failure(&state, key, LOGIN_IP_MAX_FAILURES).await;
        }
        return Err(ApiError::unauthorized("Invalid username or password"));
    };
    if !verify_password(&req.password, &hash) {
        record_login_failure(&state, &throttle_key, LOGIN_MAX_FAILURES).await;
        if let Some(key) = &ip_key {
            record_login_failure(&state, key, LOGIN_IP_MAX_FAILURES).await;
        }
        return Err(ApiError::unauthorized("Invalid username or password"));
    }
    clear_login_failures(&state, &throttle_key).await;
    if let Some(key) = &ip_key {
        clear_login_failures(&state, key).await;
    }
    let token = create_session(&state.db, &user.id).map_err(ApiError::internal)?;
    let secure = is_secure_request(&state, &headers);
    let mut resp = Json(json!({ "user": user })).into_response();
    if let Ok(v) = HeaderValue::from_str(&session_cookie(&token, secure)) {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(resp)
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(ctx): Extension<AuthContext>,
) -> Result<Response, ApiError> {
    if let Some(cookie) = cookie_value(&headers, SESSION_COOKIE) {
        delete_session(&state.db, &cookie);
    }
    let _ = ctx;
    let secure = is_secure_request(&state, &headers);
    let mut resp = Json(json!({ "ok": true })).into_response();
    if let Ok(v) = HeaderValue::from_str(&clear_session_cookie(secure)) {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(resp)
}

pub async fn me(Extension(ctx): Extension<AuthContext>) -> Json<serde_json::Value> {
    Json(json!({ "user": ctx.user() }))
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if matches!(ctx.via, AuthVia::Open | AuthVia::Internal) {
        return Err(ApiError::bad_request(
            "This session is not backed by a local password account",
        ));
    }
    let found = find_user_with_hash(&state.db, &ctx.username).map_err(ApiError::internal)?;
    let Some((user, hash)) = found else {
        return Err(ApiError::not_found("User not found"));
    };
    if !verify_password(&req.current_password, &hash) {
        return Err(ApiError::bad_request("Current password is not correct"));
    }
    if req.current_password == req.new_password {
        return Err(ApiError::bad_request(
            "The new password must be different from the current one",
        ));
    }
    update_password(&state.db, &user.id, &req.new_password).map_err(ApiError::bad_request)?;
    let keep = match &ctx.via {
        AuthVia::Session(Some(raw)) => Some(raw.as_str()),
        _ => None,
    };
    delete_other_sessions(&state.db, &user.id, keep);
    Ok(Json(
        json!({ "ok": true, "message": "Password updated. Other sessions were signed out." }),
    ))
}

pub async fn list_tokens(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
) -> Result<Json<Vec<ApiTokenInfo>>, ApiError> {
    let tokens = list_api_tokens(&state.db, &ctx.user_id).map_err(ApiError::internal)?;
    Ok(Json(tokens))
}

#[derive(Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub expires_in_days: Option<u32>,
}

pub async fn create_token(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Json(req): Json<CreateTokenRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if matches!(ctx.via, AuthVia::Open | AuthVia::Internal) {
        return Err(ApiError::bad_request(
            "Create an admin account first; tokens belong to a user account",
        ));
    }
    let (raw, info) = create_api_token(
        &state.db,
        &ctx.user_id,
        &req.name,
        req.scope.as_deref(),
        req.expires_in_days,
    )
    .map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "token": raw, "info": info })))
}

pub async fn list_sessions_handler(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
) -> Result<Json<Vec<ApiSessionInfo>>, ApiError> {
    if matches!(ctx.via, AuthVia::Open | AuthVia::Internal) {
        return Ok(Json(Vec::new()));
    }
    let current = match &ctx.via {
        AuthVia::Session(Some(raw)) => Some(raw.as_str()),
        _ => None,
    };
    let list = list_sessions(&state.db, &ctx.user_id, current).map_err(ApiError::internal)?;
    Ok(Json(list))
}

pub async fn delete_session_handler(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let current = match &ctx.via {
        AuthVia::Session(Some(raw)) => Some(session_public_id(&sha256_hex(raw))),
        _ => None,
    };
    if current.as_deref() == Some(id.as_str()) {
        return Err(ApiError::bad_request(
            "Use Log out to end the current session",
        ));
    }
    let removed =
        delete_session_by_public_id(&state.db, &ctx.user_id, &id).map_err(ApiError::internal)?;
    if !removed {
        return Err(ApiError::not_found("Session not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_token(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = delete_api_token(&state.db, &ctx.user_id, &id).map_err(ApiError::internal)?;
    if !removed {
        return Err(ApiError::not_found("Token not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Used by the CLI to seed the first admin from LANTERN_ADMIN_PASSWORD.
pub fn ensure_admin_from_env(db: &lantern_core::Db) -> Result<Option<String>, String> {
    if user_count(db)? > 0 {
        return Ok(None);
    }
    let Ok(password) = std::env::var("LANTERN_ADMIN_PASSWORD") else {
        return Ok(None);
    };
    if password.is_empty() {
        return Ok(None);
    }
    let username = std::env::var("LANTERN_ADMIN_USER").unwrap_or_else(|_| "admin".to_string());
    let user = create_user(db, &username, &password, "admin")?;
    Ok(Some(user.username))
}

/// Used by tests and handlers to generate a password-reset-free admin.
pub fn reset_user_password(
    db: &lantern_core::Db,
    username: &str,
    new_password: &str,
) -> Result<(), String> {
    let Some((user, _)) = find_user_with_hash(db, username)? else {
        return Err("user not found".into());
    };
    update_password(db, &user.id, new_password)?;
    delete_other_sessions(db, &user.id, None);
    Ok(())
}

pub fn status_for_missing_user() -> StatusCode {
    StatusCode::NOT_FOUND
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_roundtrip() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(verify_password("correct horse battery", &hash));
        assert!(!verify_password("wrong password", &hash));
        assert_ne!(hash, "correct horse battery");
    }

    #[test]
    fn validates_usernames_and_passwords() {
        assert!(validate_username("admin").is_ok());
        assert!(validate_username("a").is_err());
        assert!(validate_username("bad name!").is_err());
        assert!(validate_password("short").is_err());
        assert!(validate_password("password").is_err());
        assert!(validate_password("long-enough-secret").is_ok());
    }

    #[test]
    fn cookies_and_bearer_parse() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; lantern_session=ls_abc; b=2"),
        );
        assert_eq!(cookie_value(&h, SESSION_COOKIE).as_deref(), Some("ls_abc"));
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer lt_xyz"),
        );
        assert_eq!(bearer_token(&h).as_deref(), Some("lt_xyz"));
        assert!(constant_time_eq("abc", "abc"));
        assert!(!constant_time_eq("abc", "abd"));
    }

    #[test]
    fn api_tokens_store_scope_and_expiry() {
        let db = lantern_core::Db::open_in_memory().unwrap();
        let user = create_user(&db, "admin", "long-enough-secret", "admin").unwrap();
        let (raw, info) = create_api_token(&db, &user.id, "dash", Some("read"), Some(7)).unwrap();
        assert_eq!(info.scope, "read");
        assert!(info.expires_at.unwrap() > now_ms());
        let ctx = api_token_auth(&db, &raw).unwrap().unwrap();
        assert_eq!(ctx.token_scope.as_deref(), Some("read"));
        assert!(create_api_token(&db, &user.id, "bad", Some("root"), None).is_err());
        assert!(create_api_token(&db, &user.id, "bad", None, Some(0)).is_err());
        // Expire the token manually and confirm it no longer authenticates.
        {
            let conn = db.lock();
            conn.execute(
                "UPDATE api_tokens SET expires_at = 1 WHERE id = ?1",
                params![info.id],
            )
            .unwrap();
        }
        assert!(api_token_auth(&db, &raw).unwrap().is_none());
    }

    #[test]
    fn sessions_can_be_listed_and_revoked() {
        let db = lantern_core::Db::open_in_memory().unwrap();
        let user = create_user(&db, "admin", "long-enough-secret", "admin").unwrap();
        let first = create_session(&db, &user.id).unwrap();
        let second = create_session(&db, &user.id).unwrap();
        let list = list_sessions(&db, &user.id, Some(&first)).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list.iter().filter(|s| s.current).count(), 1);
        let other = list.iter().find(|s| !s.current).unwrap();
        assert!(delete_session_by_public_id(&db, &user.id, &other.id).unwrap());
        assert!(user_from_session(&db, &second).unwrap().is_none());
        assert!(user_from_session(&db, &first).unwrap().is_some());
        assert!(!delete_session_by_public_id(&db, &user.id, &other.id).unwrap());
    }

    #[test]
    fn client_ip_prefers_forwarded_address_only_for_trusted_proxies() {
        let mut config = crate::state::ServerConfig::new(
            crate::state::ServerMode::Agent,
            "127.0.0.1".parse().unwrap(),
            0,
            std::path::PathBuf::from("/tmp/lantern-unused"),
        );
        let mut state = crate::state::AppState::new(
            config.clone(),
            lantern_core::Db::open_in_memory().unwrap(),
        );
        let mut h = HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        let peer: IpAddr = "10.0.0.5".parse().unwrap();
        assert_eq!(
            client_ip_key(&state, &h, Some(peer)).as_deref(),
            Some("10.0.0.5")
        );
        config.trust_proxy = true;
        state = crate::state::AppState::new(config, lantern_core::Db::open_in_memory().unwrap());
        assert_eq!(
            client_ip_key(&state, &h, Some(peer)).as_deref(),
            Some("203.0.113.9")
        );
        assert_eq!(ip_throttle_key(Some("127.0.0.1".into())), None);
        assert_eq!(
            ip_throttle_key(Some("203.0.113.9".into())).as_deref(),
            Some("ip:203.0.113.9")
        );
    }
}
