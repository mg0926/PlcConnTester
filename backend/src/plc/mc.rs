//! Mitsubishi MC/SLMP binary 3E, direct-connected station, Q-compatible D words.
//! MELSEC Communication Protocol Reference Manual: 3E message formats, device codes,
//! and examples of binary device access (0401/0000).
//! https://dl.mitsubishielectric.com/dl/fa/document/manual/plc/sh080008/sh080008ab.pdf
//! SLMP Reference Manual §§4.2, 5 (error information, response data, word read):
//! https://dl.mitsubishielectric.com/dl/fa/document/manual/plc/sh080956eng/sh080956engn.pdf
use super::session::{Frame, Reply};

const ROUTE: [u8; 5] = [0x00, 0xFF, 0xFF, 0x03, 0x00];
const READ_WORDS: [u8; 4] = [0x01, 0x04, 0x00, 0x00];
const ERROR_BODY: usize = 2 + 5 + 4; // end code, responding station, command/subcommand

pub(super) struct Request {
    bytes: [u8; 21],
    count: u16,
}

impl Request {
    pub(super) fn words(address: u16, count: u16, timeout_ms: u64) -> Self {
        let mut bytes = [0; 21];
        bytes[..2].copy_from_slice(&[0x50, 0]);
        bytes[2..7].copy_from_slice(&ROUTE);
        bytes[7..9].copy_from_slice(&12_u16.to_le_bytes());
        // PLC-side monitoring units are 250 ms; never send zero (unbounded).
        let timer = timeout_ms.div_ceil(250).clamp(1, u64::from(u16::MAX)) as u16;
        bytes[9..11].copy_from_slice(&timer.to_le_bytes());
        bytes[11..15].copy_from_slice(&READ_WORDS);
        bytes[15..17].copy_from_slice(&address.to_le_bytes()); // upper (third) byte is zero
        bytes[18] = 0xA8; // D, binary Q-compatible device code
        bytes[19..21].copy_from_slice(&count.to_le_bytes());
        Self { bytes, count }
    }

    fn normal_body_len(&self) -> usize {
        2 + usize::from(self.count) * 2
    }
}

impl Frame for Request {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn header_len(&self) -> usize {
        9
    }

    fn body_len(&self, h: &[u8]) -> Result<usize, String> {
        if h.len() != 9 || h[..2] != [0xD0, 0] || h[2..7] != ROUTE {
            return Err("MC 3E 응답 서브헤더 또는 목적 경로 불일치".into());
        }
        let len = usize::from(u16::from_le_bytes([h[7], h[8]]));
        if len != self.normal_body_len() && len != ERROR_BODY {
            return Err(format!("MC 3E 응답 데이터 길이 불일치: {len}"));
        }
        Ok(len)
    }

    fn decode(&self, body: &[u8]) -> Result<Reply, String> {
        let [lo, hi, data @ ..] = body else {
            return Err("MC 3E 종료 코드 누락".into());
        };
        let end = u16::from_le_bytes([*lo, *hi]);
        if end != 0 {
            // The error station (first five bytes) may differ from the request
            // destination. The command/subcommand must still identify this read.
            if body.len() != ERROR_BODY || data[5..] != READ_WORDS {
                return Err("MC 3E 오류 정보 길이 또는 명령 불일치".into());
            }
            return Ok(Reply::Exception(
                end,
                format!("MC 3E 종료 코드 0x{end:04X}"),
            ));
        }
        if body.len() != self.normal_body_len() {
            return Err("MC 3E D 워드 개수 불일치".into());
        }
        Ok(Reply::Values(
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|&word| u16::from_le_bytes(word))
                .collect(),
        ))
    }
}
