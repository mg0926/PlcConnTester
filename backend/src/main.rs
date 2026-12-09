mod catalog;
mod config;
mod engine;
mod lease;
mod plc;
mod service;
mod store;
mod stream;

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State, WebSocketUpgrade},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::map_response,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use catalog::{build_plc_catalog, find_candidate, ProtocolCandidate, VendorEntry};
use config::{validate_tcp, validate_timeout, ConfigError, LoadConfigResult, PlcTestConfig};
use engine::{ControlError, Engine, Snapshot};
use lease::{
    AcquireRequest, LeaseError, LeaseGrant, LeaseManager, LeaseStatus, ReleaseRequest,
    RenewRequest, TakeoverGrant, TakeoverRequest,
};
use plc::{modbus::modbus_tcp_write_register, Driver, PlcReadResult};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use store::{load_config_with_recovery, save_config_atomic};
use stream::{is_valid_hz, serve_ws, validate_queue_cap, StreamHub, StreamHubStats, DEFAULT_HZ};
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;

#[derive(Clone, Default)]
struct AppState {
    engine: Engine,
    lease: LeaseManager,
    stream: StreamHub,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Serialize)]
struct LeaseErrorBody {
    error: String,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    holder: Option<LeaseStatus>,
}

type ApiError = Response;
type Payload<T> = Result<Json<T>, JsonRejection>;

fn error(status: StatusCode, cause: impl std::fmt::Display) -> ApiError {
    (
        status,
        Json(ErrorBody {
            error: cause.to_string(),
        }),
    )
        .into_response()
}

fn lease_error(e: LeaseError) -> ApiError {
    let message = e.to_string();
    let (status, code, holder) = match e {
        LeaseError::InvalidInput(_) => (StatusCode::BAD_REQUEST, "invalid_input", None),
        LeaseError::Locked { holder } => (StatusCode::LOCKED, "lease_locked", Some(*holder)),
        LeaseError::Required { expired, holder } => (
            StatusCode::FORBIDDEN,
            if expired {
                "lease_expired"
            } else {
                "lease_required"
            },
            Some(*holder),
        ),
        LeaseError::Forbidden { holder, .. } => {
            (StatusCode::FORBIDDEN, "lease_forbidden", Some(*holder))
        }
    };
    (
        status,
        Json(LeaseErrorBody {
            error: message,
            code,
            holder,
        }),
    )
        .into_response()
}

fn input<T>(body: Payload<T>) -> Result<T, ApiError> {
    body.map(|Json(value)| value)
        .map_err(|e| error(e.status(), e.body_text()))
}

fn config_error(e: ConfigError) -> ApiError {
    let status = match &e {
        ConfigError::Busy => StatusCode::CONFLICT,
        ConfigError::Io(err) if err.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        ConfigError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    error(status, e)
}

fn require_lease(
    lease: &LeaseManager,
    headers: &HeaderMap,
    action: &str,
) -> Result<String, ApiError> {
    let token = headers
        .get("x-lease-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let actor = headers
        .get("x-client-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    lease.verify_control(token, actor, action).map_err(lease_error)
}

#[derive(Deserialize)]
struct Selection {
    vendor: String,
    series: String,
    cpu: String,
    module: String,
    interface: String,
    protocol: String,
}

#[derive(Deserialize)]
struct LoadConfigRequest {
    path: String,
}

#[derive(Deserialize)]
struct SaveConfigRequest {
    path: String,
    config: PlcTestConfig,
}

#[derive(Serialize)]
struct SaveConfigResponse {
    saved_path: String,
}

#[derive(Deserialize)]
struct WriteRegisterRequest {
    host: String,
    port: u16,
    unit_id: u8,
    timeout_ms: u64,
    address: u16,
    value: u16,
}

#[derive(Deserialize)]
struct StreamQuery {
    hz: Option<u16>,
    queue_cap: Option<usize>,
    client_id: Option<String>,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "plc-conn-tester-backend",
    })
}

async fn get_catalog() -> Json<Vec<VendorEntry>> {
    Json(build_plc_catalog())
}

async fn validate_selection(body: Payload<Selection>) -> Result<Json<ProtocolCandidate>, ApiError> {
    let s = input(body)?;
    find_candidate(
        &s.vendor,
        &s.series,
        &s.cpu,
        &s.module,
        &s.interface,
        &s.protocol,
    )
    .map(Json)
    .ok_or_else(|| {
        error(
            StatusCode::BAD_REQUEST,
            "카탈로그에 없는 장비·프로토콜 조합입니다.",
        )
    })
}

async fn validate_config(body: Payload<PlcTestConfig>) -> Result<Json<PlcTestConfig>, ApiError> {
    input(body)?.normalized().map(Json).map_err(config_error)
}

// Keep synchronous file locks, fsync and directory operations off Tokio's I/O workers.
async fn disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ConfigError> + Send + 'static,
) -> Result<Json<T>, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e))?
        .map(Json)
        .map_err(config_error)
}

async fn handle_load_config(
    body: Payload<LoadConfigRequest>,
) -> Result<Json<LoadConfigResult>, ApiError> {
    let req = input(body)?;
    disk(move || load_config_with_recovery(req.path.as_ref())).await
}

async fn handle_save_config(
    body: Payload<SaveConfigRequest>,
) -> Result<Json<SaveConfigResponse>, ApiError> {
    let req = input(body)?;
    disk(move || {
        save_config_atomic(req.path.as_ref(), &req.config)?;
        Ok(SaveConfigResponse {
            saved_path: req.path,
        })
    })
    .await
}

async fn handle_test_read(body: Payload<PlcTestConfig>) -> Result<Json<PlcReadResult>, ApiError> {
    let cfg = input(body)?.normalized().map_err(config_error)?;
    let mut driver = Driver::new(&cfg).map_err(|e| error(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(driver.read(&cfg).await))
}

async fn handle_test_write(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Payload<WriteRegisterRequest>,
) -> Result<Json<PlcReadResult>, ApiError> {
    let _holder = require_lease(&state.lease, &headers, "plc/test-write")?;
    let req = input(body)?;
    validate_tcp(&req.host, req.port).map_err(config_error)?;
    validate_timeout(req.timeout_ms).map_err(config_error)?;
    let result = modbus_tcp_write_register(
        &req.host,
        req.port,
        req.unit_id,
        req.timeout_ms,
        req.address,
        req.value,
    )
    .await;
    Ok(Json(result))
}

fn control_error(e: ControlError) -> ApiError {
    let status = match e {
        ControlError::InvalidId | ControlError::Unsupported(_) => StatusCode::BAD_REQUEST,
        ControlError::Unknown => StatusCode::NOT_FOUND,
        ControlError::Conflict => StatusCode::CONFLICT,
        ControlError::Closing => StatusCode::SERVICE_UNAVAILABLE,
    };
    error(status, e)
}

async fn start_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Payload<PlcTestConfig>,
) -> Result<Json<Snapshot>, ApiError> {
    let _holder = require_lease(&state.lease, &headers, &format!("poll/{id}/start"))?;
    let cfg = input(body)?.normalized().map_err(config_error)?;
    state
        .engine
        .start(id, cfg)
        .await
        .map(Json)
        .map_err(control_error)
}

async fn stop_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Snapshot>, ApiError> {
    let _holder = require_lease(&state.lease, &headers, &format!("poll/{id}/stop"))?;
    state
        .engine
        .stop(&id)
        .await
        .map(Json)
        .map_err(control_error)
}

async fn reset_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Snapshot>, ApiError> {
    let _holder = require_lease(&state.lease, &headers, &format!("poll/{id}/reset"))?;
    state
        .engine
        .reset(&id)
        .await
        .map(Json)
        .map_err(control_error)
}

async fn poll_status(State(state): State<AppState>) -> Json<Vec<Snapshot>> {
    Json(state.engine.list().await)
}

async fn get_lease(State(state): State<AppState>) -> Json<LeaseStatus> {
    Json(state.lease.status())
}

async fn acquire_lease(
    State(state): State<AppState>,
    body: Payload<AcquireRequest>,
) -> Result<Json<LeaseGrant>, ApiError> {
    let req = input(body)?;
    state.lease.acquire(req).map(Json).map_err(lease_error)
}

async fn renew_lease(
    State(state): State<AppState>,
    body: Payload<RenewRequest>,
) -> Result<Json<LeaseGrant>, ApiError> {
    let req = input(body)?;
    state.lease.renew(req).map(Json).map_err(lease_error)
}

async fn release_lease(
    State(state): State<AppState>,
    body: Payload<ReleaseRequest>,
) -> Result<Json<LeaseStatus>, ApiError> {
    let req = input(body)?;
    state.lease.release(req).map(Json).map_err(lease_error)
}

async fn takeover_lease(
    State(state): State<AppState>,
    body: Payload<TakeoverRequest>,
) -> Result<Json<TakeoverGrant>, ApiError> {
    let req = input(body)?;
    state.lease.takeover(req).map(Json).map_err(lease_error)
}

async fn stream_stats(State(state): State<AppState>) -> Json<StreamHubStats> {
    Json(state.stream.stats())
}

async fn ws_stream(
    State(state): State<AppState>,
    Query(query): Query<StreamQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let hz = query.hz.unwrap_or(DEFAULT_HZ);
    if !is_valid_hz(hz) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "지원하는 스트리밍 주사율은 10, 30, 60 Hz입니다.",
        ));
    }
    let queue_cap =
        validate_queue_cap(query.queue_cap).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let client_id = query
        .client_id
        .filter(|s| !s.trim().is_empty() && s.len() <= 64)
        .unwrap_or_else(|| "ws-client".into());

    Ok(ws.on_upgrade(move |socket| {
        serve_ws(
            socket,
            state.engine,
            state.lease,
            state.stream,
            hz,
            queue_cap,
            client_id,
        )
    }))
}

async fn no_cache_headers(mut response: Response) -> Response {
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, no-cache, must-revalidate"),
        );
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        headers.insert(header::EXPIRES, HeaderValue::from_static("0"));
    }
    response
}

fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/catalog", get(get_catalog))
        .route("/api/catalog/validate", post(validate_selection))
        .route("/api/config/validate", post(validate_config))
        .route("/api/config/load", post(handle_load_config))
        .route("/api/config/save", post(handle_save_config))
        .route("/api/plc/test-read", post(handle_test_read))
        .route("/api/plc/test-write", post(handle_test_write))
        .route("/api/poll", get(poll_status))
        .route("/api/poll/{id}/start", post(start_poll))
        .route("/api/poll/{id}/stop", post(stop_poll))
        .route("/api/poll/{id}/reset", post(reset_poll))
        .route("/api/lease", get(get_lease))
        .route("/api/lease/acquire", post(acquire_lease))
        .route("/api/lease/renew", post(renew_lease))
        .route("/api/lease/release", post(release_lease))
        .route("/api/lease/takeover", post(takeover_lease))
        .route("/api/ws/stream", get(ws_stream))
        .route("/api/stream/stats", get(stream_stats))
        .with_state(state);

    let static_dir = PathBuf::from("frontend/dist");
    let router = if static_dir.exists() {
        api.fallback_service(ServeDir::new(static_dir))
    } else {
        api
    };
    router.layer(map_response(no_cache_headers)).layer(cors)
}

async fn serve(
    bind_override: Option<String>,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    on_ready: impl FnOnce(),
) -> std::io::Result<()> {
    let bind_addr = bind_override
        .or_else(|| std::env::var("PLC_TESTER_BIND").ok())
        .unwrap_or_else(|| "127.0.0.1:3001".to_string());
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("PlcConnTester Rust 백엔드 시작: http://{bind_addr}");

    let state = AppState::default();
    let engine = state.engine.clone();
    let (closing, closed) = tokio::sync::oneshot::channel::<()>();
    let server = std::future::IntoFuture::into_future(
        axum::serve(listener, build_router(state)).with_graceful_shutdown(async {
            let _ = closed.await;
        }),
    );
    tokio::pin!(server);
    on_ready();
    tokio::select! {
        result = &mut server => {
            engine.shutdown().await;
            result
        },
        () = shutdown => {
            let _ = closing.send(());
            engine.shutdown().await;
            // Idle HTTP clients must not hold SCM in StopPending indefinitely.
            match tokio::time::timeout(std::time::Duration::from_secs(3), server).await {
                Ok(result) => result,
                Err(_) => { tracing::warn!("HTTP 연결 정리 기한 만료"); Ok(()) }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    service::entry()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    #[tokio::test]
    async fn no_cache_headers_applied_to_normal_responses_and_skipped_for_ws_upgrade() {
        let normal = no_cache_headers(Response::new(Body::empty())).await;
        assert_eq!(
            normal
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store, no-cache, must-revalidate")
        );
        assert_eq!(
            normal
                .headers()
                .get(header::PRAGMA)
                .and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );
        assert_eq!(
            normal
                .headers()
                .get(header::EXPIRES)
                .and_then(|v| v.to_str().ok()),
            Some("0")
        );

        let mut ws_resp = Response::new(Body::empty());
        *ws_resp.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        let ws_resp = no_cache_headers(ws_resp).await;
        assert!(ws_resp.headers().get(header::CACHE_CONTROL).is_none());
    }
}
