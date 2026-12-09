//! Rust 백엔드 사이드카(Sidecar) 자동 감지·기동·상태 확인·종료 관리자.
//!
//! 1. 지정된 바인드 주소(기본 `127.0.0.1:3001`)에 이미 백엔드(예: Windows Service)가
//!    실행 중인지 먼저 확인한다.
//! 2. 이미 실행 중이면 중복 기동하지 않고 외부 서비스에 자동 연결한다.
//! 3. 미실행 상태이면 번들된 사이드카 실행 파일을 백그라운드 프로세스로 기동하고
//!    `/api/health` 200 OK를 확인한 뒤, 앱 종료 시 자체 기동 프로세스만 정리한다.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:3001";
const HEALTH_PROBE_TIMEOUT: Duration = Duration::from_millis(350);
const STARTUP_WAIT_TIMEOUT: Duration = Duration::from_secs(6);
const STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(100);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    ExternalHealthy,
    PortOccupiedOther,
    NotRunning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendMode {
    External,
    Sidecar,
    Unavailable,
}

pub struct SidecarManager {
    bind_addr: String,
    mode: BackendMode,
    child: Mutex<Option<Child>>,
}

impl SidecarManager {
    pub fn ensure_running() -> Self {
        let bind_addr = resolve_bind_addr();
        if std::env::var("PLC_TESTER_NO_SIDECAR")
            .ok()
            .as_deref()
            == Some("1")
        {
            return Self {
                bind_addr,
                mode: BackendMode::External,
                child: Mutex::new(None),
            };
        }

        match probe_backend(&bind_addr, HEALTH_PROBE_TIMEOUT) {
            ProbeOutcome::ExternalHealthy | ProbeOutcome::PortOccupiedOther => {
                return Self {
                    bind_addr,
                    mode: BackendMode::External,
                    child: Mutex::new(None),
                };
            }
            ProbeOutcome::NotRunning => {}
        }

        let Some(binary) = find_sidecar_binary() else {
            return Self {
                bind_addr,
                mode: BackendMode::Unavailable,
                child: Mutex::new(None),
            };
        };

        match spawn_and_wait(&binary, &bind_addr) {
            Some(child) => Self {
                bind_addr,
                mode: BackendMode::Sidecar,
                child: Mutex::new(Some(child)),
            },
            None => Self {
                bind_addr,
                mode: BackendMode::Unavailable,
                child: Mutex::new(None),
            },
        }
    }

    pub fn mode(&self) -> BackendMode {
        self.mode
    }

    pub fn bind_addr(&self) -> &str {
        &self.bind_addr
    }

    pub fn shutdown(&self) {
        let Ok(mut guard) = self.child.lock() else {
            return;
        };
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for SidecarManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn resolve_bind_addr() -> String {
    std::env::var("PLC_TESTER_BIND")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_BIND_ADDR.to_string())
}

pub fn probe_backend(bind_addr: &str, timeout: Duration) -> ProbeOutcome {
    let Some(sock_addr) = parse_socket_addr(bind_addr) else {
        return ProbeOutcome::NotRunning;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&sock_addr, timeout) else {
        return ProbeOutcome::NotRunning;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let request = format!(
        "GET /api/health HTTP/1.1\r\nHost: {bind_addr}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return ProbeOutcome::PortOccupiedOther;
    }

    let mut buf = [0u8; 1024];
    let mut total = 0usize;
    while total < buf.len() {
        match stream.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(_) => break,
        }
    }
    classify_health_response(&buf[..total])
}

pub fn classify_health_response(raw: &[u8]) -> ProbeOutcome {
    let text = String::from_utf8_lossy(raw);
    let is_200 = text
        .lines()
        .next()
        .is_some_and(|line| line.starts_with("HTTP/1.") && line.contains(" 200"));
    if is_200 && text.contains("plc-conn-tester-backend") {
        ProbeOutcome::ExternalHealthy
    } else {
        ProbeOutcome::PortOccupiedOther
    }
}

fn parse_socket_addr(bind_addr: &str) -> Option<SocketAddr> {
    if let Ok(addr) = bind_addr.parse::<SocketAddr>() {
        return Some(addr);
    }
    bind_addr.to_socket_addrs().ok()?.next()
}

pub fn sidecar_candidates_for_exe(exe_path: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let Some(dir) = exe_path.parent() else {
        return candidates;
    };

    #[cfg(windows)]
    let (plain, suffixed) = (
        "plc-conn-tester-backend.exe",
        "plc-conn-tester-backend-x86_64-pc-windows-msvc.exe",
    );
    #[cfg(not(windows))]
    let (plain, suffixed) = (
        "plc-conn-tester-backend",
        "plc-conn-tester-backend-x86_64-unknown-linux-gnu",
    );

    // 1. Tauri MSI / externalBin 번들 위치 (데스크톱 실행 파일과 동일 폴더)
    candidates.push(dir.join(plain));
    candidates.push(dir.join(suffixed));
    candidates.push(dir.join("binaries").join(suffixed));

    // 2. 개발 모드(src-tauri/target/{debug,release})에서 프로젝트 루트의 backend 빌드 산출물 탐색
    if let Some(workspace_root) = dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
    {
        candidates.push(
            workspace_root
                .join("src-tauri")
                .join("binaries")
                .join(suffixed),
        );
        candidates.push(
            workspace_root
                .join("backend")
                .join("target")
                .join("release")
                .join(plain),
        );
        candidates.push(
            workspace_root
                .join("backend")
                .join("target")
                .join("debug")
                .join(plain),
        );
    }

    candidates
}

fn find_sidecar_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("PLC_TESTER_BACKEND_EXE") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    sidecar_candidates_for_exe(&exe)
        .into_iter()
        .find(|path| path.is_file())
}

fn spawn_and_wait(binary: &Path, bind_addr: &str) -> Option<Child> {
    let mut cmd = Command::new(binary);
    cmd.env("PLC_TESTER_BIND", bind_addr)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    if let Some(parent) = binary.parent() {
        cmd.current_dir(parent);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + STARTUP_WAIT_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(Some(_exit_status)) = child.try_wait() {
            return None;
        }
        if probe_backend(bind_addr, HEALTH_PROBE_TIMEOUT) == ProbeOutcome::ExternalHealthy {
            return Some(child);
        }
        thread::sleep(STARTUP_POLL_INTERVAL);
    }

    // 기동 시간 초과 시 고아 프로세스 방지를 위해 즉시 종료
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn classifies_health_responses_accurately() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\",\"service\":\"plc-conn-tester-backend\"}";
        assert_eq!(classify_health_response(ok), ProbeOutcome::ExternalHealthy);

        let other = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(
            classify_health_response(other),
            ProbeOutcome::PortOccupiedOther
        );
    }

    #[test]
    fn probes_closed_port_and_healthy_listener() {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(_) => return,
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        let bind_str = addr.to_string();

        let server = thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut req = [0u8; 256];
                let _ = sock.read(&mut req);
                let body = r#"{"status":"ok","service":"plc-conn-tester-backend"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
            }
        });

        assert_eq!(
            probe_backend(&bind_str, Duration::from_secs(1)),
            ProbeOutcome::ExternalHealthy
        );
        let _ = server.join();
        assert_eq!(
            probe_backend(&bind_str, Duration::from_millis(150)),
            ProbeOutcome::NotRunning
        );
    }

    #[test]
    fn resolves_bundled_sidecar_first() {
        let exe = Path::new(r"C:\Program Files\PlcConnTester\plc-conn-tester-desktop.exe");
        let list = sidecar_candidates_for_exe(exe);
        assert!(list
            .first()
            .is_some_and(|p| p.ends_with("plc-conn-tester-backend.exe")));
    }
}
