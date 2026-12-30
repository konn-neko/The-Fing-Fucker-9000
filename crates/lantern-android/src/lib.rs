//! Android JNI bridge. The Android app loads `liblantern_android.so`, calls
//! `startAgent(filesDir, disableAuth)`, and gets back a localhost port that
//! serves the full agent + web UI from inside the app process.
//!
//! The bridge also lets the foreground service ask whether a scan is active
//! and when the next scheduled scan is due, and tells the app (through
//! `AgentEvents.onAgentActivityChanged`) when either changes.

use jni::objects::{GlobalRef, JClass, JString};
use jni::sys::{jboolean, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::{JNIEnv, JavaVM};
use lantern_server::state::{AppState, ServerConfig, ServerMode};
use lantern_server::{bind_listener, build_router, create_state};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Runtime;

struct RunningAgent {
    port: u16,
    runtime: Runtime,
    state: Arc<AppState>,
}

static AGENT: OnceLock<Mutex<Option<RunningAgent>>> = OnceLock::new();
static LAST_ERROR: OnceLock<Mutex<String>> = OnceLock::new();
static JAVA_VM: OnceLock<JavaVM> = OnceLock::new();
static HOST_CLASS: OnceLock<GlobalRef> = OnceLock::new();

fn agent_slot() -> &'static Mutex<Option<RunningAgent>> {
    AGENT.get_or_init(|| Mutex::new(None))
}

fn error_slot() -> &'static Mutex<String> {
    LAST_ERROR.get_or_init(|| Mutex::new(String::new()))
}

fn set_error(message: impl Into<String>) -> jint {
    let msg = message.into();
    *error_slot().lock().unwrap_or_else(|e| e.into_inner()) = msg;
    -1
}

/// Tell the Android host that scan or schedule state changed. Safe to call from
/// any thread; does nothing when the agent runs outside the Android app.
fn notify_host() {
    let Some(vm) = JAVA_VM.get() else {
        return;
    };
    let Some(class_ref) = HOST_CLASS.get() else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    // Use the class cached in `startAgent`: FindClass on a native thread attached
    // with AttachCurrentThread uses the system class loader, which cannot see the
    // app's own classes on Android.
    let Ok(obj) = env.new_local_ref(class_ref.as_obj()) else {
        return;
    };
    let class = JClass::from(obj);
    let called = env.call_static_method(&class, "onAgentActivityChanged", "()V", &[]);
    if called.is_err() || env.exception_check().unwrap_or(false) {
        // The host class may be unavailable while the process shuts down; clear
        // any pending Java exception so the agent threads keep working.
        let _ = env.exception_clear();
    }
}

fn with_state<T>(f: impl FnOnce(&Arc<AppState>) -> T) -> Option<T> {
    let slot = agent_slot().lock().unwrap_or_else(|e| e.into_inner());
    slot.as_ref().map(|agent| f(&agent.state))
}

fn start_impl(files_dir: &str, disable_auth: bool) -> Result<u16, String> {
    let mut slot = agent_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = slot.as_ref() {
        return Ok(existing.port);
    }
    if files_dir.trim().is_empty() {
        return Err("Android files directory is empty".into());
    }
    let data_dir = PathBuf::from(files_dir).join("lantern");
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("could not create data directory: {e}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("lantern")
        .enable_all()
        .build()
        .map_err(|e| format!("could not start async runtime: {e}"))?;
    let data_dir_clone = data_dir.clone();
    let result: Result<(u16, Arc<AppState>), String> = runtime.block_on(async move {
        // Bind loopback on an ephemeral port so Lantern never conflicts with
        // another app and is not reachable from other devices.
        let listener = bind_listener(std::net::SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            0,
        ))
        .await?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let mut config = ServerConfig::new(
            ServerMode::Agent,
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            data_dir_clone,
        );
        config.disable_auth = disable_auth;
        let state = create_state(config)?;
        // Let the Android service re-check its wake lock and alarm whenever a
        // scan or schedule changes. Outside Android the hook is never installed.
        state.set_activity_hook(Arc::new(notify_host));
        let router = build_router(state.clone());
        tokio::spawn(async move {
            if let Err(e) = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            {
                tracing::error!("Android agent server stopped: {e}");
            }
        });
        Ok((port, state))
    });
    match result {
        Ok((port, host_state)) => {
            *slot = Some(RunningAgent {
                port,
                runtime,
                state: host_state,
            });
            *error_slot().lock().unwrap_or_else(|e| e.into_inner()) = String::new();
            Ok(port)
        }
        Err(e) => {
            runtime.shutdown_background();
            Err(e)
        }
    }
}

fn stop_impl() {
    let mut slot = agent_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(agent) = slot.take() {
        agent.runtime.shutdown_background();
    }
}

/// Start the embedded Lantern agent. Returns the localhost port, or a negative
/// value on error (read `lastError()` for details). Safe to call repeatedly.
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_startAgent(
    mut env: JNIEnv,
    _class: JClass,
    files_dir: JString,
    disable_auth: jboolean,
) -> jint {
    if let Ok(vm) = env.get_java_vm() {
        let _ = JAVA_VM.set(vm);
    }
    if HOST_CLASS.get().is_none() {
        // Called from a Java thread here, so FindClass sees the app's class loader.
        match env.find_class("dev/lantern/agent/AgentEvents") {
            Ok(class) => match env.new_global_ref(class) {
                Ok(global) => {
                    let _ = HOST_CLASS.set(global);
                }
                Err(_) => {
                    let _ = env.exception_clear();
                }
            },
            Err(_) => {
                let _ = env.exception_clear();
            }
        }
    }
    let dir: String = match env.get_string(&files_dir) {
        Ok(s) => s.into(),
        Err(e) => return set_error(format!("could not read filesDir: {e}")),
    };
    match start_impl(&dir, disable_auth != JNI_FALSE) {
        Ok(port) => port as jint,
        Err(e) => set_error(e),
    }
}

/// Stop the embedded agent and free its port and runtime.
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_stopAgent(_env: JNIEnv, _class: JClass) {
    stop_impl();
}

/// Return the last start error (empty when the last start succeeded).
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_lastError<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jstring {
    let message = error_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    match env.new_string(message) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Report whether the embedded agent is currently running (1) or not (0).
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_isRunning(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    let running = agent_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    if running {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

/// Report whether a scan is queued or running (1) or not (0).
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_hasActiveScan(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    let active = with_state(|state| state.scan_active()).unwrap_or(false);
    if active {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

/// Epoch milliseconds of the next enabled scheduled scan, or 0 when none is pending.
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_nextScheduledRunAt(
    _env: JNIEnv,
    _class: JClass,
) -> jlong {
    with_state(|state| state.next_scheduled_run_at()).unwrap_or(0) as jlong
}

/// Wake the agent's scheduler loop so a due scheduled scan starts now.
#[no_mangle]
pub extern "system" fn Java_dev_lantern_agent_NativeBridge_wakeScheduler(
    _env: JNIEnv,
    _class: JClass,
) {
    let _ = with_state(|state| state.scheduler_wake.notify_one());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_on_loopback_and_reuses_port() {
        let dir = std::env::temp_dir().join(format!("lantern-android-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = start_impl(dir.to_str().unwrap(), true).unwrap();
        assert!(port > 0);
        // Calling again returns the same port (idempotent).
        assert_eq!(start_impl(dir.to_str().unwrap(), true).unwrap(), port);
        stop_impl();
        assert!(agent_slot().lock().unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
