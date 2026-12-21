//! End-to-end: start the real binary, query it over TCP, stop it with SIGTERM.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn http_get(port: u16, path: &str, token: Option<&str>) -> Option<(u16, String)> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Connection: close\r\n\r\n"
    )
    .ok()?;
    let mut buf = String::new();
    s.read_to_string(&mut buf).ok()?;
    let code = buf.split_whitespace().nth(1)?.parse().ok()?;
    Some((code, buf))
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn daemon_starts_serves_and_stops_gracefully() {
    let d = tempfile::tempdir().unwrap();
    let port = free_port();
    let cfg = d.path().join("vramd.toml");
    std::fs::write(
        &cfg,
        format!(
            "listen = \"127.0.0.1:{port}\"\nsample_interval_ms = 250\ndata_dir = \"{}\"\n",
            d.path().join("data").display()
        ),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_vramd");
    let mut child = Command::new(bin)
        .args(["--config", cfg.to_str().unwrap(), "run"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let start = Instant::now();
    while http_get(port, "/api/v1/health", None).is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "daemon did not start"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let token = std::fs::read_to_string(d.path().join("data/api-token")).unwrap();
    assert_eq!(http_get(port, "/api/v1/health", None).unwrap().0, 401);
    std::thread::sleep(Duration::from_millis(800));
    let (code, body) = http_get(port, "/api/v1/memory", Some(token.trim())).unwrap();
    assert_eq!(code, 200, "{body}");
    assert!(body.contains("\"total_physical\""));
    let (code, body) = http_get(port, "/api/v1/history?seconds=60", Some(token.trim())).unwrap();
    assert_eq!(code, 200);
    assert!(
        body.matches("\"ts_ms\"").count() >= 2,
        "sampler persisted samples: {body}"
    );

    // SAFETY: sending SIGTERM to our own child process.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "daemon did not stop"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(status.success(), "exit {status:?}\n{err}");
    assert!(err.contains("shutdown complete"), "{err}");
    assert!(!err.contains(token.trim()), "token must never be logged");
}
