use super::*;
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn simulator() -> Result<PlcTestConfig, Box<dyn std::error::Error>> {
    let cfg: PlcTestConfig = serde_json::from_value(json!({
        "schema_version": 2, "name":"SIM", "vendor":"Simulator (내장/가상 PLC)",
        "series":"내장 결정적 시뮬레이터", "cpu":"가상 PLC", "module":"인프로세스",
        "interface":"Internal", "protocol":"Seeded simulator", "address":0, "count":2,
        "poll_interval_ms":10
    }))?;
    Ok(cfg.normalized()?)
}

#[tokio::test(start_paused = true)]
async fn retries_of_control_requests_do_not_duplicate_or_detach_workers() -> TestResult {
    let engine = Engine::default();
    let cfg = simulator()?;
    let (a, b) = tokio::join!(
        engine.start("sim".into(), cfg.clone()),
        engine.start("sim".into(), cfg.clone())
    );
    assert!(a?.running && b?.running);
    let mut other = cfg.clone();
    other.seed += 1;
    assert!(matches!(
        engine.start("sim".into(), other.clone()).await,
        Err(ControlError::Conflict)
    ));
    assert!(matches!(
        engine.start("bad id".into(), cfg.clone()).await,
        Err(ControlError::InvalidId)
    ));
    tokio::task::yield_now().await;
    for _ in 0..70 {
        tokio::time::advance(Duration::from_millis(10)).await;
        tokio::task::yield_now().await;
    }
    let stopped = engine.stop("sim").await?;
    assert!(!stopped.running && !stopped.in_flight && stopped.phase == Phase::Stopped);
    assert_eq!(stopped.successes, 71);
    assert_eq!(stopped.logs.len(), LOG_LIMIT);
    assert_eq!(stopped.logs_dropped as usize + LOG_LIMIT, 73); // start + reads + stop
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(engine.stop("sim").await?.successes, stopped.successes);
    assert_eq!(engine.start("sim".into(), other).await?.request_id, 0);
    assert_eq!(engine.list().await.len(), 1);
    engine.shutdown().await;
    assert!(matches!(
        engine.start("again".into(), cfg).await,
        Err(ControlError::Closing)
    ));
    Ok(())
}

#[tokio::test]
async fn acknowledged_stop_cancels_a_read_before_its_deadline() -> TestResult {
    use tokio::{io::AsyncReadExt, net::TcpListener};
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let cfg: PlcTestConfig = serde_json::from_value(json!({
        "name":"blocked", "vendor":"Simulator","series":"Mock Modbus TCP Server",
        "cpu_or_module":"mock_plc_server.py","interface":"Ethernet","protocol":"Modbus TCP",
        "host":"127.0.0.1","port":listener.local_addr()?.port(),"timeout_ms":60000,"address":0,"count":3
    }))?;
    let engine = Engine::default();
    engine.start("blocked".into(), cfg.normalized()?).await?;
    tokio::time::timeout(Duration::from_secs(3), async {
        let (mut socket, _) = listener.accept().await?;
        socket.read_exact(&mut [0u8; 12]).await?;
        let state = engine.stop("blocked").await?;
        assert_eq!((state.successes, state.failures), (0, 0));
        assert!(!state.in_flight && !state.running);
        assert_eq!(socket.read(&mut [0u8; 1]).await?, 0);
        TestResult::Ok(())
    })
    .await??;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn reset_restarts_session_and_wire_state_caches_unchanged_records() -> TestResult {
    let engine = Engine::default();
    let cfg = simulator()?;
    engine.start("sim".into(), cfg).await?;
    tokio::task::yield_now().await;

    let first = engine.wire_state().await;
    let second = engine.wire_state().await;
    assert_eq!(first.len(), 1);
    assert!(Arc::ptr_eq(&first["sim"], &second["sim"]));

    tokio::time::advance(Duration::from_millis(25)).await;
    tokio::task::yield_now().await;
    let third = engine.wire_state().await;
    assert!(!Arc::ptr_eq(&second["sim"], &third["sim"]));

    let reset = engine.reset("sim").await?;
    assert!(reset.running);
    assert_eq!(reset.request_id, 0);
    assert_eq!(reset.successes, 0);
    let after_reset = engine.wire_state().await;
    assert!(!Arc::ptr_eq(&third["sim"], &after_reset["sim"]));

    engine.shutdown().await;
    Ok(())
}
