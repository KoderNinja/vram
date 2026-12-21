//! Versioned local HTTP API (`/api/v1`). JSON request/response bodies.
//! See docs/api/README.md for the contract.

use crate::auth::{host_is_loopback, token_eq};
use crate::config::ConfigUpdate;
use crate::service::{now_ms, AppState};
use axum::extract::{DefaultBodyLimit, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use vram_compression::bench::{run_suite, BenchConfig};
use vram_engine::MemoryCore;
use vram_types::{MemoryPolicy, API_VERSION};

pub const MAX_BODY_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }
    fn rejection(status: StatusCode, msg: String) -> Self {
        let code = if status == StatusCode::PAYLOAD_TOO_LARGE {
            "payload_too_large"
        } else {
            "invalid_request"
        };
        let status = if status.is_client_error() {
            status
        } else {
            StatusCode::BAD_REQUEST
        };
        Self::new(status, code, msg)
    }
    fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", msg)
    }
    fn unavailable(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", msg)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": { "code": self.code, "message": self.message } })),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

/// Rejects non-loopback Host headers (DNS rebinding) on every route.
async fn host_guard(req: Request, next: Next) -> Response {
    let ok = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(host_is_loopback)
        .unwrap_or(false);
    if !ok {
        return ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden_host",
            "Host header must be a loopback name",
        )
        .into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(
        "content-security-policy",
        HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'"),
    );
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    res
}

/// Bearer-token authentication for `/api/*`.
async fn require_token(State(st): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let presented = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim);
    match presented {
        Some(t) if token_eq(t, &st.token) => {
            let mut res = next.run(req).await;
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            res
        }
        _ => {
            tracing::warn!(path = %req.uri().path(), "rejected unauthenticated API request");
            let mut r = ApiError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or invalid bearer token",
            )
            .into_response();
            r.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            r
        }
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        .route("/system", get(system))
        .route("/memory", get(memory))
        .route("/pressure", get(pressure))
        .route("/tiers", get(tiers))
        .route("/compression", get(compression))
        .route("/compression/benchmark", post(run_benchmark))
        .route("/policy", get(get_policy).post(set_policy))
        .route("/health", get(health))
        .route("/platform-capabilities", get(capabilities))
        .route("/configuration", get(get_config).post(set_config))
        .route("/optimization/start", post(opt_start))
        .route("/optimization/stop", post(opt_stop))
        .route("/prediction", get(prediction))
        .route("/history", get(history))
        .route("/events", get(events))
        .route("/zram-plan", get(zram_plan))
        .fallback(|| async {
            ApiError::new(StatusCode::NOT_FOUND, "not_found", "unknown API endpoint")
        })
        .layer(middleware::from_fn_with_state(state.clone(), require_token))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES));

    let mut app = Router::new().nest(&format!("/api/{API_VERSION}"), api);
    let dash = state.config.read().unwrap().dashboard_dir.clone();
    if let Some(dir) = dash.filter(|d| d.join("index.html").exists()) {
        let index = dir.join("index.html");
        app = app.fallback_service(
            tower_http::services::ServeDir::new(dir)
                .fallback(tower_http::services::ServeFile::new(index)),
        );
    } else {
        app = app.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "V-RAM daemon. Dashboard not configured (set dashboard_dir). API at /api/v1.",
            )
        });
    }
    app.layer(middleware::from_fn(host_guard)).with_state(state)
}

fn no_data(e: impl std::fmt::Display) -> ApiError {
    ApiError::unavailable(e.to_string())
}

async fn system(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let eng = st.engine.lock().unwrap();
    let cfg = st.config.read().unwrap();
    let caps = eng.capabilities();
    Ok(Json(json!({
        "api_version": API_VERSION,
        "version": st.version,
        "platform": eng.platform(),
        "host": eng.host_info(),
        "privileged": caps.privileged,
        "uptime_s": eng.uptime_s(),
        "optimization_active": eng.optimization_active(),
        "optimization_scope": "advisory: evaluates policy and emits recommendations; applies no privileged system changes",
        "sample_interval_ms": cfg.sample_interval_ms,
        "effective_interval_ms": (cfg.sample_interval_ms as f64 * eng.sampling_multiplier()) as u64,
        "server_time_ms": now_ms(),
    })))
}

async fn memory(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let eng = st.engine.lock().unwrap();
    let l = eng.latest().ok_or_else(|| no_data("no sample yet"))?;
    Ok(Json(json!({
        "timestamp_ms": l.snapshot.timestamp_ms,
        "memory": l.snapshot.memory,
        "swap_devices": l.snapshot.swap_devices,
        "rates": l.rates,
        "vram_cpu_fraction": l.vram_cpu_fraction,
    })))
}

async fn pressure(State(st): State<Arc<AppState>>) -> ApiResult<vram_engine::PressureView> {
    st.engine
        .lock()
        .unwrap()
        .get_pressure()
        .map(Json)
        .map_err(no_data)
}

async fn tiers(State(st): State<Arc<AppState>>) -> ApiResult<vram_tiers::TierReport> {
    st.engine
        .lock()
        .unwrap()
        .get_tier_stats()
        .map(Json)
        .map_err(no_data)
}

async fn compression(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let devices = st
        .engine
        .lock()
        .unwrap()
        .latest()
        .map(|l| l.snapshot.compressed_devices.clone());
    Ok(Json(json!({
        "kernel_compressed_devices": devices,
        "userspace_engine": {
            "algorithms": ["lz4", "zstd"],
            "benchmark_running": st.benchmark_running.load(Ordering::SeqCst),
            "last_benchmark": *st.last_benchmark.lock().unwrap(),
        }
    })))
}

async fn run_benchmark(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    if st.benchmark_running.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "busy",
            "a benchmark is already running",
        ));
    }
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || run_suite(&BenchConfig::quick())).await;
    st.benchmark_running.store(false, Ordering::SeqCst);
    let report = res
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(ApiError::bad)?;
    if let Ok(s) = serde_json::to_string(&report) {
        let _ = st2.store.lock().unwrap().put_kv("last_benchmark", &s);
    }
    st2.event(
        "info",
        "benchmark",
        format!(
            "compression benchmark completed ({} results)",
            report.results.len()
        ),
    );
    *st2.last_benchmark.lock().unwrap() = Some(report.clone());
    Ok(Json(serde_json::to_value(report).unwrap()))
}

async fn get_policy(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let eng = st.engine.lock().unwrap();
    Ok(Json(json!({
        "policy": eng.get_memory_policy(),
        "optimization_active": eng.optimization_active(),
        "decision": eng.latest().map(|l| &l.decision),
    })))
}

async fn set_policy(
    State(st): State<Arc<AppState>>,
    body: Result<Json<MemoryPolicy>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<serde_json::Value> {
    let Json(p) = body.map_err(|e| ApiError::rejection(e.status(), e.body_text()))?;
    st.engine
        .lock()
        .unwrap()
        .set_memory_policy(p.clone())
        .map_err(|e| ApiError::bad(e.to_string()))?;
    st.config.write().unwrap().policy = p.clone();
    st.persist_config()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "persist_failed", e))?;
    st.event("info", "policy", format!("policy set to {:?}", p.mode));
    Ok(Json(json!({ "policy": p })))
}

async fn health(State(st): State<Arc<AppState>>) -> ApiResult<vram_engine::HealthStatus> {
    Ok(Json(st.engine.lock().unwrap().get_health_status()))
}

async fn capabilities(State(st): State<Arc<AppState>>) -> ApiResult<vram_types::CapabilityReport> {
    Ok(Json(st.engine.lock().unwrap().capabilities()))
}

#[derive(Serialize)]
struct PublicConfig {
    listen: String,
    sample_interval_ms: u64,
    retention_hours: u64,
    data_dir: String,
    dashboard_dir: Option<String>,
    optimization_on_start: bool,
}

async fn get_config(State(st): State<Arc<AppState>>) -> ApiResult<PublicConfig> {
    let c = st.config.read().unwrap();
    Ok(Json(PublicConfig {
        listen: c.listen.to_string(),
        sample_interval_ms: c.sample_interval_ms,
        retention_hours: c.retention_hours,
        data_dir: c.data_dir.display().to_string(),
        dashboard_dir: c.dashboard_dir.as_ref().map(|d| d.display().to_string()),
        optimization_on_start: c.optimization_on_start,
    }))
}

async fn set_config(
    State(st): State<Arc<AppState>>,
    body: Result<Json<ConfigUpdate>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<serde_json::Value> {
    let Json(u) = body.map_err(|e| ApiError::rejection(e.status(), e.body_text()))?;
    let new = u
        .apply(&st.config.read().unwrap())
        .map_err(|e| ApiError::bad(e.to_string()))?;
    *st.config.write().unwrap() = new;
    st.persist_config()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "persist_failed", e))?;
    st.event("info", "configuration", "configuration updated");
    Ok(Json(json!({ "updated": u })))
}

async fn opt_start(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    st.engine.lock().unwrap().set_optimization_active(true);
    st.event("info", "optimization", "optimization (advisory) started");
    Ok(Json(json!({ "optimization_active": true })))
}

async fn opt_stop(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    st.engine.lock().unwrap().set_optimization_active(false);
    st.event("info", "optimization", "optimization stopped");
    Ok(Json(json!({ "optimization_active": false })))
}

async fn prediction(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let eng = st.engine.lock().unwrap();
    let l = eng.latest().ok_or_else(|| no_data("no sample yet"))?;
    Ok(Json(json!({
        "kind": "estimated",
        "method": "EMA-anchored least-squares trend over a sliding window; scored against a naive last-value baseline",
        "signal": "used_fraction = 1 - MemAvailable/MemTotal",
        "forecast": l.forecast,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    seconds: Option<u64>,
    points: Option<usize>,
}

async fn history(
    State(st): State<Arc<AppState>>,
    q: Result<Query<HistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<serde_json::Value> {
    let Query(q) = q.map_err(|e| ApiError::rejection(e.status(), e.body_text()))?;
    let seconds = q.seconds.unwrap_or(3600).clamp(10, 90 * 86_400);
    let points = q.points.unwrap_or(300).clamp(10, 5000);
    let since = now_ms() - seconds as i64 * 1000;
    let rows = st
        .store
        .lock()
        .unwrap()
        .history(since, points)
        .map_err(|e| ApiError::unavailable(e.to_string()))?;
    Ok(Json(json!({ "seconds": seconds, "samples": rows })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsQuery {
    limit: Option<usize>,
}

async fn events(
    State(st): State<Arc<AppState>>,
    q: Result<Query<EventsQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<serde_json::Value> {
    let Query(q) = q.map_err(|e| ApiError::rejection(e.status(), e.body_text()))?;
    let ev = st
        .store
        .lock()
        .unwrap()
        .recent_events(q.limit.unwrap_or(100).clamp(1, 1000))
        .map_err(|e| ApiError::unavailable(e.to_string()))?;
    Ok(Json(json!({ "events": ev })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct PlanQuery {
    fraction: Option<f64>,
    algorithm: Option<String>,
}

#[cfg(target_os = "linux")]
async fn zram_plan(
    State(st): State<Arc<AppState>>,
    q: Result<Query<PlanQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<serde_json::Value> {
    let Query(q) = q.map_err(|e| ApiError::rejection(e.status(), e.body_text()))?;
    let eng = st.engine.lock().unwrap();
    let l = eng.latest().ok_or_else(|| no_data("no sample yet"))?;
    let fraction = q
        .fraction
        .unwrap_or(eng.get_memory_policy().budgets.max_compressed_fraction);
    let algorithm = q.algorithm.unwrap_or_else(|| "zstd".into());
    let empty = vec![];
    let plan = vram_platform_linux::zram_plan::plan(
        l.snapshot.memory.total_physical.get(),
        fraction,
        &algorithm,
        l.snapshot.compressed_devices.observed().unwrap_or(&empty),
        l.snapshot
            .swap_devices
            .observed()
            .map(|v| v.as_slice())
            .unwrap_or(&[]),
    )
    .map_err(|e| ApiError::new(StatusCode::CONFLICT, "plan_refused", e.to_string()))?;
    Ok(Json(
        json!({ "executed": false, "note": "V-RAM never executes this plan. Review and run manually as root, in a VM first.", "plan": plan }),
    ))
}

#[cfg(not(target_os = "linux"))]
async fn zram_plan(_: State<Arc<AppState>>, _: Query<PlanQuery>) -> ApiResult<serde_json::Value> {
    Err(ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "unsupported",
        "zram is Linux-only",
    ))
}
