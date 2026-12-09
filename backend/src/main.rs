mod catalog;
mod config;
mod plc;

use axum::{
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use catalog::{build_plc_catalog, VendorEntry};
use config::{load_config_with_recovery, save_config_atomic, LoadConfigResult, PlcTestConfig};
use plc::{
    modbus::{modbus_tcp_read, modbus_tcp_write_register},
    PlcReadResult,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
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

async fn handle_load_config(
    Json(req): Json<LoadConfigRequest>,
) -> Result<Json<LoadConfigResult>, (StatusCode, Json<ErrorBody>)> {
    let path = PathBuf::from(&req.path);
    load_config_with_recovery(&path).map(Json).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: e.to_string(),
            }),
        )
    })
}

async fn handle_save_config(
    Json(req): Json<SaveConfigRequest>,
) -> Result<Json<SaveConfigResponse>, (StatusCode, Json<ErrorBody>)> {
    let path = PathBuf::from(&req.path);
    save_config_atomic(&path, &req.config)
        .map(|()| {
            Json(SaveConfigResponse {
                saved_path: req.path,
            })
        })
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(ErrorBody {
                    error: e.to_string(),
                }),
            )
        })
}

async fn handle_test_read(
    Json(cfg): Json<PlcTestConfig>,
) -> Result<Json<PlcReadResult>, (StatusCode, Json<ErrorBody>)> {
    if let Err(e) = cfg.validate() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: e.to_string(),
            }),
        ));
    }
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

async fn handle_test_write(Json(req): Json<WriteRegisterRequest>) -> Json<PlcReadResult> {
    let result = modbus_tcp_write_register(
        &req.host,
        req.port,
        req.unit_id,
        req.timeout_ms,
        req.address,
        req.value,
    )
    .await;
    Json(result)
}

fn build_router() -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/catalog", get(get_catalog))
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
