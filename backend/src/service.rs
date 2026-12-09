//! Console, Windows SCM host, and Windows Service management CLI for the backend.
use std::{ffi::OsString, future::Future, io};
use tokio::{runtime::Runtime, sync::oneshot};

pub const DEFAULT_SERVICE_NAME: &str = "PlcConnTester";
pub const DEFAULT_DISPLAY_NAME: &str = "PlcConnTester PLC Communication Backend";
pub const DEFAULT_DESCRIPTION: &str =
    "PlcConnTester 24/7 PLC polling, binary WebSocket streaming, and single-lease control service";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartMode {
    Auto,
    Demand,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub name: String,
    pub display_name: String,
    pub start_mode: StartMode,
    pub account: Option<String>,
    pub bind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceAction {
    Install(InstallOptions),
    Uninstall { name: String },
    Start { name: String },
    Stop { name: String },
    Status { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Console { bind: Option<String> },
    RunService { bind: Option<String> },
    Manage(ServiceAction),
}

const USAGE: &str = "\
사용법:
  plc-conn-tester-backend [--bind <IP:PORT>]
  plc-conn-tester-backend --service [--bind <IP:PORT>]
  plc-conn-tester-backend service install [--name <NAME>] [--display-name <TEXT>] [--start auto|demand] [--account <OBJ>] [--bind <IP:PORT>]
  plc-conn-tester-backend service uninstall [--name <NAME>]
  plc-conn-tester-backend service start [--name <NAME>]
  plc-conn-tester-backend service stop [--name <NAME>]
  plc-conn-tester-backend service status [--name <NAME>]";

pub fn parse_cli(args: impl IntoIterator<Item = OsString>) -> Result<CliCommand, String> {
    let raw: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if raw.is_empty() {
        return Ok(CliCommand::Console { bind: None });
    }

    match raw[0].as_str() {
        "--bind" => {
            if raw.len() != 2 || raw[1].trim().is_empty() {
                return Err(format!("--bind 값이 필요합니다.\n{USAGE}"));
            }
            Ok(CliCommand::Console {
                bind: Some(raw[1].trim().to_string()),
            })
        }
        "--service" => {
            let bind = parse_optional_bind(&raw[1..])?;
            Ok(CliCommand::RunService { bind })
        }
        "service" => parse_service_subcommand(&raw[1..]).map(CliCommand::Manage),
        _ => Err(USAGE.to_string()),
    }
}

fn parse_optional_bind(args: &[String]) -> Result<Option<String>, String> {
    match args {
        [] => Ok(None),
        [flag, value] if flag == "--bind" && !value.trim().is_empty() => {
            Ok(Some(value.trim().to_string()))
        }
        _ => Err(USAGE.to_string()),
    }
}

fn parse_service_subcommand(args: &[String]) -> Result<ServiceAction, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(USAGE.to_string());
    };
    let rest = &args[1..];
    match sub {
        "install" => {
            let mut opts = InstallOptions {
                name: DEFAULT_SERVICE_NAME.to_string(),
                display_name: DEFAULT_DISPLAY_NAME.to_string(),
                start_mode: StartMode::Demand,
                account: Some("NT AUTHORITY\\LocalService".to_string()),
                bind: None,
            };
            let mut i = 0;
            while i < rest.len() {
                let flag = rest[i].as_str();
                let Some(val) = rest.get(i + 1) else {
                    return Err(format!("{flag} 옵션에 값이 필요합니다.\n{USAGE}"));
                };
                match flag {
                    "--name" => {
                        validate_service_name(val)?;
                        opts.name = val.trim().to_string();
                    }
                    "--display-name" => {
                        if val.trim().is_empty() {
                            return Err("표시 이름이 비어 있습니다.".into());
                        }
                        opts.display_name = val.trim().to_string();
                    }
                    "--start" => match val.to_ascii_lowercase().as_str() {
                        "auto" => opts.start_mode = StartMode::Auto,
                        "demand" | "manual" => opts.start_mode = StartMode::Demand,
                        _ => return Err(format!("지원하지 않는 시작 유형입니다: {val} (auto|demand)")),
                    },
                    "--account" => {
                        let trimmed = val.trim();
                        if trimmed.eq_ignore_ascii_case("LocalSystem") {
                            opts.account = None;
                        } else if trimmed.is_empty() {
                            return Err("--account 값이 비어 있습니다.".into());
                        } else {
                            opts.account = Some(trimmed.to_string());
                        }
                    }
                    "--bind" => {
                        if val.trim().is_empty() {
                            return Err("--bind 값이 비어 있습니다.".into());
                        }
                        opts.bind = Some(val.trim().to_string());
                    }
                    _ => return Err(format!("알 수 없는 옵션입니다: {flag}\n{USAGE}")),
                }
                i += 2;
            }
            Ok(ServiceAction::Install(opts))
        }
        "uninstall" | "start" | "stop" | "status" => {
            let name = parse_name_flag(rest)?;
            Ok(match sub {
                "uninstall" => ServiceAction::Uninstall { name },
                "start" => ServiceAction::Start { name },
                "stop" => ServiceAction::Stop { name },
                _ => ServiceAction::Status { name },
            })
        }
        _ => Err(USAGE.to_string()),
    }
}

fn parse_name_flag(args: &[String]) -> Result<String, String> {
    match args {
        [] => Ok(DEFAULT_SERVICE_NAME.to_string()),
        [flag, val] if flag == "--name" => {
            validate_service_name(val)?;
            Ok(val.trim().to_string())
        }
        _ => Err(USAGE.to_string()),
    }
}

fn validate_service_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return Err(
            "서비스 이름은 1~128자의 영문, 숫자, '_', '-', '.'만 허용됩니다.".to_string(),
        );
    }
    Ok(())
}

pub fn entry() -> Result<(), Box<dyn std::error::Error>> {
    match parse_cli(std::env::args_os().skip(1))? {
        CliCommand::Console { bind } => {
            Runtime::new()?.block_on(run_until(bind, tokio::signal::ctrl_c(), || {}))?;
        }
        CliCommand::RunService { bind } => {
            #[cfg(windows)]
            scm::dispatch(bind)?;
            #[cfg(not(windows))]
            {
                let _ = bind;
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "Windows SCM 전용입니다.",
                )
                .into());
            }
        }
        CliCommand::Manage(action) => {
            #[cfg(windows)]
            scm::manage(action)?;
            #[cfg(not(windows))]
            {
                let _ = action;
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "Windows Service 제어는 Windows 전용입니다.",
                )
                .into());
            }
        }
    }
    Ok(())
}

// Relay the signal to serve, then wait for its drain/cleanup even if acquiring
// the signal itself failed. Preserve that failure for the process/SCM exit code.
async fn run_until(
    bind: Option<String>,
    stop: impl Future<Output = io::Result<()>>,
    on_ready: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (shutdown, receiver) = oneshot::channel::<()>();
    let server = crate::serve(
        bind,
        async move {
            let _ = receiver.await;
        },
        on_ready,
    );
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => result,
        signal = stop => {
            let _ = shutdown.send(());
            server.await?;
            signal
        }
    }
}

#[cfg(windows)]
mod scm {
    use super::*;
    use std::{
        ffi::OsString,
        sync::{mpsc, Arc, OnceLock},
        thread,
        time::{Duration, Instant},
    };
    use windows_service::{
        define_windows_service,
        service::{
            ServiceAccess, ServiceAction as ScmFailureAction, ServiceActionType, ServiceControl,
            ServiceControlAccept, ServiceErrorControl, ServiceExitCode, ServiceFailureActions,
            ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus,
            ServiceType,
        },
        service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
        service_dispatcher,
        service_manager::{ServiceManager, ServiceManagerAccess},
    };

    // The FFI callback cannot return a Result. Forward its outcome to main after
    // dispatch exits, including failures before we have a status handle.
    static COMPLETION: OnceLock<mpsc::Sender<io::Result<()>>> = OnceLock::new();
    static BIND_OVERRIDE: OnceLock<Option<String>> = OnceLock::new();
    define_windows_service!(ffi_service_main, service_main);

    pub(super) fn dispatch(bind: Option<String>) -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        COMPLETION
            .set(tx)
            .map_err(|_| io::Error::other("SCM dispatcher already initialized"))?;
        let _ = BIND_OVERRIDE.set(bind);
        service_dispatcher::start(DEFAULT_SERVICE_NAME, ffi_service_main).map_err(scm_error)?;
        rx.recv().map_err(io::Error::other)?
    }

    pub(super) fn manage(action: ServiceAction) -> io::Result<()> {
        match action {
            ServiceAction::Install(opts) => install_service(&opts),
            ServiceAction::Uninstall { name } => uninstall_service(&name),
            ServiceAction::Start { name } => start_service(&name),
            ServiceAction::Stop { name } => stop_service(&name),
            ServiceAction::Status { name } => print_service_status(&name),
        }
    }

    fn build_launch_args(bind: Option<&str>) -> Vec<OsString> {
        let mut args = vec![OsString::from("--service")];
        if let Some(addr) = bind {
            args.push(OsString::from("--bind"));
            args.push(OsString::from(addr));
        }
        args
    }

    fn install_service(opts: &InstallOptions) -> io::Result<()> {
        let manager = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(scm_error)?;

        let executable_path = std::env::current_exe()?;
        let start_type = match opts.start_mode {
            StartMode::Auto => ServiceStartType::AutoStart,
            StartMode::Demand => ServiceStartType::OnDemand,
        };
        let info = ServiceInfo {
            name: OsString::from(&opts.name),
            display_name: OsString::from(&opts.display_name),
            service_type: ServiceType::OWN_PROCESS,
            start_type,
            error_control: ServiceErrorControl::Normal,
            executable_path: executable_path.clone(),
            launch_arguments: build_launch_args(opts.bind.as_deref()),
            dependencies: vec![],
            account_name: opts.account.as_ref().map(OsString::from),
            account_password: None,
        };

        let access = ServiceAccess::QUERY_STATUS
            | ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::START
            | ServiceAccess::STOP;
        let service = manager.create_service(&info, access).map_err(scm_error)?;
        let _ = service.set_description(DEFAULT_DESCRIPTION);

        // 24/7 현장 운영: 비정상 종료 시 5s -> 10s -> 30s 자동 재시작 복구 정책 등록
        let failure_actions = ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![
                ScmFailureAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(5),
                },
                ScmFailureAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(10),
                },
                ScmFailureAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(30),
                },
            ]),
        };
        let _ = service.update_failure_actions(failure_actions);
        let _ = service.set_failure_actions_on_non_crash_failures(true);

        println!(
            "Windows 서비스 등록 완료: name={} exe={}",
            opts.name,
            executable_path.display()
        );
        Ok(())
    }

    fn uninstall_service(name: &str) -> io::Result<()> {
        let manager =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
                .map_err(scm_error)?;
        let service = manager
            .open_service(
                name,
                ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
            )
            .map_err(scm_error)?;

        let current = service.query_status().map_err(scm_error)?.current_state;
        if current != ServiceState::Stopped {
            let _ = service.stop();
            wait_for_state(&service, ServiceState::Stopped, Duration::from_secs(30))?;
        }
        service.delete().map_err(scm_error)?;
        println!("Windows 서비스 제거 완료: name={name}");
        Ok(())
    }

    fn start_service(name: &str) -> io::Result<()> {
        let manager =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
                .map_err(scm_error)?;
        let service = manager
            .open_service(name, ServiceAccess::QUERY_STATUS | ServiceAccess::START)
            .map_err(scm_error)?;
        let status = service.query_status().map_err(scm_error)?;
        if status.current_state == ServiceState::Running {
            println!("Windows 서비스가 이미 실행 중입니다: name={name}");
            return Ok(());
        }
        service.start(&[] as &[OsString]).map_err(scm_error)?;
        wait_for_state(&service, ServiceState::Running, Duration::from_secs(30))?;
        println!("Windows 서비스 시작 완료: name={name}");
        Ok(())
    }

    fn stop_service(name: &str) -> io::Result<()> {
        let manager =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
                .map_err(scm_error)?;
        let service = manager
            .open_service(name, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP)
            .map_err(scm_error)?;
        let status = service.query_status().map_err(scm_error)?;
        if status.current_state == ServiceState::Stopped {
            println!("Windows 서비스가 이미 중지되어 있습니다: name={name}");
            return Ok(());
        }
        service.stop().map_err(scm_error)?;
        wait_for_state(&service, ServiceState::Stopped, Duration::from_secs(30))?;
        println!("Windows 서비스 중지 완료: name={name}");
        Ok(())
    }

    fn print_service_status(name: &str) -> io::Result<()> {
        let manager =
            ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
                .map_err(scm_error)?;
        let service = manager
            .open_service(name, ServiceAccess::QUERY_STATUS)
            .map_err(scm_error)?;
        let status = service.query_status().map_err(scm_error)?;
        println!(
            "service={name} state={:?} pid={:?} exit_code={:?}",
            status.current_state, status.process_id, status.exit_code
        );
        Ok(())
    }

    fn wait_for_state(
        service: &windows_service::service::Service,
        expected: ServiceState,
        timeout: Duration,
    ) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let current = service.query_status().map_err(scm_error)?.current_state;
            if current == expected {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("서비스 상태 전이 시간 초과: expected={expected:?}, current={current:?}"),
                ));
            }
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn service_main(args: Vec<OsString>) {
        // For an own-process service SCM supplies its registered name as argv[0].
        let result = run(args
            .first()
            .map_or(DEFAULT_SERVICE_NAME.as_ref(), |v| v.as_os_str()));
        if let Some(tx) = COMPLETION.get() {
            let _ = tx.send(result);
        }
    }

    fn scm_error(err: windows_service::Error) -> io::Error {
        match err {
            windows_service::Error::Winapi(err) => err,
            other => io::Error::other(other),
        }
    }

    fn status(state: ServiceState, exit_code: ServiceExitCode) -> ServiceStatus {
        let wait_hint = match state {
            ServiceState::StartPending => Duration::from_secs(30),
            ServiceState::StopPending => Duration::from_secs(120),
            _ => Duration::ZERO,
        };
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code,
            checkpoint: u32::from(!wait_hint.is_zero()),
            wait_hint,
            process_id: None,
        }
    }

    fn report(handle: ServiceStatusHandle, state: ServiceState) -> io::Result<()> {
        handle
            .set_service_status(status(state, ServiceExitCode::NO_ERROR))
            .map_err(scm_error)
    }

    fn run(name: &std::ffi::OsStr) -> io::Result<()> {
        let (stop, mut events) = tokio::sync::mpsc::unbounded_channel();
        let control_stop = stop.clone();
        let registered = Arc::new(OnceLock::new());
        let control_handle = Arc::clone(&registered);
        let handle = service_control_handler::register(name, move |event| match event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                // SCM delivers these controls only after RUNNING has enabled them.
                // Publish STOP_PENDING before returning, but never block on the drain.
                let result = control_handle
                    .get()
                    .copied()
                    .ok_or_else(|| io::Error::other("SCM status handle not ready"))
                    .and_then(|h| report(h, ServiceState::StopPending));
                let _ = control_stop.send(result);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })
        .map_err(scm_error)?;
        registered.get_or_init(|| handle);

        let result = (|| {
            report(handle, ServiceState::StartPending)?;
            let exe = std::env::current_exe()?;
            let dir = exe
                .parent()
                .ok_or_else(|| io::Error::other("서비스 실행 파일 경로 오류"))?;
            std::env::set_current_dir(dir)?;
            let bind = BIND_OVERRIDE.get().and_then(Clone::clone);
            Runtime::new()?.block_on(run_until(
                bind,
                async move {
                    events
                        .recv()
                        .await
                        .ok_or_else(|| io::Error::other("SCM control channel closed"))?
                },
                move || {
                    if let Err(err) = report(handle, ServiceState::Running) {
                        let _ = stop.send(Err(err));
                    }
                },
            ))
        })();

        let code = match &result {
            Ok(()) => ServiceExitCode::NO_ERROR,
            Err(err) => {
                tracing::error!(%err, "Windows 서비스 종료");
                match err
                    .raw_os_error()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n != 0)
                {
                    Some(n) => ServiceExitCode::Win32(n),
                    None => ServiceExitCode::ServiceSpecific(1),
                }
            }
        };
        // Final status exactly once, after runtime and backend cleanup.
        handle
            .set_service_status(status(ServiceState::Stopped, code))
            .map_err(scm_error)?;
        result
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn pending_reports_have_wait_hints_and_only_running_accepts_stop() {
            for state in [ServiceState::StartPending, ServiceState::StopPending] {
                let s = status(state, ServiceExitCode::NO_ERROR);
                assert!(s.wait_hint > Duration::ZERO && s.checkpoint > 0);
                assert!(s.controls_accepted.is_empty());
            }
            let running = status(ServiceState::Running, ServiceExitCode::NO_ERROR);
            assert!(running
                .controls_accepted
                .contains(ServiceControlAccept::STOP));
            assert_eq!(running.checkpoint, 0);
            assert!(running.wait_hint.is_zero());
            let stopped = status(ServiceState::Stopped, ServiceExitCode::ServiceSpecific(1));
            assert_eq!(stopped.exit_code, ServiceExitCode::ServiceSpecific(1));
            assert!(stopped.controls_accepted.is_empty() && stopped.wait_hint.is_zero());
        }

        #[test]
        fn launch_args_include_service_and_optional_bind() {
            assert_eq!(build_launch_args(None), vec![OsString::from("--service")]);
            assert_eq!(
                build_launch_args(Some("0.0.0.0:3001")),
                vec![
                    OsString::from("--service"),
                    OsString::from("--bind"),
                    OsString::from("0.0.0.0:3001"),
                ]
            );
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_console_service_and_management_subcommands() {
        assert_eq!(parse_cli(args(&[])), Ok(CliCommand::Console { bind: None }));
        assert_eq!(
            parse_cli(args(&["--bind", "127.0.0.1:4001"])),
            Ok(CliCommand::Console {
                bind: Some("127.0.0.1:4001".into())
            })
        );
        assert_eq!(
            parse_cli(args(&["--service"])),
            Ok(CliCommand::RunService { bind: None })
        );
        assert_eq!(
            parse_cli(args(&["--service", "--bind", "0.0.0.0:3001"])),
            Ok(CliCommand::RunService {
                bind: Some("0.0.0.0:3001".into())
            })
        );
        assert_eq!(
            parse_cli(args(&[
                "service",
                "install",
                "--name",
                "PlcConnTesterProd",
                "--start",
                "auto",
                "--account",
                "LocalSystem",
                "--bind",
                "127.0.0.1:3001"
            ])),
            Ok(CliCommand::Manage(ServiceAction::Install(InstallOptions {
                name: "PlcConnTesterProd".into(),
                display_name: DEFAULT_DISPLAY_NAME.into(),
                start_mode: StartMode::Auto,
                account: None,
                bind: Some("127.0.0.1:3001".into()),
            })))
        );
        assert_eq!(
            parse_cli(args(&["service", "start"])),
            Ok(CliCommand::Manage(ServiceAction::Start {
                name: DEFAULT_SERVICE_NAME.into()
            }))
        );
        assert_eq!(
            parse_cli(args(&["service", "stop", "--name", "CustomSvc"])),
            Ok(CliCommand::Manage(ServiceAction::Stop {
                name: "CustomSvc".into()
            }))
        );
        assert_eq!(
            parse_cli(args(&["service", "uninstall"])),
            Ok(CliCommand::Manage(ServiceAction::Uninstall {
                name: DEFAULT_SERVICE_NAME.into()
            }))
        );
        assert_eq!(
            parse_cli(args(&["service", "status"])),
            Ok(CliCommand::Manage(ServiceAction::Status {
                name: DEFAULT_SERVICE_NAME.into()
            }))
        );
    }

    #[test]
    fn rejects_invalid_cli_flags_and_service_names() {
        assert!(parse_cli(args(&["--unknown"])).is_err());
        assert!(parse_cli(args(&["service", "install", "--name", "bad/name"])).is_err());
        assert!(parse_cli(args(&["service", "install", "--start", "invalid"])).is_err());
        assert!(parse_cli(args(&["service", "status", "--name"])).is_err());
    }
}
