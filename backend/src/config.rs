use crate::catalog::{find_candidate, resolve_legacy};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReadFunction {
    Coils,
    HoldingRegisters,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlcTestConfig {
    #[serde(default = "v1")]
    pub schema_version: u32,
    pub name: String,
    pub vendor: String,
    pub series: String,
    // Input only: v1 selected a single CPU-or-module label.
    #[serde(default, skip_serializing)]
    pub cpu_or_module: Option<String>,
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub module: String,
    pub interface: String,
    pub protocol: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub serial_port: String,
    #[serde(default)]
    pub baudrate: u32,
    #[serde(default = "default_unit_id")]
    pub unit_id: u8,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    #[serde(default = "default_seed")]
    pub seed: u32,
    #[serde(default = "default_read_function")]
    pub read_function: ReadFunction,
    pub address: u16,
    pub count: u16,
}

fn v1() -> u32 {
    1
}
fn default_unit_id() -> u8 {
    1
}
fn default_timeout_ms() -> u64 {
    2000
}
fn default_poll_interval_ms() -> u64 {
    100
}
fn default_seed() -> u32 {
    1
}
fn default_read_function() -> ReadFunction {
    ReadFunction::HoldingRegisters
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadConfigResult {
    pub config: PlcTestConfig,
    pub recovered_from_backup: bool,
    pub recovery_reason: Option<String>,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("설정 검증 실패: {0}")]
    Validation(String),
    #[error("지원하지 않는 설정 스키마 버전입니다: {0}")]
    UnsupportedVersion(u32),
    #[error("다른 요청이 이 설정 파일을 저장 또는 복구하고 있습니다.")]
    Busy,
    #[error("파일 입출력 오류: {0}")]
    Io(#[from] std::io::Error),
    #[error("설정 파싱 오류 (원본: {primary}, 백업: {backup})")]
    ParseWithBackupFailure { primary: String, backup: String },
    #[error("설정 파싱 오류: {0}")]
    Parse(String),
}

fn invalid(message: &str) -> ConfigError {
    ConfigError::Validation(message.into())
}

pub fn validate_tcp(host: &str, port: u16) -> Result<(), ConfigError> {
    host.parse::<IpAddr>()
        .map_err(|_| invalid("유효한 IPv4 또는 IPv6 주소를 입력하세요."))?;
    if port == 0 {
        return Err(invalid("포트 번호는 1~65535 범위여야 합니다."));
    }
    Ok(())
}

pub fn validate_timeout(ms: u64) -> Result<(), ConfigError> {
    if !(1..=60_000).contains(&ms) {
        return Err(invalid("타임아웃은 1~60000ms 범위여야 합니다."));
    }
    Ok(())
}

impl PlcTestConfig {
    pub fn normalized(&self) -> Result<Self, ConfigError> {
        let mut cfg = self.clone();
        let serial = matches!(cfg.interface.as_str(), "Serial" | "RS-232");
        match cfg.schema_version {
            1 => {
                let legacy = cfg
                    .cpu_or_module
                    .take()
                    .ok_or_else(|| invalid("v1 CPU/통신 모듈이 없습니다."))?;
                let (vendor, cpu, module) = resolve_legacy(
                    &cfg.vendor,
                    &cfg.series,
                    &legacy,
                    &cfg.interface,
                    &cfg.protocol,
                )
                .ok_or_else(|| invalid("카탈로그에 없는 v1 장비·프로토콜 조합입니다."))?;
                cfg.vendor = vendor.into();
                cfg.cpu = cpu.into();
                cfg.module = module.into();
                cfg.schema_version = 2;
                // No serial driver in stage 1; v1 had no serial connection fields.
                if serial && cfg.serial_port.is_empty() {
                    cfg.serial_port = "COM1".into();
                }
                if serial && cfg.baudrate == 0 {
                    cfg.baudrate = 9600;
                }
            }
            2 => {
                if cfg.cpu_or_module.is_some() {
                    return Err(invalid("v2에서는 CPU와 모듈을 따로 지정하세요."));
                }
                find_candidate(
                    &cfg.vendor,
                    &cfg.series,
                    &cfg.cpu,
                    &cfg.module,
                    &cfg.interface,
                    &cfg.protocol,
                )
                .ok_or_else(|| {
                    invalid("카탈로그에 없는 제조사·시리즈·CPU·모듈·프로토콜 조합입니다.")
                })?;
            }
            other => return Err(ConfigError::UnsupportedVersion(other)),
        }
        if cfg.name.trim().is_empty() {
            return Err(invalid("프로필 이름을 입력하세요."));
        }
        if cfg.interface == "Ethernet" {
            validate_tcp(&cfg.host, cfg.port)?;
        }
        if serial {
            let port = cfg.serial_port.to_ascii_uppercase();
            if !port.strip_prefix("COM").is_some_and(|n| {
                !n.starts_with('0')
                    && n.bytes().all(|b| b.is_ascii_digit())
                    && n.parse::<u32>().is_ok()
            }) {
                return Err(invalid(
                    "시리얼 포트는 COM1, COM10과 같은 형식이어야 합니다.",
                ));
            }
            cfg.serial_port = port;
            if cfg.baudrate == 0 {
                return Err(invalid("Baudrate는 양의 정수여야 합니다."));
            }
            if cfg.protocol.starts_with("Modbus ") && !(1..=247).contains(&cfg.unit_id) {
                return Err(invalid(
                    "시리얼 Modbus 읽기의 Unit ID는 1~247 범위여야 합니다.",
                ));
            }
        }
        validate_timeout(cfg.timeout_ms)?;
        if !(10..=60_000).contains(&cfg.poll_interval_ms) {
            return Err(invalid("폴링 주기는 10~60000ms 범위여야 합니다."));
        }
        if !(1..=125).contains(&cfg.count) {
            return Err(invalid("읽기 개수는 1~125 범위여야 합니다."));
        }
        if cfg.address.checked_add(cfg.count - 1).is_none() {
            return Err(invalid("읽기 마지막 주소가 65535를 초과합니다."));
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests;
