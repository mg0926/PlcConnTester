use crate::config::ReadFunction;
use crate::plc::PlcReadResult;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

static TX_ID_COUNTER: AtomicU16 = AtomicU16::new(1);

fn next_transaction_id() -> u16 {
    TX_ID_COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_read_request(
    tx_id: u16,
    unit_id: u8,
    func: &ReadFunction,
    address: u16,
    count: u16,
) -> [u8; 12] {
    let fc: u8 = match func {
        ReadFunction::Coils => 0x01,
        ReadFunction::HoldingRegisters => 0x03,
    };
    let [tx_hi, tx_lo] = tx_id.to_be_bytes();
    let [addr_hi, addr_lo] = address.to_be_bytes();
    let [cnt_hi, cnt_lo] = count.to_be_bytes();
    // MBAP Header (7 bytes): TxID(2), ProtocolID(2)=0, Length(2)=6, UnitID(1)
    // PDU (5 bytes): FC(1), StartAddr(2), Quantity(2)
    [
        tx_hi, tx_lo, 0x00, 0x00, 0x00, 0x06, unit_id, fc, addr_hi, addr_lo, cnt_hi, cnt_lo,
    ]
}

fn build_write_single_register_request(
    tx_id: u16,
    unit_id: u8,
    address: u16,
    value: u16,
) -> [u8; 12] {
    let [tx_hi, tx_lo] = tx_id.to_be_bytes();
    let [addr_hi, addr_lo] = address.to_be_bytes();
    let [val_hi, val_lo] = value.to_be_bytes();
    [
        tx_hi, tx_lo, 0x00, 0x00, 0x00, 0x06, unit_id, 0x06, addr_hi, addr_lo, val_hi, val_lo,
    ]
}

fn parse_read_pdu(
    expected_fc: u8,
    pdu: &[u8],
    requested_count: u16,
) -> Result<Vec<u16>, (Option<u8>, String)> {
    let Some(&fc) = pdu.first() else {
        return Err((None, "빈 PDU 응답을 수신했습니다.".into()));
    };

    if fc == (expected_fc | 0x80) {
        let exc = pdu.get(1).copied();
        let msg = match exc {
            Some(0x01) => "Modbus 예외 0x01: 지원하지 않는 Function Code".into(),
            Some(0x02) => "Modbus 예외 0x02: 잘못된 데이터 주소 (Illegal Data Address)".into(),
            Some(0x03) => "Modbus 예외 0x03: 잘못된 데이터 값 (Illegal Data Value)".into(),
            Some(0x04) => "Modbus 예외 0x04: 장비 내부 오류 (Server Device Failure)".into(),
            Some(code) => format!("Modbus 예외 코드 0x{code:02X}"),
            None => "Modbus 예외 응답 (코드 누락)".into(),
        };
        return Err((exc, msg));
    }

    if fc != expected_fc {
        return Err((
            None,
            format!("예상하지 못한 Function Code 수신: 0x{fc:02X} (기대: 0x{expected_fc:02X})"),
        ));
    }

    let Some(&byte_count) = pdu.get(1) else {
        return Err((None, "응답 바이트 길이 필드가 누락되었습니다.".into()));
    };
    let data = pdu.get(2..).unwrap_or(&[]);
    if data.len() < usize::from(byte_count) {
        return Err((None, "응답 데이터 길이가 헤더보다 짧습니다.".into()));
    }

    match expected_fc {
        0x01 => {
            let mut bits = Vec::with_capacity(usize::from(requested_count));
            for i in 0..usize::from(requested_count) {
                let byte_idx = i / 8;
                let bit_idx = i % 8;
                let val = data
                    .get(byte_idx)
                    .map(|b| u16::from((b >> bit_idx) & 1))
                    .unwrap_or(0);
                bits.push(val);
            }
            Ok(bits)
        }
        0x03 => {
            let mut regs = Vec::with_capacity(usize::from(requested_count));
            for &chunk in data[..usize::from(byte_count)].as_chunks::<2>().0 {
                regs.push(u16::from_be_bytes(chunk));
            }
            Ok(regs)
        }
        _ => Err((None, format!("지원하지 않는 읽기 FC: 0x{expected_fc:02X}"))),
    }
}

pub async fn modbus_tcp_read(
    host: &str,
    port: u16,
    unit_id: u8,
    timeout_ms: u64,
    func: &ReadFunction,
    address: u16,
    count: u16,
) -> PlcReadResult {
    let started = Instant::now();
    let dur = Duration::from_millis(timeout_ms);
    let tx_id = next_transaction_id();
    let req = build_read_request(tx_id, unit_id, func, address, count);
    let raw_tx_hex = to_hex(&req);
    let expected_fc = match func {
        ReadFunction::Coils => 0x01,
        ReadFunction::HoldingRegisters => 0x03,
    };

    // 1단계: TCP 연결
    let addr = format!("{host}:{port}");
    let mut stream = match timeout(dur, TcpStream::connect((host, port))).await {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            s
        }
        Ok(Err(e)) => {
            return PlcReadResult {
                connected: false,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("TCP 연결 실패({addr}): {e}")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
        Err(_) => {
            return PlcReadResult {
                connected: false,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("TCP 연결 타임아웃({timeout_ms}ms)")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
    };

    // 2단계: 요청 송신 및 MBAP + PDU 응답 수신
    if let Err(e) = timeout(dur, stream.write_all(&req)).await {
        return PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!("요청 송신 타임아웃: {e}")),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex: String::new(),
        };
    }

    let mut mbap = [0u8; 7];
    match timeout(dur, stream.read_exact(&mut mbap)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            return PlcReadResult {
                connected: true,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("응답 헤더 수신 실패(연결 끊김 등): {e}")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
        Err(_) => {
            return PlcReadResult {
                connected: true,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("프로토콜 응답 타임아웃({timeout_ms}ms)")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
    }

    let resp_tx_id = u16::from_be_bytes([mbap[0], mbap[1]]);
    let length = u16::from_be_bytes([mbap[4], mbap[5]]);
    let pdu_len = usize::from(length.saturating_sub(1));
    if pdu_len == 0 || pdu_len > 260 {
        return PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!("비정상 MBAP 길이 필드 수신: {length}")),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex: to_hex(&mbap),
        };
    }

    let mut pdu = vec![0u8; pdu_len];
    match timeout(dur, stream.read_exact(&mut pdu)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            return PlcReadResult {
                connected: true,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("PDU 본문 수신 실패: {e}")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: to_hex(&mbap),
            };
        }
        Err(_) => {
            return PlcReadResult {
                connected: true,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("PDU 본문 수신 타임아웃({timeout_ms}ms)")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: to_hex(&mbap),
            };
        }
    }

    let mut full_rx = Vec::with_capacity(7 + pdu.len());
    full_rx.extend_from_slice(&mbap);
    full_rx.extend_from_slice(&pdu);
    let raw_rx_hex = to_hex(&full_rx);

    if resp_tx_id != tx_id {
        return PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!(
                "Transaction ID 불일치로 지연/오염 응답 폐기 (요청: {tx_id}, 응답: {resp_tx_id})"
            )),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex,
        };
    }

    // 3단계: PDU 파싱 (예외 코드는 프로토콜 응답=true, 읽기 성공=false)
    match parse_read_pdu(expected_fc, &pdu, count) {
        Ok(values) => PlcReadResult {
            connected: true,
            protocol_responded: true,
            read_succeeded: true,
            values,
            exception_code: None,
            error: None,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex,
        },
        Err((exception_code, msg)) => PlcReadResult {
            connected: true,
            protocol_responded: true,
            read_succeeded: false,
            values: vec![],
            exception_code,
            error: Some(msg),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex,
        },
    }
}

pub async fn modbus_tcp_write_register(
    host: &str,
    port: u16,
    unit_id: u8,
    timeout_ms: u64,
    address: u16,
    value: u16,
) -> PlcReadResult {
    let started = Instant::now();
    let dur = Duration::from_millis(timeout_ms);
    let tx_id = next_transaction_id();
    let req = build_write_single_register_request(tx_id, unit_id, address, value);
    let raw_tx_hex = to_hex(&req);

    let addr = format!("{host}:{port}");
    let mut stream = match timeout(dur, TcpStream::connect((host, port))).await {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            s
        }
        Ok(Err(e)) => {
            return PlcReadResult {
                connected: false,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("TCP 연결 실패({addr}): {e}")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
        Err(_) => {
            return PlcReadResult {
                connected: false,
                protocol_responded: false,
                read_succeeded: false,
                values: vec![],
                exception_code: None,
                error: Some(format!("TCP 연결 타임아웃({timeout_ms}ms)")),
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                raw_tx_hex,
                raw_rx_hex: String::new(),
            };
        }
    };

    if let Err(e) = timeout(dur, stream.write_all(&req)).await {
        return PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!("쓰기 요청 송신 타임아웃: {e}")),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex: String::new(),
        };
    }

    let mut resp = [0u8; 12];
    match timeout(dur, stream.read_exact(&mut resp)).await {
        Ok(Ok(_)) => {
            let raw_rx_hex = to_hex(&resp);
            let fc = resp[7];
            if fc == 0x86 {
                PlcReadResult {
                    connected: true,
                    protocol_responded: true,
                    read_succeeded: false,
                    values: vec![],
                    exception_code: Some(resp[8]),
                    error: Some(format!("쓰기 예외 응답: 0x{:02X}", resp[8])),
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    raw_tx_hex,
                    raw_rx_hex,
                }
            } else if fc == 0x06 {
                PlcReadResult {
                    connected: true,
                    protocol_responded: true,
                    read_succeeded: true,
                    values: vec![value],
                    exception_code: None,
                    error: None,
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    raw_tx_hex,
                    raw_rx_hex,
                }
            } else {
                PlcReadResult {
                    connected: true,
                    protocol_responded: true,
                    read_succeeded: false,
                    values: vec![],
                    exception_code: None,
                    error: Some(format!("예상치 못한 쓰기 응답 FC: 0x{fc:02X}")),
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    raw_tx_hex,
                    raw_rx_hex,
                }
            }
        }
        Ok(Err(e)) => PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!("쓰기 응답 수신 실패: {e}")),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex: String::new(),
        },
        Err(_) => PlcReadResult {
            connected: true,
            protocol_responded: false,
            read_succeeded: false,
            values: vec![],
            exception_code: None,
            error: Some(format!("쓰기 응답 타임아웃({timeout_ms}ms)")),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            raw_tx_hex,
            raw_rx_hex: String::new(),
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parse_holding_registers_success() {
        // FC=0x03, ByteCount=4, Reg0=100(0x0064), Reg1=200(0x00C8)
        let pdu = [0x03, 0x04, 0x00, 0x64, 0x00, 0xC8];
        let vals = parse_read_pdu(0x03, &pdu, 2).unwrap();
        assert_eq!(vals, vec![100, 200]);
    }

    #[test]
    fn parse_exception_response_separates_protocol_and_read() {
        // FC=0x83 (0x03 | 0x80), Exception=0x02 (Illegal Data Address)
        let pdu = [0x83, 0x02];
        let err = parse_read_pdu(0x03, &pdu, 2).unwrap_err();
        assert_eq!(err.0, Some(0x02));
    }
}
