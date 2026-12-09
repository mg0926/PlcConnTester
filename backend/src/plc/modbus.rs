//! Modbus Application Protocol V1.1b3 §§6.1, 6.3, 6.6, 7 and TCP/IP MBAP:
//! https://www.modbus.org/file/secure/modbusprotocolspecification.pdf
//! https://www.modbus.org/file/secure/messagingimplementationguide.pdf
use super::{
    session::{connect, Frame, Reply, Session},
    PlcReadResult,
};
use crate::config::{PlcTestConfig, ReadFunction};
use std::{
    sync::atomic::{AtomicU16, Ordering},
    time::Duration,
};
use tokio::time::Instant;

pub(super) struct Request([u8; 12]);

impl Request {
    fn new(tx: u16, unit: u8, fc: u8, address: u16, argument: u16) -> Self {
        let [th, tl] = tx.to_be_bytes();
        let [ah, al] = address.to_be_bytes();
        let [vh, vl] = argument.to_be_bytes();
        Self([th, tl, 0, 0, 0, 6, unit, fc, ah, al, vh, vl])
    }

    pub(super) fn read(tx: u16, cfg: &PlcTestConfig) -> Self {
        let fc = match cfg.read_function {
            ReadFunction::Coils => 1,
            ReadFunction::HoldingRegisters => 3,
        };
        Self::new(tx, cfg.unit_id, fc, cfg.address, cfg.count)
    }
}

impl Frame for Request {
    fn bytes(&self) -> &[u8] {
        &self.0
    }
    fn header_len(&self) -> usize {
        7
    }

    fn body_len(&self, h: &[u8]) -> Result<usize, String> {
        if h.len() != 7 || h[..4] != self.0[..4] || h[6] != self.0[6] {
            return Err("Modbus TCP 거래 ID, 프로토콜 ID 또는 Unit ID 불일치".into());
        }
        let len = u16::from_be_bytes([h[4], h[5]]);
        if !(3..=254).contains(&len) {
            return Err(format!("비정상 Modbus TCP MBAP 길이: {len}"));
        }
        Ok(usize::from(len - 1))
    }

    fn decode(&self, body: &[u8]) -> Result<Reply, String> {
        let fc = self.0[7];
        if let [exception_fc, code] = body {
            if *exception_fc == fc | 0x80 && *code != 0 {
                return Ok(Reply::Exception(
                    u16::from(*code),
                    format!("Modbus 예외 코드 0x{code:02X}"),
                ));
            }
        }
        let argument = u16::from_be_bytes([self.0[10], self.0[11]]);
        if fc == 6 {
            if body != &self.0[7..] {
                return Err("Modbus 쓰기 에코 불일치".into());
            }
            return Ok(Reply::Values(vec![argument]));
        }
        let [received_fc, byte_count, data @ ..] = body else {
            return Err("Modbus 응답 PDU 누락".into());
        };
        if *received_fc != fc || usize::from(*byte_count) != data.len() {
            return Err("Modbus 응답 기능 코드 또는 바이트 수 불일치".into());
        }
        let count = usize::from(argument);
        match fc {
            1 if data.len() == count.div_ceil(8) => {
                let rem = count % 8;
                if rem != 0 && data.last().is_some_and(|last| last >> rem != 0) {
                    return Err("Modbus 코일 응답 패딩 비트 오류".into());
                }
                Ok(Reply::Values(
                    (0..count)
                        .map(|i| u16::from((data[i / 8] >> (i % 8)) & 1))
                        .collect(),
                ))
            }
            3 if data.len() == count * 2 => Ok(Reply::Values(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&word| u16::from_be_bytes(word))
                    .collect(),
            )),
            _ => Err("Modbus 응답 데이터 개수 불일치".into()),
        }
    }
}

// Legacy one-shot write endpoint; no polling driver can issue this request.
pub async fn modbus_tcp_write_register(
    host: &str,
    port: u16,
    unit_id: u8,
    timeout_ms: u64,
    address: u16,
    value: u16,
) -> PlcReadResult {
    static WRITE_ID: AtomicU16 = AtomicU16::new(1);
    let start = Instant::now();
    let request = Request::new(
        WRITE_ID.fetch_add(1, Ordering::Relaxed),
        unit_id,
        6,
        address,
        value,
    );
    Session::new()
        .poll(
            &request,
            start,
            Duration::from_millis(timeout_ms),
            connect((host, port)),
        )
        .await
}
