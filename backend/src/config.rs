use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReadFunction {
    Coils,
    HoldingRegisters,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlcTestConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub name: String,
    pub vendor: String,
    pub series: String,
    pub cpu_or_module: String,
    pub interface: String,
    pub protocol: String,
    pub host: String,
    pub port: u16,
    #[serde(default = "default_unit_id")]
    pub unit_id: u8,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_read_function")]
    pub read_function: ReadFunction,
    pub address: u16,
    pub count: u16,
}

fn default_schema_version() -> u32 {
    1
}

fn default_unit_id() -> u8 {
    1
}

fn default_timeout_ms() -> u64 {
    2000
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
    #[error("파일 입출력 오류: {0}")]
    Io(#[from] std::io::Error),
    #[error("설정 파싱 오류 (원본: {primary}, 백업: {backup})")]
    ParseWithBackupFailure { primary: String, backup: String },
    #[error("설정 파싱 오류: {0}")]
    Parse(String),
}

impl PlcTestConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.host.trim().is_empty() {
            return Err(ConfigError::Validation("호스트(IP)는 비어 있을 수 없습니다.".into()));
        }
        if self.port == 0 {
            return Err(ConfigError::Validation("포트 번호는 1~65535 범위여야 합니다.".into()));
        }
        if self.timeout_ms == 0 || self.timeout_ms > 60_000 {
            return Err(ConfigError::Validation(
                "타임아웃은 1~60000ms 범위여야 합니다.".into(),
            ));
        }
        if self.count == 0 || self.count > 125 {
            return Err(ConfigError::Validation(
                "읽기 개수는 1~125 범위여야 합니다.".into(),
            ));
        }
        Ok(())
    }
}

fn is_toml_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
}

fn backup_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

fn parse_config_str(raw: &str, path: &Path) -> Result<PlcTestConfig, String> {
    let cfg: PlcTestConfig = if is_toml_path(path) {
        toml::from_str(raw).map_err(|e| e.to_string())?
    } else {
        serde_json::from_str(raw).map_err(|e| e.to_string())?
    };
    cfg.validate().map_err(|e| e.to_string())?;
    Ok(cfg)
}

/// 설정 검증 후 동일 볼륨의 임시 파일에 쓰고 `sync_all` 뒤 원자적으로 교체한다.
/// 기존 파일이 있으면 `.bak` 백업을 갱신한다.
pub fn save_config_atomic(path: &Path, config: &PlcTestConfig) -> Result<(), ConfigError> {
    config.validate()?;

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let serialized = if is_toml_path(path) {
        toml::to_string_pretty(config)
            .map_err(|e| ConfigError::Parse(format!("TOML 직렬화 실패: {e}")))?
    } else {
        serde_json::to_string_pretty(config)
            .map_err(|e| ConfigError::Parse(format!("JSON 직렬화 실패: {e}")))?
    };

    let tmp_path = temp_path_for(path);
    let bak_path = backup_path_for(path);

    {
        let mut tmp_file = File::create(&tmp_path)?;
        tmp_file.write_all(serialized.as_bytes())?;
        tmp_file.sync_all()?;
    }

    // 기존 유효 파일이 존재하면 .bak으로 백업
    if path.exists() {
        fs::copy(path, &bak_path)?;
        // Windows에서 대상 파일이 이미 존재할 때 rename 실패를 방지하기 위해
        // 백업 완료 후 원본을 제거하고 임시 파일을 rename 한다.
        fs::remove_file(path)?;
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        // 교체 실패 시 백업이 있다면 원본 복구 시도
        if bak_path.exists() && !path.exists() {
            let _ = fs::copy(&bak_path, path);
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(ConfigError::Io(err));
    }

    Ok(())
}

/// JSON/TOML 설정 파일을 불러온다. 본문이 손상되었고 `.bak`가 유효하면 자동 복구한다.
pub fn load_config_with_recovery(path: &Path) -> Result<LoadConfigResult, ConfigError> {
    let bak_path = backup_path_for(path);

    match fs::read_to_string(path) {
        Ok(raw) => match parse_config_str(&raw, path) {
            Ok(config) => Ok(LoadConfigResult {
                config,
                recovered_from_backup: false,
                recovery_reason: None,
            }),
            Err(primary_err) => {
                if bak_path.exists() {
                    let bak_raw = fs::read_to_string(&bak_path)?;
                    match parse_config_str(&bak_raw, path) {
                        Ok(config) => Ok(LoadConfigResult {
                            config,
                            recovered_from_backup: true,
                            recovery_reason: Some(format!(
                                "원본 설정 손상으로 .bak에서 복구됨: {primary_err}"
                            )),
                        }),
                        Err(bak_err) => Err(ConfigError::ParseWithBackupFailure {
                            primary: primary_err,
                            backup: bak_err,
                        }),
                    }
                } else {
                    Err(ConfigError::Parse(primary_err))
                }
            }
        },
        Err(io_err) => {
            if bak_path.exists() {
                let bak_raw = fs::read_to_string(&bak_path)?;
                match parse_config_str(&bak_raw, path) {
                    Ok(config) => Ok(LoadConfigResult {
                        config,
                        recovered_from_backup: true,
                        recovery_reason: Some(format!(
                            "원본 파일 읽기 실패로 .bak에서 복구됨: {io_err}"
                        )),
                    }),
                    Err(bak_err) => Err(ConfigError::ParseWithBackupFailure {
                        primary: io_err.to_string(),
                        backup: bak_err,
                    }),
                }
            } else {
                Err(ConfigError::Io(io_err))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_config() -> PlcTestConfig {
        PlcTestConfig {
            schema_version: 1,
            name: "테스트 PLC".into(),
            vendor: "Simulator".into(),
            series: "Mock Modbus TCP Server".into(),
            cpu_or_module: "mock_plc_server.py".into(),
            interface: "Ethernet".into(),
            protocol: "Modbus TCP".into(),
            host: "127.0.0.1".into(),
            port: 5020,
            unit_id: 1,
            timeout_ms: 2000,
            read_function: ReadFunction::HoldingRegisters,
            address: 0,
            count: 5,
        }
    }

    fn temp_file(ext: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("plc_conn_tester_cfg_{nanos}.{ext}"))
    }

    #[test]
    fn save_and_load_json_and_toml() {
        let cfg = sample_config();
        for ext in ["json", "toml"] {
            let p = temp_file(ext);
            save_config_atomic(&p, &cfg).unwrap();
            let loaded = load_config_with_recovery(&p).unwrap();
            assert!(!loaded.recovered_from_backup);
            assert_eq!(loaded.config, cfg);
            let _ = fs::remove_file(&p);
            let _ = fs::remove_file(backup_path_for(&p));
        }
    }

    #[test]
    fn corrupted_primary_recovers_from_bak() {
        let mut cfg_a = sample_config();
        cfg_a.name = "설정 A".into();
        let mut cfg_b = sample_config();
        cfg_b.name = "설정 B".into();

        let p = temp_file("json");
        save_config_atomic(&p, &cfg_a).unwrap();
        save_config_atomic(&p, &cfg_b).unwrap();

        // 본문 파일 강제 손상
        fs::write(&p, "{ corrupted json !!!").unwrap();

        let loaded = load_config_with_recovery(&p).unwrap();
        assert!(loaded.recovered_from_backup);
        assert_eq!(loaded.config.name, "설정 A");

        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(backup_path_for(&p));
    }

    #[test]
    fn invalid_config_is_rejected() {
        let mut bad = sample_config();
        bad.port = 0;
        let p = temp_file("json");
        assert!(save_config_atomic(&p, &bad).is_err());
    }
}
