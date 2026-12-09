mod catalog;
mod config;
mod plc;
mod store;

use axum::{
    extract::rejection::JsonRejection,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use catalog::{build_plc_catalog, find_candidate, ProtocolCandidate, VendorEntry};
use config::{validate_tcp, validate_timeout, ConfigError, LoadConfigResult, PlcTestConfig};
use plc::{
    modbus::{modbus_tcp_read, modbus_tcp_write_register},
    PlcReadResult,
};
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
    if cfg.interface != "Ethernet" || cfg.protocol != "Modbus TCP" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: "현재 읽기 드라이버는 Ethernet / Modbus TCP만 지원합니다.".into(),
            }),
        ));
    }

    let result = modbus_tcp_read(
        &cfg.host,
        cfg.port,
        cfg.unit_id,
        cfg.timeout_ms,
        &cfg.read_function,
        cfg.address,
        cfg.count,
    )
    .await;

    Ok(Json(result))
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

fn build_router() -> Router {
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
        .route("/api/plc/test-write", post(handle_test_write));

    let static_dir = PathBuf::from("frontend/dist");
    if static_dir.exists() {
        api.fallback_service(ServeDir::new(static_dir)).layer(cors)
    } else {
        api.layer(cors)
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let bind_addr =
        std::env::var("PLC_TESTER_BIND").unwrap_or_else(|_| "127.0.0.1:3001".to_string());
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("PlcConnTester Rust 백엔드 시작: http://{bind_addr}");

    axum::serve(listener, build_router()).await?;
    Ok(())
}
