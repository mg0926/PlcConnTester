#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use session::{Frame, Reply};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

mod comm;

fn config(wire: Wire) -> PlcTestConfig {
    let mut cfg: PlcTestConfig = serde_json::from_value(serde_json::json!({
        "name":"test", "vendor":"Simulator", "series":"Mock Modbus TCP Server",
        "interface":"Ethernet", "protocol":"Modbus TCP", "host":"127.0.0.1",
        "port":5020, "address":0x1234, "count":2, "unit_id":17, "timeout_ms":1000
    }))
    .unwrap();
    if wire == Wire::Mc3e {
        cfg.vendor = "Mitsubishi Electric".into();
        cfg.series = "MELSEC-Q / L / QnA (Ethernet)".into();
        cfg.protocol = "MC".into();
    }
    cfg
}

fn mc_response(body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xD0, 0, 0, 0xFF, 0xFF, 3, 0];
    bytes.extend_from_slice(&(body.len() as u16).to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

fn mb_response(tx: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = tx.to_be_bytes().to_vec();
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&(1 + body.len() as u16).to_be_bytes());
    bytes.push(17);
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn mc_is_exactly_the_supported_profile_and_word_encoding() {
    let mut cfg = config(Wire::Mc3e);
    for (vendor, series, interface, protocol) in [
        ("Panasonic", "MELSEC iQ-F", "Ethernet", "MC"),
        (
            "Mitsubishi Electric",
            "MELSEC-F (Ethernet 지원 모듈)",
            "Ethernet",
            "MC",
        ),
        (
            "Mitsubishi Electric",
            "MELSEC-Q / L / QnA (시리얼 지원 모듈)",
            "Ethernet",
            "MC",
        ),
        (
            "Mitsubishi Electric",
            "MELSEC iQ-F",
            "Ethernet",
            "MC A 호환 1E",
        ),
        ("Mitsubishi Electric", "MELSEC iQ-F", "Serial", "MC"),
    ] {
        let invalid = PlcTestConfig {
            vendor: vendor.into(),
            series: series.into(),
            interface: interface.into(),
            protocol: protocol.into(),
            ..cfg.clone()
        };
        assert!(Driver::new(&invalid).err().unwrap().contains("Modbus TCP"));
    }
    cfg.series = "MELSEC iQ-F(FX5) / iQ-R / iQ-L".into();
    cfg.protocol = "SLMP".into();
    assert!(Driver::new(&cfg).is_ok());
    cfg.read_function = ReadFunction::Coils;
    assert!(Driver::new(&cfg).is_err());
    let request = mc::Request::words(0x1234, 2, 251);
    assert_eq!(
        request.bytes(),
        &[0x50, 0, 0, 0xFF, 0xFF, 3, 0, 12, 0, 2, 0, 1, 4, 0, 0, 0x34, 0x12, 0, 0xA8, 2, 0]
    );
}

#[test]
fn strict_modbus_identity_body_and_coil_padding() {
    let mut cfg = config(Wire::Modbus);
    let r = modbus::Request::read(0x1234, &cfg);
    let valid = mb_response(0x1234, &[3, 4, 0, 1, 0xAB, 0xCD]);
    assert_eq!(r.body_len(&valid[..7]).unwrap(), 6);
    for i in [0, 1, 2, 3, 6] {
        let mut bad = valid.clone();
        bad[i] ^= 1;
        assert!(r.body_len(&bad[..7]).is_err());
    }
    for n in [0_u16, 1, 2, 255, u16::MAX] {
        let mut bad = valid.clone();
        bad[4..6].copy_from_slice(&n.to_be_bytes());
        assert!(r.body_len(&bad[..7]).is_err());
    }
    for bad in [
        &[0x83][..],
        &[0x83, 2, 0],
        &[0x83, 0],
        &[0x81, 2],
        &[1, 1, 0],
        &[3, 2, 1, 2],
        &[3, 4, 1, 2],
        &[3, 3, 1, 2, 3],
        &[3, 4, 1, 2, 3, 4, 5],
    ] {
        assert!(r.decode(bad).is_err(), "{bad:X?}");
    }
    cfg.read_function = ReadFunction::Coils;
    cfg.count = 9;
    let r = modbus::Request::read(1, &cfg);
    assert!(
        matches!(r.decode(&[1, 2, 0b0101_0101, 1]), Ok(Reply::Values(v)) if v == [1,0,1,0,1,0,1,0,1])
    );
    assert!(r.decode(&[1, 1, 0xFF]).is_err());
    assert!(r.decode(&[1, 2, 0, 0x80]).is_err());
}

#[test]
fn strict_mc_route_end_code_and_lengths() {
    let r = mc::Request::words(0, 2, 1000);
    let reply = mc_response(&[0, 0, 0x34, 0x12, 0x78, 0x56]);
    for i in 0..9 {
        let mut bad = reply.clone();
        bad[i] ^= 1;
        assert!(r.body_len(&bad[..9]).is_err());
    }
    assert!(r.decode(&[0, 0, 1, 0]).is_err());
    assert!(r.decode(&[0x51, 0xC0]).is_err()); // missing mandatory error information
    assert!(r
        .decode(&[0x51, 0xC0, 0, 0xFF, 0xFF, 3, 0, 2, 4, 0, 0])
        .is_err());
}

// Exercise the public driver with a real loopback TCP stream. A valid exception
// keeps the first connection; a truncated frame must force the next accept.
#[tokio::test]
async fn tcp_session_reuse_quarantine_and_recovery() {
    for wire in [Wire::Modbus, Wire::Mc3e] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = config(wire);
        cfg.port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let mut socket = listener.accept().await.unwrap().0;
            for poll in 1..=4 {
                if poll == 4 {
                    socket = listener.accept().await.unwrap().0;
                }
                let expected = match wire {
                    Wire::Mc3e => vec![
                        0x50, 0, 0, 0xFF, 0xFF, 3, 0, 12, 0, 4, 0, 1, 4, 0, 0, 0x34, 0x12, 0, 0xA8,
                        2, 0,
                    ],
                    Wire::Modbus => vec![0, poll, 0, 0, 0, 6, 17, 3, 0x12, 0x34, 0, 2],
                };
                let mut sent = vec![0; expected.len()];
                socket.read_exact(&mut sent).await.unwrap();
                assert_eq!(sent, expected);
                let mut reply = match (wire, poll) {
                    (Wire::Mc3e, 1) => mc_response(&[0x51, 0xC0, 0, 0xFF, 0xFF, 3, 0, 1, 4, 0, 0]),
                    (Wire::Mc3e, _) => mc_response(&[0, 0, 0x34, 0x12, 0x78, 0x56]),
                    (Wire::Modbus, 1) => mb_response(poll.into(), &[0x83, 2]),
                    (Wire::Modbus, _) => mb_response(poll.into(), &[3, 4, 0x12, 0x34, 0x56, 0x78]),
                };
                if poll == 3 {
                    reply.pop();
                }
                socket.write_all(&reply[..3]).await.unwrap();
                socket.write_all(&reply[3..]).await.unwrap();
                if poll == 3 {
                    socket.shutdown().await.unwrap();
                }
            }
        });
        let mut driver = Driver::new(&cfg).unwrap();
        let error = driver.read(&cfg).await;
        assert!(error.connected && error.protocol_responded && !error.read_succeeded);
        assert_eq!(
            error.exception_code,
            Some(if wire == Wire::Mc3e { 0xC051 } else { 2 })
        );
        assert_eq!(driver.read(&cfg).await.values, [0x1234, 0x5678]);
        let truncated = driver.read(&cfg).await;
        assert!(truncated.connected && !truncated.protocol_responded && !truncated.read_succeeded);
        assert!(truncated.exception_code.is_none() && !truncated.raw_rx_hex.is_empty());
        assert_eq!(driver.read(&cfg).await.values, [0x1234, 0x5678]);
        server.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn sim_01_seeded_driver_replays_values_without_a_socket() {
    let mut cfg = config(Wire::Modbus);
    cfg.interface = "Internal".into();
    cfg.protocol = "Seeded simulator".into();
    cfg.host.clear();
    cfg.port = 0;
    for kind in [ReadFunction::Coils, ReadFunction::HoldingRegisters] {
        cfg.read_function = kind.clone();
        cfg.count = 32;
        let mut traces = Vec::new();
        for seed in [42, 42, 0, u32::MAX] {
            cfg.seed = seed;
            let mut driver = Driver::new(&cfg).unwrap();
            let mut trace = Vec::new();
            for _ in 0..4 {
                let res = driver.read(&cfg).await;
                assert!(res.connected && res.protocol_responded && res.read_succeeded);
                assert!(res.raw_tx_hex.is_empty() && res.raw_rx_hex.is_empty());
                assert_eq!(res.values.len(), 32);
                if kind == ReadFunction::Coils {
                    assert!(res.values.iter().all(|v| *v <= 1));
                }
                trace.push(res.values);
            }
            assert_ne!(trace[0], trace[1]);
            traces.push(trace);
        }
        assert_eq!(traces[0], traces[1]);
        assert_ne!(traces[0], traces[2]);
        assert_ne!(traces[0], traces[3]);
    }
}
