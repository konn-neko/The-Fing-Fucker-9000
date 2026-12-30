//! Lantern server: REST + WebSocket API, embedded web UI host, agent runtime,
//! authentication, and cloud relay.

pub mod api;
pub mod assets;
pub mod auth;
pub mod error;
pub mod relay;
pub mod relay_client;
pub mod state;
pub mod tunnel;

pub use api::{build_router, create_state};
pub use state::{RelayConfig, ServerConfig, ServerMode};

use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

/// Bind the HTTP listener for an agent or relay.
pub async fn bind_listener(addr: SocketAddr) -> Result<TcpListener, String> {
    TcpListener::bind(addr)
        .await
        .map_err(|e| format!("could not bind {addr}: {e}"))
}

/// Run the HTTP/WebSocket server on an already-bound listener.
pub async fn serve_listener(
    state: Arc<state::AppState>,
    listener: TcpListener,
) -> Result<(), String> {
    axum::serve(
        listener,
        build_router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| format!("server error: {e}"))
}

/// Persist relay enrollment settings (used by `lantern enroll`).
pub fn save_enrollment(
    data_dir: &std::path::Path,
    relay_url: &str,
    token: &str,
    name: &str,
) -> Result<(String, String), String> {
    let base = relay_client::normalize_relay_url(relay_url)?;
    let token = token.trim();
    if !relay_client::is_plausible_relay_token(token) {
        return Err(
            "enrollment token must start with 'lr_' and be copied from the relay portal".into(),
        );
    }
    let name = name.trim();
    if name.chars().count() > 64 || name.chars().any(|c| c.is_control()) {
        return Err(
            "agent name must be at most 64 characters and contain no control characters".into(),
        );
    }
    let agent_name = if name.is_empty() {
        lantern_core::hostname_string()
    } else {
        name.to_string()
    };
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("could not create data directory: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700));
    }
    let db = lantern_core::Db::open(&data_dir.join("lantern.db"))?;
    let mut cfg: RelayConfig = db.get_setting_json("relay")?.unwrap_or_default();
    cfg.relay_url = base.clone();
    cfg.token = token.to_string();
    cfg.agent_name = agent_name.clone();
    cfg.enabled = true;
    db.set_setting_json("relay", &cfg)?;
    Ok((base, agent_name))
}
