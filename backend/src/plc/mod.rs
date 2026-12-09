mod mc;
pub mod modbus;
mod session;
#[cfg(test)]
mod tests;

use crate::config::{validate_timeout, PlcTestConfig, ReadFunction};
use serde::{Deserialize, Serialize};
use session::{connect, Session};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use tokio::{net::TcpStream, time::Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlcReadResult {
    /// 1단계: 전송 연결 성립 여부 (내장 장비는 논리 연결)
    pub connected: bool,
    /// 2단계: PLC 프로토콜 응답 프레임 수신 여부 (장비 예외 코드 응답 포함)
    pub protocol_responded: bool,
    /// 3단계: 데이터 읽기(또는 쓰기) 정상 성공 여부
    pub read_succeeded: bool,
    pub values: Vec<u16>,
    pub exception_code: Option<u16>,
    pub error: Option<String>,
    pub elapsed_ms: u64,
    pub raw_tx_hex: String,
    pub raw_rx_hex: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wire {
    Modbus,
    Mc3e,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Tcp(SocketAddr, Wire),
    Simulator(u32),
}

impl Target {
    fn for_config(cfg: &PlcTestConfig) -> Result<Self, String> {
        let wire = match (cfg.interface.as_str(), cfg.protocol.as_str()) {
            ("Internal", "Seeded simulator") => return Ok(Self::Simulator(cfg.seed)),
            ("Ethernet", "Modbus TCP") => Wire::Modbus,
            ("Ethernet", "MC" | "SLMP") if cfg.vendor == "Mitsubishi Electric"
                && (cfg.series.starts_with("MELSEC-Q / L / QnA (Ethernet)")
                    || cfg.series.starts_with("MELSEC iQ-F")) => {
                if cfg.read_function != ReadFunction::HoldingRegisters {
                    return Err("MC 3E는 D 워드(holding_registers) 블록 읽기만 지원합니다.".into());
                }
                Wire::Mc3e
            }
            _ => return Err("지원 읽기 드라이버: Ethernet / Modbus TCP, Mitsubishi MC/SLMP 바이너리 3E D 워드, 내장 시뮬레이터.".into()),
        };
        let ip: IpAddr = cfg.host.parse().map_err(|_| "유효하지 않은 PLC IP 주소")?;
        if cfg.port == 0 {
            return Err("PLC TCP 포트는 0일 수 없습니다.".into());
        }
        Ok(Self::Tcp(SocketAddr::new(ip, cfg.port), wire))
    }
}

fn validate_poll(cfg: &PlcTestConfig) -> Result<(), String> {
    validate_timeout(cfg.timeout_ms).map_err(|e| e.to_string())?;
    if !(1..=125).contains(&cfg.count) || cfg.address.checked_add(cfg.count - 1).is_none() {
        return Err("잘못된 PLC 읽기 주소 범위 또는 개수".into());
    }
    Ok(())
}

impl PlcReadResult {
    fn failure(error: String) -> Self {
        Self {
            error: Some(error),
            ..Self::default()
        }
    }
}

/// One owner per device. The mutable borrow serializes polls; a dropped read
/// future can never leave a partially consumed response in `session`.
pub struct Driver {
    target: Target,
    session: Session<TcpStream>,
    next_transaction: u16,
    sample: u32,
}

impl Driver {
    pub fn new(cfg: &PlcTestConfig) -> Result<Self, String> {
        let target = Target::for_config(cfg)?;
        validate_poll(cfg)?;
        Ok(Self {
            target,
            session: Session::new(),
            next_transaction: 1,
            sample: 0,
        })
    }

    pub async fn read(&mut self, cfg: &PlcTestConfig) -> PlcReadResult {
        let start = Instant::now();
        match Target::for_config(cfg).and_then(|target| {
            if target != self.target {
                return Err("장비 변경 후에는 새 드라이버가 필요합니다.".into());
            }
            validate_poll(cfg)
        }) {
            Ok(()) => (),
            Err(error) => return PlcReadResult::failure(error),
        }
        let timeout = Duration::from_millis(cfg.timeout_ms);
        match self.target {
            Target::Tcp(addr, Wire::Modbus) => {
                let request = modbus::Request::read(self.next_transaction, cfg);
                self.next_transaction = self.next_transaction.wrapping_add(1);
                self.session
                    .poll(&request, start, timeout, connect(addr))
                    .await
            }
            Target::Tcp(addr, Wire::Mc3e) => {
                let request = mc::Request::words(cfg.address, cfg.count, cfg.timeout_ms);
                self.session
                    .poll(&request, start, timeout, connect(addr))
                    .await
            }
            Target::Simulator(seed) => {
                // Scenario v1: deterministic values indexed by seed, poll number and
                // absolute address. No TCP frames, wall-clock entropy or shared RNG.
                let values = (0..cfg.count)
                    .map(|offset| {
                        let mut x = seed
                            ^ self.sample.wrapping_mul(0x9E37_79B9)
                            ^ u32::from(cfg.address + offset).wrapping_mul(0x85EB_CA6B);
                        x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
                        x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
                        let word = (x ^ (x >> 16)) as u16;
                        match cfg.read_function {
                            ReadFunction::Coils => word & 1,
                            ReadFunction::HoldingRegisters => word,
                        }
                    })
                    .collect();
                self.sample = self.sample.wrapping_add(1);
                // In-process scenario v1 completes in its submission tick. An
                // OS preemption must not change its latency or terminal verdict.
                PlcReadResult {
                    connected: true,
                    protocol_responded: true,
                    read_succeeded: true,
                    values,
                    elapsed_ms: 0,
                    ..Default::default()
                }
            }
        }
    }
}
