use super::*;
use serde_json::json;

fn v1_config() -> Result<PlcTestConfig, serde_json::Error> {
    serde_json::from_value(json!({
        "name":"가상 PLC", "vendor":"Simulator", "series":"Mock Modbus TCP Server",
        "cpu_or_module":"mock_plc_server.py", "interface":"Ethernet", "protocol":"Modbus TCP",
        "host":"127.0.0.1", "port":5020, "address":0, "count":5
    }))
}

#[test]
fn migration_is_idempotent_and_rejects_unknown_selections_and_versions(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut cfg = v1_config()?.normalized()?;
    assert_eq!(cfg.schema_version, 2);
    assert_eq!((cfg.poll_interval_ms, cfg.seed), (100, 1));
    assert_eq!(cfg.normalized()?, cfg);
    assert!(serde_json::to_value(&cfg)?.get("cpu_or_module").is_none());
    cfg.schema_version = 3;
    assert!(cfg.normalized().is_err());
    cfg.schema_version = 2;
    cfg.module = "Cnet".into();
    assert!(cfg.normalized().is_err());
    Ok(())
}

#[test]
fn polling_options_round_trip_and_reject_invalid_periods() -> Result<(), Box<dyn std::error::Error>>
{
    let mut cfg = v1_config()?.normalized()?;
    for (period, seed) in [(10, 0), (60000, u32::MAX)] {
        cfg.poll_interval_ms = period;
        cfg.seed = seed;
        let reopened: PlcTestConfig = toml::from_str(&toml::to_string(&cfg)?)?;
        assert_eq!(reopened.normalized()?, cfg);
    }
    for period in [0, 9, 60001] {
        cfg.poll_interval_ms = period;
        assert!(cfg.normalized().is_err());
    }
    Ok(())
}

#[test]
fn rejects_invalid_ip_port_timeout_and_address_range() -> Result<(), Box<dyn std::error::Error>> {
    for host in ["localhost", "300.1.1.1", "127.0.0.1:502", ""] {
        assert!(validate_tcp(host, 502).is_err());
    }
    for host in ["127.0.0.1", "::1"] {
        validate_tcp(host, u16::MAX)?;
    }
    assert!(validate_tcp("::1", 0).is_err());
    for port in [-1, 65536] {
        let mut raw = serde_json::to_value(v1_config()?.normalized()?)?;
        raw["port"] = json!(port);
        assert!(serde_json::from_value::<PlcTestConfig>(raw).is_err());
    }
    let mut cfg = v1_config()?;
    cfg.address = u16::MAX;
    assert!(cfg.normalized().is_err());
    cfg.count = 1;
    cfg.normalized()?;
    cfg.timeout_ms = 0;
    assert!(cfg.normalized().is_err());
    Ok(())
}

#[test]
fn serial_validates_active_connection_only() -> Result<(), Box<dyn std::error::Error>> {
    let old: PlcTestConfig = serde_json::from_value(json!({
        "name":"LS", "vendor":"LS ELECTRIC", "series":"XGB + Cnet", "cpu_or_module":"Cnet",
        "interface":"Serial", "protocol":"Modbus RTU", "address":1, "count":1
    }))?;
    let mut cfg = old.normalized()?;
    assert_eq!((&*cfg.serial_port, cfg.baudrate), ("COM1", 9600));
    for port in ["", "COM0", "COM-1", "COM1x", "tty1"] {
        cfg.serial_port = port.into();
        assert!(cfg.normalized().is_err());
    }
    cfg.serial_port = "com10".into();
    assert_eq!(cfg.normalized()?.serial_port, "COM10");
    cfg.baudrate = 0;
    assert!(cfg.normalized().is_err());
    cfg.baudrate = 115200;
    for unit in [0, 248, 255] {
        cfg.unit_id = unit;
        assert!(cfg.normalized().is_err());
    }
    Ok(())
}
