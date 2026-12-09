use super::*;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "plc-store-{}-{timestamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn v1(name: &str) -> String {
    serde_json::json!({
        "schema_version": 1, "name": name, "vendor": "Simulator (내장/가상 PLC)",
        "series": "Mock Modbus TCP Server", "cpu_or_module": "scripts/mock_plc_server.py (127.0.0.1:5020)",
        "interface": "Ethernet", "protocol": "Modbus TCP", "host": "127.0.0.1",
        "port": 5020, "unit_id": 1, "timeout_ms": 2000, "read_function": "holding_registers",
        "address": 0, "count": 5
    }).to_string()
}

fn config(name: &str) -> PlcTestConfig {
    serde_json::from_str::<PlcTestConfig>(&v1(name))
        .unwrap()
        .normalized()
        .unwrap()
}

fn assert_primary(path: &Path, name: &str) {
    let result = load_config_with_recovery(path).unwrap();
    assert!(!result.recovered_from_backup && result.recovery_reason.is_none());
    assert_eq!(result.config, config(name));
}

#[test]
fn json_and_toml_keep_the_previous_valid_revision() {
    let dir = TestDir::new();
    for extension in ["json", "ToMl"] {
        let path = dir.path(&format!("sub/설정.{extension}"));
        let bak = sibling(&path, ".bak");
        save_config_atomic(&path, &config("A")).unwrap();
        let first = fs::read(&path).unwrap();
        assert!(!bak.exists());
        save_config_atomic(&path, &config("B")).unwrap();
        assert_primary(&path, "B");
        assert_eq!(fs::read(&bak).unwrap(), first);
        let second = fs::read(&path).unwrap();
        save_config_atomic(&path, &config("C")).unwrap();
        assert_eq!(fs::read(&bak).unwrap(), second);
    }
}

#[test]
fn v1_save_normalizes_new_content_and_rejected_input_preserves_both_files() {
    let dir = TestDir::new();
    let path = dir.path("legacy.json");
    let bak = sibling(&path, ".bak");
    fs::write(&path, v1("A")).unwrap();
    let legacy: PlcTestConfig = serde_json::from_str(&v1("B")).unwrap();
    save_config_atomic(&path, &legacy).unwrap();
    let saved = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<PlcTestConfig>(&saved).unwrap(),
        config("B")
    );
    assert_eq!(fs::read_to_string(&bak).unwrap(), v1("A"));
    let mut invalid = config("invalid");
    invalid.count = 0;
    assert!(matches!(
        save_config_atomic(&path, &invalid),
        Err(ConfigError::Validation(_))
    ));
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(fs::read_to_string(&bak).unwrap(), v1("A"));
}

#[test]
fn valid_read_only_v1_file_needs_no_writable_sidecar() {
    let dir = TestDir::new();
    let path = dir.path("export.json");
    fs::write(&path, v1("A")).unwrap();
    let original = fs::metadata(&path).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    // Even if creating a lock would fail, a normal read must succeed.
    fs::create_dir(sibling(&path, ".lock")).unwrap();
    assert_primary(&path, "A");
    fs::set_permissions(&path, original).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), v1("A"));
}

#[test]
fn missing_corrupt_and_non_utf8_primaries_are_repaired_on_disk() {
    let dir = TestDir::new();
    for extension in ["json", "toml"] {
        let path = dir.path(&format!("store.{extension}"));
        let bak = sibling(&path, ".bak");
        save_config_atomic(&path, &config("A")).unwrap();
        save_config_atomic(&path, &config("B")).unwrap();
        let original = fs::read(&bak).unwrap();
        for damaged in [Some(&b"bad document"[..]), Some(&[0xFF, 0xFE][..]), None] {
            if let Some(bytes) = damaged {
                fs::write(&path, bytes).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            let result = load_config_with_recovery(&path).unwrap();
            assert!(result.recovered_from_backup);
            assert_eq!(result.config, config("A"));
            let reason = result.recovery_reason.unwrap();
            assert!(reason.contains(if damaged.is_none() {
                "없음"
            } else {
                "손상"
            }));
            assert_eq!(fs::read(&path).unwrap(), original);
            assert_eq!(fs::read(&bak).unwrap(), original);
            assert_primary(&path, "A");
        }
    }
}

#[test]
fn save_never_rotates_invalid_or_missing_content_over_a_good_backup() {
    let dir = TestDir::new();
    let path = dir.path("config.json");
    let bak = sibling(&path, ".bak");
    let good = v1("A");
    fs::write(&bak, &good).unwrap();
    for invalid in [None, Some("offline instead of JSON"), Some("{}")] {
        if let Some(raw) = invalid {
            fs::write(&path, raw).unwrap();
        }
        save_config_atomic(&path, &config("B")).unwrap();
        assert_primary(&path, "B");
        assert_eq!(fs::read_to_string(&bak).unwrap(), good);
    }
}

#[test]
fn invalid_backup_and_failed_recovery_are_not_reported_as_success() {
    let dir = TestDir::new();
    let path = dir.path("settings.json");
    let bak = sibling(&path, ".bak");
    fs::write(&path, "broken primary").unwrap();
    assert!(matches!(
        load_config_with_recovery(&path),
        Err(ConfigError::Parse(_))
    ));
    assert!(matches!(
        save_config_atomic(&path, &config("B")),
        Err(ConfigError::ParseWithBackupFailure { .. })
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken primary");
    assert!(!bak.exists());
    fs::write(&bak, "{}").unwrap();
    assert!(matches!(load_config_with_recovery(&path),
        Err(ConfigError::ParseWithBackupFailure { primary, backup })
            if !primary.is_empty() && !backup.is_empty()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken primary");
    assert_eq!(fs::read_to_string(&bak).unwrap(), "{}");
    fs::write(&bak, v1("A")).unwrap();
    fs::create_dir(sibling(&path, ".plc-save.tmp")).unwrap();
    assert!(matches!(
        load_config_with_recovery(&path),
        Err(ConfigError::Io(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken primary");
    assert_eq!(fs::read_to_string(&bak).unwrap(), v1("A"));
}

#[test]
fn failed_backup_publication_leaves_the_primary_intact() {
    let dir = TestDir::new();
    let path = dir.path("settings.json");
    let bak = sibling(&path, ".bak");
    save_config_atomic(&path, &config("A")).unwrap();
    fs::create_dir(&bak).unwrap(); // Real rename error on both Unix and Windows.
    assert!(matches!(
        save_config_atomic(&path, &config("B")),
        Err(ConfigError::Io(_))
    ));
    assert_primary(&path, "A");
    assert!(bak.is_dir());
    assert!(!sibling(&path, ".plc-save.tmp").exists());
    assert!(!sibling(&bak, ".plc-save.tmp").exists());
}

#[cfg(windows)]
#[test]
fn windows_deny_share_is_not_mistaken_for_corruption() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TestDir::new();
    let path = dir.path("locked.json");
    save_config_atomic(&path, &config("A")).unwrap();
    save_config_atomic(&path, &config("B")).unwrap();
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(matches!(
        load_config_with_recovery(&path),
        Err(ConfigError::Io(_))
    ));
    assert!(matches!(
        save_config_atomic(&path, &config("C")),
        Err(ConfigError::Io(_))
    ));
    drop(locked);
    assert_primary(&path, "B");
    assert_eq!(
        Format::Json.read(&sibling(&path, ".bak")).unwrap().0,
        config("A")
    );
}

// Only the spawned test executable gets these variables; parallel parent tests
// never change process-global environment. No hooks are compiled in production.
const ROOT: &str = "PLC_STORE_TEST_PRIMARY";
const TARGET: &str = "PLC_STORE_TEST_TARGET";
const STAGE: &str = "PLC_STORE_TEST_STAGE";
const OP: &str = "PLC_STORE_TEST_OPERATION";

fn selected(target: &Path, stage: &str) -> bool {
    std::env::var_os(TARGET).as_deref() == Some(target.as_os_str())
        && std::env::var(STAGE).as_deref() == Ok(stage)
}

pub(super) fn checkpoint(target: &Path, stage: &str) -> io::Result<()> {
    if selected(target, stage) {
        fs::write(sibling(target, ".test-ready"), [])?;
        std::io::stdin().read_exact(&mut [0u8])?;
    }
    Ok(())
}

pub(super) fn during_write(target: &Path, file: &mut File, bytes: &[u8]) -> io::Result<()> {
    if selected(target, "partial-write") {
        file.write_all(&bytes[..bytes.len() / 2])?;
        checkpoint(target, "partial-write")?;
        return Err(io::Error::other("injected partial write"));
    }
    Ok(())
}

#[test]
#[ignore = "부모 테스트에서만 실행되는 프로세스 종료·쓰기 장애 주입기"]
fn child_worker() {
    let Some(path) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return; // Also permit an unfiltered `cargo test -- --include-ignored`.
    };
    match std::env::var(OP).unwrap().as_str() {
        "fail-save" => {
            assert!(matches!(save_config_atomic(&path, &config("B")),
                Err(ConfigError::Io(e)) if e.to_string() == "injected partial write"));
        }
        "save" => save_config_atomic(&path, &config("B")).unwrap(),
        "load" => {
            load_config_with_recovery(&path).unwrap();
        }
        "load-B" => assert_primary(&path, "B"),
        other => unreachable!("unknown worker operation: {other}"),
    }
}

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Worker {
    fn paused(path: &Path, target: &Path, stage: &str, op: &str) -> Self {
        let ready = sibling(target, ".test-ready");
        if ready.exists() {
            fs::remove_file(&ready).unwrap();
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let mut worker = Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", &format!("{module}::child_worker")])
                .env(ROOT, path)
                .env(TARGET, target)
                .env(STAGE, stage)
                .env(OP, op)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let start = Instant::now();
        while !ready.exists() {
            assert!(
                worker.0.try_wait().unwrap().is_none(),
                "worker exited before {stage}"
            );
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "worker never reached {stage}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        worker
    }

    fn kill(mut self) {
        self.0.kill().unwrap();
        assert!(!self.0.wait().unwrap().success());
    }

    fn finish(mut self) {
        self.0.stdin.take().unwrap().write_all(b"x").unwrap();
        assert!(self.0.wait().unwrap().success());
    }
}

#[test]
fn first_partial_write_failure_or_process_kill_never_publishes_a_file() {
    for kill in [false, true] {
        let dir = TestDir::new();
        let path = dir.path("first.json");
        let child = Worker::paused(&path, &path, "partial-write", "fail-save");
        if kill {
            child.kill();
        } else {
            child.finish();
        }
        assert!(!path.exists() && !sibling(&path, ".bak").exists());
        assert!(matches!(load_config_with_recovery(&path),
            Err(ConfigError::Io(e)) if e.kind() == io::ErrorKind::NotFound));
        save_config_atomic(&path, &config("C")).unwrap();
        assert_primary(&path, "C");
        assert!(!sibling(&path, ".plc-save.tmp").exists());
    }
}

#[test]
fn partial_write_errors_preserve_both_existing_revisions() {
    let dir = TestDir::new();
    let path = dir.path("existing.json");
    let bak = sibling(&path, ".bak");
    save_config_atomic(&path, &config("Z")).unwrap();
    save_config_atomic(&path, &config("A")).unwrap();
    let old = fs::read(&path).unwrap();
    let backup = fs::read(&bak).unwrap();
    for target in [&path, &bak] {
        Worker::paused(&path, target, "partial-write", "fail-save").finish();
        assert_eq!(fs::read(&path).unwrap(), old);
        assert_eq!(fs::read(&bak).unwrap(), backup);
        assert!(!sibling(&path, ".plc-save.tmp").exists());
        assert!(!sibling(&bak, ".plc-save.tmp").exists());
    }
}

#[test]
fn process_killed_at_each_publication_boundary_leaves_only_complete_revisions() {
    for (on_backup, stage, expected_primary, expected_backup) in [
        (false, "partial-write", "A", "Z"),
        (false, "synced", "A", "Z"),
        (true, "partial-write", "A", "Z"),
        (true, "synced", "A", "Z"),
        (true, "replaced", "A", "A"),
        (false, "replaced", "B", "A"),
    ] {
        let dir = TestDir::new();
        let path = dir.path("test.json");
        let bak = sibling(&path, ".bak");
        save_config_atomic(&path, &config("Z")).unwrap();
        save_config_atomic(&path, &config("A")).unwrap();
        Worker::paused(&path, if on_backup { &bak } else { &path }, stage, "save").kill();
        assert_primary(&path, expected_primary);
        assert_eq!(Format::Json.read(&bak).unwrap().0, config(expected_backup));
        save_config_atomic(&path, &config("C")).unwrap(); // Dead process released its OS lock.
        assert_primary(&path, "C");
        assert!(!sibling(&path, ".plc-save.tmp").exists());
        assert!(!sibling(&bak, ".plc-save.tmp").exists());
    }
}

#[test]
fn competing_process_is_busy_while_readers_and_an_independent_path_can_continue() {
    let dir = TestDir::new();
    let path = dir.path("same.json");
    save_config_atomic(&path, &config("A")).unwrap();
    let winner = Worker::paused(&path, &path, "synced", "save");
    assert!(matches!(
        save_config_atomic(&path, &config("C")),
        Err(ConfigError::Busy)
    ));
    assert_primary(&path, "A");
    save_config_atomic(&dir.path("independent.json"), &config("C")).unwrap();
    winner.finish();
    assert_primary(&path, "B");
    assert_eq!(
        Format::Json.read(&sibling(&path, ".bak")).unwrap().0,
        config("A")
    );
}

#[test]
fn recovery_rechecks_primary_under_lock_so_it_cannot_undo_a_completed_save() {
    let dir = TestDir::new();
    let path = dir.path("race.json");
    fs::write(&path, "damaged").unwrap();
    fs::write(sibling(&path, ".bak"), v1("A")).unwrap();
    let reader = Worker::paused(&path, &path, "before-recovery-lock", "load-B");
    save_config_atomic(&path, &config("B")).unwrap();
    reader.finish();
    assert_primary(&path, "B");
}

#[test]
fn interrupted_recovery_can_be_retried_without_changing_the_only_good_copy() {
    let dir = TestDir::new();
    let path = dir.path("repair.json");
    let bak = sibling(&path, ".bak");
    fs::write(&path, "damaged").unwrap();
    fs::write(&bak, v1("A")).unwrap();
    let restorer = Worker::paused(&path, &path, "partial-write", "load");
    assert!(matches!(
        load_config_with_recovery(&path),
        Err(ConfigError::Busy)
    ));
    restorer.kill();
    assert_eq!(fs::read_to_string(&path).unwrap(), "damaged");
    assert_eq!(fs::read_to_string(&bak).unwrap(), v1("A"));
    assert!(
        load_config_with_recovery(&path)
            .unwrap()
            .recovered_from_backup
    );
    assert_primary(&path, "A");
}
