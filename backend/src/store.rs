use crate::config::{ConfigError, LoadConfigResult, PlcTestConfig};
use serde::{de::DeserializeOwned, Deserialize};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
enum Format {
    Json,
    Toml,
}

impl Format {
    fn for_path(path: &Path) -> Result<Self, ConfigError> {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("json") => Ok(Self::Json),
            Some(ext) if ext.eq_ignore_ascii_case("toml") => Ok(Self::Toml),
            _ => Err(ConfigError::Validation(
                "설정 파일 확장자는 .json 또는 .toml이어야 합니다.".into(),
            )),
        }
    }

    fn serialize(self, config: &PlcTestConfig) -> Result<String, ConfigError> {
        match self {
            Self::Json => serde_json::to_string_pretty(config)
                .map_err(|e| ConfigError::Parse(format!("JSON 직렬화 실패: {e}"))),
            Self::Toml => toml::to_string_pretty(config)
                .map_err(|e| ConfigError::Parse(format!("TOML 직렬화 실패: {e}"))),
        }
    }

    // Keep the original validated bytes for backup/restoration (including TOML comments).
    fn read(self, path: &Path) -> Result<(PlcTestConfig, Vec<u8>), ConfigError> {
        let bytes = fs::read(path)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| ConfigError::Parse(e.to_string()))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let config: PlcTestConfig = self.decode(text).map_err(|e| {
            // A newer application's valid file is not corruption. Even if its fields
            // have changed, opening it must never roll it back to an older .bak.
            #[derive(Deserialize)]
            struct Header {
                schema_version: u32,
            }
            match self.decode::<Header>(text) {
                Ok(h) if !matches!(h.schema_version, 1 | 2) => {
                    ConfigError::UnsupportedVersion(h.schema_version)
                }
                _ => e,
            }
        })?;
        Ok((config.normalized()?, bytes))
    }

    fn decode<T: DeserializeOwned>(self, text: &str) -> Result<T, ConfigError> {
        match self {
            Self::Json => serde_json::from_str(text).map_err(|e| ConfigError::Parse(e.to_string())),
            Self::Toml => toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string())),
        }
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

// Never unlink the lock file: a waiter and a new writer must lock the same inode
// even after the primary has been replaced. Process termination releases the OS lock.
fn lock_writer(path: &Path) -> Result<File, ConfigError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sibling(path, ".lock"))?;
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => ConfigError::Busy,
        TryLockError::Error(e) => ConfigError::Io(e),
    })?;
    Ok(file)
}

struct Staged(PathBuf);

impl Staged {
    // Only called under lock. A previously killed writer can leave this reserved
    // name behind. Unlink it rather than truncating through a symlink or hard link.
    fn write(target: &Path, bytes: &[u8]) -> io::Result<Self> {
        let path = sibling(target, ".plc-save.tmp");
        match fs::remove_file(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let staged = Self(path);
        #[cfg(test)]
        tests::during_write(target, &mut file, bytes)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(test)]
        tests::checkpoint(target, "synced")?;
        Ok(staged)
    }

    fn replace(self, target: &Path) -> io::Result<()> {
        // Same directory => same volume. Never delete or truncate the destination.
        fs::rename(&self.0, target)?;
        #[cfg(unix)]
        File::open(parent_of(target))?.sync_all()?;
        #[cfg(test)]
        tests::checkpoint(target, "replaced")?;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn missing(err: &ConfigError) -> bool {
    matches!(err, ConfigError::Io(e) if e.kind() == io::ErrorKind::NotFound)
}

fn missing_or_invalid(err: &ConfigError) -> bool {
    missing(err) || matches!(err, ConfigError::Parse(_) | ConfigError::Validation(_))
}

pub fn save_config_atomic(path: &Path, config: &PlcTestConfig) -> Result<(), ConfigError> {
    let format = Format::for_path(path)?;
    let text = format.serialize(&config.normalized()?)?;
    fs::create_dir_all(parent_of(path))?;
    let _lock = lock_writer(path)?;
    let primary = Staged::write(path, text.as_bytes())?;
    match format.read(path) {
        Ok((_, bytes)) => {
            let backup = sibling(path, ".bak");
            Staged::write(&backup, &bytes)?.replace(&backup)?;
        }
        Err(e) if missing(&e) => (),
        // Never rotate invalid content over a good backup, or overwrite the
        // user's only copy (possibly an unrelated JSON/TOML document).
        Err(e) if missing_or_invalid(&e) => {
            format.read(&sibling(path, ".bak")).map_err(|backup| {
                ConfigError::ParseWithBackupFailure {
                    primary: e.to_string(),
                    backup: backup.to_string(),
                }
            })?;
        }
        Err(e) => return Err(e),
    }
    primary.replace(path)?;
    Ok(())
}

fn loaded(config: PlcTestConfig) -> LoadConfigResult {
    LoadConfigResult {
        config,
        recovered_from_backup: false,
        recovery_reason: None,
    }
}

pub fn load_config_with_recovery(path: &Path) -> Result<LoadConfigResult, ConfigError> {
    let format = Format::for_path(path)?;
    let backup = sibling(path, ".bak");
    // A healthy snapshot needs neither a writable directory nor a .lock file.
    match format.read(path) {
        Ok((config, _)) => return Ok(loaded(config)),
        Err(e) if missing_or_invalid(&e) => {
            if !backup.try_exists()? {
                return Err(e);
            }
        }
        Err(e) => return Err(e),
    }

    #[cfg(test)]
    tests::checkpoint(path, "before-recovery-lock")?;
    let _lock = lock_writer(path)?;
    // A writer might have fixed the primary between our first read and the lock.
    let primary_err = match format.read(path) {
        Ok((config, _)) => return Ok(loaded(config)),
        Err(e) if missing_or_invalid(&e) => e,
        Err(e) => return Err(e),
    };
    let (config, bytes) = match format.read(&backup) {
        Ok(valid) => valid,
        Err(e) if missing(&e) => return Err(primary_err),
        Err(e) if missing_or_invalid(&e) => {
            return Err(ConfigError::ParseWithBackupFailure {
                primary: primary_err.to_string(),
                backup: e.to_string(),
            })
        }
        Err(e) => return Err(e),
    };

    Staged::write(path, &bytes)?.replace(path)?;
    let reason = format!(
        "원본 설정 {}: {primary_err}. .bak에서 복구했습니다.",
        if missing(&primary_err) {
            "없음"
        } else {
            "손상"
        }
    );
    tracing::warn!(path = %path.display(), reason = %reason, "설정 백업 복구");
    Ok(LoadConfigResult {
        config,
        recovered_from_backup: true,
        recovery_reason: Some(reason),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
