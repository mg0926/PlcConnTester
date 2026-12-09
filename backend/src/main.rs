mod catalog;
mod config;
mod engine;
mod plc;
mod service;
mod store;

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use catalog::{build_plc_catalog, find_candidate, ProtocolCandidate, VendorEntry};
use config::{validate_tcp, validate_timeout, ConfigError, LoadConfigResult, PlcTestConfig};
use engine::{ControlError, Engine, Snapshot};
use plc::{modbus::modbus_tcp_write_register, Driver, PlcReadResult};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use store::{load_config_with_recovery, save_config_atomic};
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

type ApiError = (StatusCode, Json<ErrorBody>);
type Payload<T> = Result<Json<T>, JsonRejection>;

fn error(status: StatusCode, cause: impl std::fmt::Display) -> ApiError {
    (
        status,
        Json(ErrorBody {
            error: cause.to_string(),
        }),
    )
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
    body: Payload<WriteRegisterRequest>,
) -> Result<Json<PlcReadResult>, ApiError> {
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
    State(engine): State<Engine>,
    Path(id): Path<String>,
    body: Payload<PlcTestConfig>,
) -> Result<Json<Snapshot>, ApiError> {
    let cfg = input(body)?.normalized().map_err(config_error)?;
    engine.start(id, cfg).await.map(Json).map_err(control_error)
}

async fn stop_poll(
    State(engine): State<Engine>,
    Path(id): Path<String>,
) -> Result<Json<Snapshot>, ApiError> {
    engine.stop(&id).await.map(Json).map_err(control_error)
}

async fn poll_status(State(engine): State<Engine>) -> Json<Vec<Snapshot>> {
    Json(engine.list().await)
}

fn build_router(engine: Engine) -> Router {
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
        .with_state(engine);

    let static_dir = PathBuf::from("frontend/dist");
    if static_dir.exists() {
        api.fallback_service(ServeDir::new(static_dir)).layer(cors)
    } else {
        api.layer(cors)
    }
}

async fn serve(
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    on_ready: impl FnOnce(),
) -> std::io::Result<()> {
    let bind_addr =
        std::env::var("PLC_TESTER_BIND").unwrap_or_else(|_| "127.0.0.1:3001".to_string());
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("PlcConnTester Rust 백엔드 시작: http://{bind_addr}");

    let engine = Engine::default();
    let (closing, closed) = tokio::sync::oneshot::channel::<()>();
    let server = std::future::IntoFuture::into_future(
        axum::serve(listener, build_router(engine.clone())).with_graceful_shutdown(async {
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
