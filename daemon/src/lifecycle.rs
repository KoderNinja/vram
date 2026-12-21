//! Process lifecycle: systemd notification (READY / WATCHDOG / STOPPING) and
//! shutdown signals. Works without systemd (all notifications become no-ops).

use std::time::Duration;

/// Send a datagram to `$NOTIFY_SOCKET` if set. Errors are logged, not fatal.
pub fn sd_notify(state: &str) {
    #[cfg(target_os = "linux")]
    {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::{SocketAddr, UnixDatagram};
        let Some(path) = std::env::var_os("NOTIFY_SOCKET") else {
            return;
        };
        let path = path.to_string_lossy().into_owned();
        let addr = if let Some(abs) = path.strip_prefix('@') {
            SocketAddr::from_abstract_name(abs.as_bytes())
        } else {
            SocketAddr::from_pathname(&path)
        };
        let r = addr.and_then(|a| {
            let s = UnixDatagram::unbound()?;
            s.send_to_addr(state.as_bytes(), &a).map(|_| ())
        });
        if let Err(e) = r {
            tracing::warn!(error = %e, "sd_notify failed");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = state;
}

/// Watchdog ping interval (half of `WATCHDOG_USEC`) when systemd requests one.
pub fn watchdog_interval() -> Option<Duration> {
    let usec: u64 = std::env::var("WATCHDOG_USEC").ok()?.parse().ok()?;
    if let Ok(pid) = std::env::var("WATCHDOG_PID") {
        if pid.parse::<u32>().ok()? != std::process::id() {
            return None;
        }
    }
    (usec > 0).then(|| Duration::from_micros(usec / 2))
}

/// Resolves on SIGINT or SIGTERM.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => tracing::info!("SIGINT received"),
        _ = term => tracing::info!("SIGTERM received"),
    }
}
