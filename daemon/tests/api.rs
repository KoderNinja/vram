//! API integration + security tests against the real Linux adapter.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;
use vramd::config::DaemonConfig;
use vramd::service::AppState;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn state(dir: &std::path::Path) -> Arc<AppState> {
    let mut cfg = DaemonConfig::default();
    cfg.data_dir = dir.to_path_buf();
    let store = vram_telemetry::TelemetryStore::open(&dir.join("t.db")).unwrap();
    let st = AppState::new(
        vramd::platform::native_adapter(),
        cfg,
        Some(dir.join("vramd.toml")),
        store,
        TOKEN.into(),
    )
    .unwrap();
    st.tick().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    st.tick().unwrap();
    st
}

async fn call(
    st: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: Option<&str>,
    host: &str,
    body: Option<&str>,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", host);
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(s) => b
            .header("content-type", "application/json")
            .body(Body::from(s.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let res = vramd::api::router(st.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn assert_rejected(s: StatusCode, msg: &str) {
    assert!(
        s == StatusCode::BAD_REQUEST || s == StatusCode::UNPROCESSABLE_ENTITY,
        "{s}: {msg}"
    );
}

async fn get(st: &Arc<AppState>, uri: &str) -> (StatusCode, Value) {
    call(st, "GET", uri, Some(TOKEN), "127.0.0.1:7878", None).await
}

#[tokio::test]
async fn rejects_unauthenticated_and_bad_hosts() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    for uri in [
        "/api/v1/system",
        "/api/v1/memory",
        "/api/v1/policy",
        "/api/v1/nope",
    ] {
        assert_eq!(
            call(&st, "GET", uri, None, "localhost", None).await.0,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        assert_eq!(
            call(&st, "GET", uri, Some("wrong"), "localhost", None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        let almost = &TOKEN[..63];
        assert_eq!(
            call(&st, "GET", uri, Some(almost), "localhost", None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        call(
            &st,
            "POST",
            "/api/v1/optimization/start",
            None,
            "localhost",
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert!(
        !st.engine.lock().unwrap().optimization_active(),
        "unauthenticated POST must have no effect"
    );
    // DNS rebinding: valid token but attacker-controlled Host.
    assert_eq!(
        call(
            &st,
            "GET",
            "/api/v1/system",
            Some(TOKEN),
            "evil.example:7878",
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn memory_matches_proc_meminfo() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let (s, v) = get(&st, "/api/v1/memory").await;
    assert_eq!(s, StatusCode::OK);
    let raw = std::fs::read_to_string("/proc/meminfo").unwrap();
    let kb: u64 = raw
        .lines()
        .find(|l| l.starts_with("MemTotal:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(v["memory"]["total_physical"]["kind"], "measured");
    assert_eq!(
        v["memory"]["total_physical"]["value"].as_u64().unwrap(),
        kb * 1024
    );
    assert_eq!(v["memory"]["used"]["kind"], "derived");
}

#[tokio::test]
async fn all_read_endpoints_ok() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    for uri in [
        "/api/v1/system",
        "/api/v1/memory",
        "/api/v1/pressure",
        "/api/v1/tiers",
        "/api/v1/compression",
        "/api/v1/policy",
        "/api/v1/health",
        "/api/v1/platform-capabilities",
        "/api/v1/configuration",
        "/api/v1/prediction",
        "/api/v1/history?seconds=600&points=50",
        "/api/v1/events?limit=5",
    ] {
        let (s, v) = get(&st, uri).await;
        assert_eq!(s, StatusCode::OK, "{uri}: {v}");
    }
    let (_, tiers) = get(&st, "/api/v1/tiers").await;
    assert_eq!(tiers["tiers"].as_array().unwrap().len(), 4);
    assert_eq!(tiers["tiers"][3]["capacity_bytes"]["kind"], "unavailable");
    let (_, h) = get(&st, "/api/v1/history?seconds=600").await;
    assert!(h["samples"].as_array().unwrap().len() >= 2);
    let (_, c) = get(&st, "/api/v1/configuration").await;
    assert!(
        c.get("token").is_none() && !c.to_string().contains(TOKEN),
        "token must never be returned"
    );
}

#[tokio::test]
async fn input_validation() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let post = |uri: &'static str, body: &'static str| {
        let st = st.clone();
        async move { call(&st, "POST", uri, Some(TOKEN), "localhost", Some(body)).await }
    };
    assert_rejected(post("/api/v1/policy", "{").await.0, "");
    assert_rejected(
        post("/api/v1/policy", r#"{"mode":"turbo","budgets":{}}"#)
            .await
            .0,
        "",
    );
    assert_rejected(
        post(
            "/api/v1/policy",
            r#"{"mode":"custom","budgets":{"max_cpu_fraction":0.99}}"#,
        )
        .await
        .0,
        "",
    );
    assert_rejected(
        post(
            "/api/v1/policy",
            r#"{"mode":"custom","budgets":{"rm":"-rf"}}"#,
        )
        .await
        .0,
        "",
    );
    assert_rejected(
        post("/api/v1/configuration", r#"{"sample_interval_ms":1}"#)
            .await
            .0,
        "",
    );
    assert_rejected(
        post("/api/v1/configuration", r#"{"listen":"0.0.0.0:1"}"#)
            .await
            .0,
        "listen is not runtime-mutable",
    );
    assert_rejected(get(&st, "/api/v1/history?seconds=abc").await.0, "");
    assert_rejected(get(&st, "/api/v1/history?evil=1").await.0, "");
    let big = format!(
        r#"{{"mode":"custom","budgets":{{}},"x":"{}"}}"#,
        "a".repeat(200_000)
    );
    let (s, _) = call(
        &st,
        "POST",
        "/api/v1/policy",
        Some(TOKEN),
        "localhost",
        Some(&big),
    )
    .await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        st.engine.lock().unwrap().get_memory_policy_mode(),
        vram_types::PolicyMode::Balanced
    );
}

trait ModeExt {
    fn get_memory_policy_mode(&self) -> vram_types::PolicyMode;
}
impl ModeExt for vram_engine::Engine {
    fn get_memory_policy_mode(&self) -> vram_types::PolicyMode {
        use vram_engine::MemoryCore;
        self.get_memory_policy().mode
    }
}

#[tokio::test]
async fn policy_config_and_optimization_persist() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let (s, _) = call(
        &st,
        "POST",
        "/api/v1/policy",
        Some(TOKEN),
        "localhost",
        Some(r#"{"mode":"capacity","budgets":{"max_compressed_fraction":0.4}}"#),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &st,
        "POST",
        "/api/v1/configuration",
        Some(TOKEN),
        "localhost",
        Some(r#"{"sample_interval_ms":2000}"#),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let saved = DaemonConfig::load(&d.path().join("vramd.toml")).unwrap();
    assert_eq!(saved.policy.mode, vram_types::PolicyMode::Capacity);
    assert_eq!(saved.policy.budgets.max_compressed_fraction, 0.4);
    assert_eq!(saved.sample_interval_ms, 2000);

    assert_eq!(
        call(
            &st,
            "POST",
            "/api/v1/optimization/start",
            Some(TOKEN),
            "localhost",
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(st.engine.lock().unwrap().optimization_active());
    assert_eq!(
        call(
            &st,
            "POST",
            "/api/v1/optimization/stop",
            Some(TOKEN),
            "localhost",
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(!st.engine.lock().unwrap().optimization_active());
    let (_, ev) = get(&st, "/api/v1/events?limit=50").await;
    assert!(ev["events"].as_array().unwrap().len() >= 4);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn zram_plan_is_read_only() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let (s, v) = get(&st, "/api/v1/zram-plan?fraction=0.25&algorithm=lz4").await;
    // Either a plan (no zram present) or a refusal (zram already configured).
    assert!(s == StatusCode::OK || s == StatusCode::CONFLICT, "{s} {v}");
    if s == StatusCode::OK {
        assert_eq!(v["executed"], false);
    }
    assert_eq!(
        get(&st, "/api/v1/zram-plan?algorithm=$(reboot)").await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn benchmark_endpoint_runs_real_suite() {
    let d = tempfile::tempdir().unwrap();
    let st = state(d.path());
    let (s, v) = call(
        &st,
        "POST",
        "/api/v1/compression/benchmark",
        Some(TOKEN),
        "localhost",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let results = v["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(results.iter().all(|r| r["integrity_verified"] == true));
    let (_, c) = get(&st, "/api/v1/compression").await;
    assert!(c["userspace_engine"]["last_benchmark"].is_object());
}
