pub mod modbus;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlcReadResult {
    /// 1단계: TCP/시리얼 연결 성립 여부
    pub connected: bool,
    /// 2단계: PLC 프로토콜 응답 프레임 수신 여부 (장비 예외 코드 응답 포함)
    pub protocol_responded: bool,
    /// 3단계: 데이터 읽기(또는 쓰기) 정상 성공 여부
    pub read_succeeded: bool,
    pub values: Vec<u16>,
    pub exception_code: Option<u8>,
    pub error: Option<String>,
    pub elapsed_ms: u64,
    pub raw_tx_hex: String,
    pub raw_rx_hex: String,
}
