//! Console and Windows SCM hosts for the same backend and graceful shutdown path.
use std::{future::Future, io};
use tokio::{runtime::Runtime, sync::oneshot};

pub fn entry() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => Runtime::new()?.block_on(run_until(tokio::signal::ctrl_c(), || {}))?,
        (Some(arg), None) if arg == "--service" => {
            #[cfg(windows)]
            scm::dispatch()?;
            #[cfg(not(windows))]
            return Err(
                io::Error::new(io::ErrorKind::Unsupported, "Windows SCM 전용입니다.").into(),
            );
        }
        _ => return Err("사용법: plc-conn-tester-backend [--service]".into()),
    }
    Ok(())
}

// Relay the signal to serve, then wait for its drain/cleanup even if acquiring
// the signal itself failed. Preserve that failure for the process/SCM exit code.
async fn run_until(
    stop: impl Future<Output = io::Result<()>>,
    on_ready: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (shutdown, receiver) = oneshot::channel::<()>();
    let server = crate::serve(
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
        time::Duration,
    };
    use windows_service::{
        define_windows_service,
        service::{
            ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
            ServiceType,
        },
        service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
        service_dispatcher,
    };

    const SERVICE_NAME: &str = "PlcConnTester";
    // The FFI callback cannot return a Result. Forward its outcome to main after
    // dispatch exits, including failures before we have a status handle.
    static COMPLETION: OnceLock<mpsc::Sender<io::Result<()>>> = OnceLock::new();
    define_windows_service!(ffi_service_main, service_main);

    pub(super) fn dispatch() -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        COMPLETION
            .set(tx)
            .map_err(|_| io::Error::other("SCM dispatcher already initialized"))?;
        service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(scm_error)?;
        rx.recv().map_err(io::Error::other)?
    }

    fn service_main(args: Vec<OsString>) {
        // For an own-process service SCM supplies its registered name as argv[0].
        let result = run(args
            .first()
            .map_or(SERVICE_NAME.as_ref(), |v| v.as_os_str()));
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
            Runtime::new()?.block_on(run_until(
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
    }
}
