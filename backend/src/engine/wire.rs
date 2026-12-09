//! Fixed-layout Little-Endian binary telemetry framing (`PLCS` v1).
//!
//! Layout guarantees:
//! - Common header: 48 bytes (8-byte aligned).
//! - Each device record: 104-byte fixed header + `u16` LE value arrays + UTF-8
//!   strings + zero padding to an 8-byte boundary.
//! - Because header and every record are 8-byte aligned, every `u16` array
//!   starts on an even byte offset so JavaScript `Uint16Array` / `DataView`
//!   can read register values directly without alignment errors.

use super::{Phase, Quality, Snapshot};
use std::sync::Arc;
#[cfg(test)]
use thiserror::Error;

pub const MAGIC: [u8; 4] = *b"PLCS";
pub const PROTOCOL_VERSION: u8 = 1;
pub const ENDIAN_LE: u8 = 1;

pub const HEADER_LEN: usize = 48;
pub const RECORD_HEADER_LEN: usize = 104;

pub const FRAME_FULL_SNAPSHOT: u8 = 1;
pub const FRAME_DELTA: u8 = 2;

pub const RECORD_OP_UPSERT: u8 = 1;
#[cfg(test)]
pub const RECORD_OP_REMOVE: u8 = 2;

pub const HEADER_FLAG_LEASE_ACTIVE: u8 = 1 << 0;
pub const HEADER_FLAG_QUEUE_DROPPED: u8 = 1 << 1;

pub const STATUS_RUNNING: u8 = 1 << 0;
pub const STATUS_IN_FLIGHT: u8 = 1 << 1;
pub const STATUS_HAS_LAST: u8 = 1 << 2;
pub const STATUS_CONNECTED: u8 = 1 << 3;
pub const STATUS_PROTOCOL_RESPONDED: u8 = 1 << 4;
pub const STATUS_READ_SUCCEEDED: u8 = 1 << 5;
pub const STATUS_HAS_EXCEPTION: u8 = 1 << 6;
pub const STATUS_HAS_LAST_SUCCESS: u8 = 1 << 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    FullSnapshot,
    Delta,
}

impl FrameType {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::FullSnapshot => FRAME_FULL_SNAPSHOT,
            Self::Delta => FRAME_DELTA,
        }
    }

    #[cfg(test)]
    pub fn from_u8(v: u8) -> Result<Self, WireError> {
        match v {
            FRAME_FULL_SNAPSHOT => Ok(Self::FullSnapshot),
            FRAME_DELTA => Ok(Self::Delta),
            other => Err(WireError::InvalidFrameType(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub frame_type: FrameType,
    pub lease_active: bool,
    pub negotiated_hz: u16,
    pub seq: u64,
    pub server_ts_ms: u64,
    pub queue_capacity: u32,
    pub queue_peak: u32,
    pub queue_dropped: u64,
}

#[cfg(test)]
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WireError {
    #[error("프레임이 최소 헤더 길이(48바이트)보다 짧습니다: {0}")]
    TooShort(usize),
    #[error("매직 바이트가 일치하지 않습니다.")]
    BadMagic,
    #[error("지원하지 않는 바이너리 패킷 버전입니다: {0}")]
    UnsupportedVersion(u8),
    #[error("지원하지 않는 바이트 순서(endian)입니다: {0}")]
    UnsupportedEndian(u8),
    #[error("알 수 없는 프레임 타입입니다: {0}")]
    InvalidFrameType(u8),
    #[error("유효하지 않은 협상 주사율(Hz)입니다: {0}")]
    InvalidHz(u16),
    #[error("페이로드 길이가 실제 프레임 크기와 일치하지 않습니다 (선언: {declared}, 실제: {actual})")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("레코드 데이터가 프레임 경계를 초과했습니다.")]
    TruncatedRecord,
    #[error("잘못된 레코드 연산 코드입니다: {0}")]
    InvalidRecordOp(u8),
    #[error("잘못된 Phase 값입니다: {0}")]
    InvalidPhase(u8),
    #[error("잘못된 Quality 값입니다: {0}")]
    InvalidQuality(u8),
    #[error("레코드 문자열이 유효한 UTF-8이 아닙니다.")]
    InvalidUtf8,
    #[error("정렬 패딩 바이트가 0이 아닙니다.")]
    NonZeroPadding,
    #[error("레코드 디코딩 후 남은 잔여 바이트가 있습니다: {0}")]
    TrailingBytes(usize),
}

fn phase_to_u8(phase: Phase) -> u8 {
    match phase {
        Phase::Starting => 0,
        Phase::Polling => 1,
        Phase::Backoff => 2,
        Phase::Stopped => 3,
    }
}

fn quality_to_u8(quality: Quality) -> u8 {
    match quality {
        Quality::Init => 0,
        Quality::Good => 1,
        Quality::DisconnectedStale => 2,
        Quality::DeviceError => 3,
        Quality::Stopped => 4,
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &[u8] {
    if s.len() <= max_bytes {
        return s.as_bytes();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s.as_bytes()[..end]
}

fn clamped_u16_len(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

/// Encode a single device `Snapshot` into an 8-byte aligned binary record.
pub(crate) fn record(s: &Snapshot) -> Vec<u8> {
    let id_bytes = truncate_utf8(&s.id, usize::from(u16::MAX));
    let name_bytes = truncate_utf8(&s.name, usize::from(u16::MAX));
    let proto_bytes = truncate_utf8(&s.protocol, usize::from(u16::MAX));

    let (
        has_last,
        connected,
        protocol_responded,
        read_succeeded,
        exc_code,
        error_str,
        elapsed_ms,
        cur_values,
        tx_hex,
        rx_hex,
    ) = match &s.last {
        Some(last) => (
            true,
            last.connected,
            last.protocol_responded,
            last.read_succeeded,
            last.exception_code,
            last.error.as_deref().unwrap_or(""),
            last.elapsed_ms,
            last.values.as_slice(),
            last.raw_tx_hex.as_str(),
            last.raw_rx_hex.as_str(),
        ),
        None => (false, false, false, false, None, "", 0, &[][..], "", ""),
    };

    let error_bytes = truncate_utf8(error_str, 1024);
    let tx_bytes = truncate_utf8(tx_hex, 1024);
    let rx_bytes = truncate_utf8(rx_hex, 1024);

    let (recent_at, recent_req, recent_msg) = match s.logs.back() {
        Some(ev) => (ev.at_ms, ev.request_id, truncate_utf8(&ev.message, 512)),
        None => (0, 0, &[][..]),
    };

    let last_vals = &s.last_values[..s.last_values.len().min(usize::from(u16::MAX))];
    let cur_vals = &cur_values[..cur_values.len().min(usize::from(u16::MAX))];

    let mut status_flags = 0u8;
    if s.running {
        status_flags |= STATUS_RUNNING;
    }
    if s.in_flight {
        status_flags |= STATUS_IN_FLIGHT;
    }
    if has_last {
        status_flags |= STATUS_HAS_LAST;
    }
    if connected {
        status_flags |= STATUS_CONNECTED;
    }
    if protocol_responded {
        status_flags |= STATUS_PROTOCOL_RESPONDED;
    }
    if read_succeeded {
        status_flags |= STATUS_READ_SUCCEEDED;
    }
    if exc_code.is_some() {
        status_flags |= STATUS_HAS_EXCEPTION;
    }
    if s.last_success_ms.is_some() {
        status_flags |= STATUS_HAS_LAST_SUCCESS;
    }

    let raw_len = RECORD_HEADER_LEN
        + last_vals.len() * 2
        + cur_vals.len() * 2
        + id_bytes.len()
        + name_bytes.len()
        + proto_bytes.len()
        + error_bytes.len()
        + recent_msg.len()
        + tx_bytes.len()
        + rx_bytes.len();
    let pad = (8 - (raw_len % 8)) % 8;

    let mut out = Vec::with_capacity(raw_len + pad);
    out.extend_from_slice(&s.revision.to_le_bytes()); // 0..8
    out.extend_from_slice(&s.request_id.to_le_bytes()); // 8..16
    out.extend_from_slice(&s.successes.to_le_bytes()); // 16..24
    out.extend_from_slice(&s.failures.to_le_bytes()); // 24..32
    out.extend_from_slice(&s.last_success_ms.unwrap_or(0).to_le_bytes()); // 32..40
    out.extend_from_slice(&elapsed_ms.to_le_bytes()); // 40..48
    out.extend_from_slice(&s.logs_dropped.to_le_bytes()); // 48..56
    out.extend_from_slice(&recent_at.to_le_bytes()); // 56..64
    out.extend_from_slice(&recent_req.to_le_bytes()); // 64..72
    out.extend_from_slice(&u32::try_from(s.poll_interval_ms).unwrap_or(u32::MAX).to_le_bytes()); // 72..76
    out.extend_from_slice(&u32::try_from(s.backoff_ms).unwrap_or(u32::MAX).to_le_bytes()); // 76..80
    out.push(RECORD_OP_UPSERT); // 80
    out.push(phase_to_u8(s.phase)); // 81
    out.push(quality_to_u8(s.quality)); // 82
    out.push(status_flags); // 83
    out.extend_from_slice(&exc_code.unwrap_or(0).to_le_bytes()); // 84..86
    out.extend_from_slice(&clamped_u16_len(id_bytes.len()).to_le_bytes()); // 86..88
    out.extend_from_slice(&clamped_u16_len(name_bytes.len()).to_le_bytes()); // 88..90
    out.extend_from_slice(&clamped_u16_len(proto_bytes.len()).to_le_bytes()); // 90..92
    out.extend_from_slice(&clamped_u16_len(error_bytes.len()).to_le_bytes()); // 92..94
    out.extend_from_slice(&clamped_u16_len(last_vals.len()).to_le_bytes()); // 94..96
    out.extend_from_slice(&clamped_u16_len(cur_vals.len()).to_le_bytes()); // 96..98
    out.extend_from_slice(&clamped_u16_len(recent_msg.len()).to_le_bytes()); // 98..100
    out.extend_from_slice(&clamped_u16_len(tx_bytes.len()).to_le_bytes()); // 100..102
    out.extend_from_slice(&clamped_u16_len(rx_bytes.len()).to_le_bytes()); // 102..104

    for &v in last_vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for &v in cur_vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(id_bytes);
    out.extend_from_slice(name_bytes);
    out.extend_from_slice(proto_bytes);
    out.extend_from_slice(error_bytes);
    out.extend_from_slice(recent_msg);
    out.extend_from_slice(tx_bytes);
    out.extend_from_slice(rx_bytes);
    out.resize(raw_len + pad, 0);
    out
}

/// Encode a complete fixed-header binary frame from pre-encoded device records.
pub(crate) fn encode_frame(meta: FrameMeta, records: &[Arc<[u8]>]) -> Vec<u8> {
    let payload_len: usize = records.iter().map(|r| r.len()).sum();
    let payload_len_u32 = u32::try_from(payload_len).unwrap_or(u32::MAX);
    let record_count = u16::try_from(records.len()).unwrap_or(u16::MAX);

    let mut flags = 0u8;
    if meta.lease_active {
        flags |= HEADER_FLAG_LEASE_ACTIVE;
    }
    if meta.queue_dropped > 0 {
        flags |= HEADER_FLAG_QUEUE_DROPPED;
    }

    let mut buf = Vec::with_capacity(HEADER_LEN + payload_len);
    buf.extend_from_slice(&MAGIC); // 0..4
    buf.push(PROTOCOL_VERSION); // 4
    buf.push(meta.frame_type.as_u8()); // 5
    buf.push(ENDIAN_LE); // 6
    buf.push(flags); // 7
    buf.extend_from_slice(&payload_len_u32.to_le_bytes()); // 8..12
    buf.extend_from_slice(&meta.negotiated_hz.to_le_bytes()); // 12..14
    buf.extend_from_slice(&record_count.to_le_bytes()); // 14..16
    buf.extend_from_slice(&meta.seq.to_le_bytes()); // 16..24
    buf.extend_from_slice(&meta.server_ts_ms.to_le_bytes()); // 24..32
    buf.extend_from_slice(&meta.queue_capacity.to_le_bytes()); // 32..36
    buf.extend_from_slice(&meta.queue_peak.to_le_bytes()); // 36..40
    buf.extend_from_slice(&meta.queue_dropped.to_le_bytes()); // 40..48

    for rec in records.iter().take(usize::from(record_count)) {
        buf.extend_from_slice(rec);
    }
    buf
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DecodedRecord {
    pub revision: u64,
    pub request_id: u64,
    pub successes: u64,
    pub failures: u64,
    pub last_success_ms: Option<u64>,
    pub last_elapsed_ms: u64,
    pub logs_dropped: u64,
    pub recent_log_at_ms: u64,
    pub recent_log_req_id: u64,
    pub poll_interval_ms: u32,
    pub backoff_ms: u32,
    pub record_op: u8,
    pub phase: u8,
    pub quality: u8,
    pub status_flags: u8,
    pub exception_code: Option<u16>,
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub error: Option<String>,
    pub last_values: Vec<u16>,
    pub cur_values: Vec<u16>,
    pub recent_log: Option<String>,
    pub raw_tx_hex: String,
    pub raw_rx_hex: String,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DecodedFrame {
    pub frame_type: FrameType,
    pub flags: u8,
    pub negotiated_hz: u16,
    pub seq: u64,
    pub server_ts_ms: u64,
    pub queue_capacity: u32,
    pub queue_peak: u32,
    pub queue_dropped: u64,
    pub records: Vec<DecodedRecord>,
}

#[cfg(test)]
fn read_u16_le(slice: &[u8], off: usize) -> Result<u16, WireError> {
    let bytes: [u8; 2] = slice
        .get(off..off + 2)
        .ok_or(WireError::TruncatedRecord)?
        .try_into()
        .map_err(|_| WireError::TruncatedRecord)?;
    Ok(u16::from_le_bytes(bytes))
}

#[cfg(test)]
fn read_u32_le(slice: &[u8], off: usize) -> Result<u32, WireError> {
    let bytes: [u8; 4] = slice
        .get(off..off + 4)
        .ok_or(WireError::TruncatedRecord)?
        .try_into()
        .map_err(|_| WireError::TruncatedRecord)?;
    Ok(u32::from_le_bytes(bytes))
}

#[cfg(test)]
fn read_u64_le(slice: &[u8], off: usize) -> Result<u64, WireError> {
    let bytes: [u8; 8] = slice
        .get(off..off + 8)
        .ok_or(WireError::TruncatedRecord)?
        .try_into()
        .map_err(|_| WireError::TruncatedRecord)?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
pub(crate) fn decode_frame(bytes: &[u8]) -> Result<DecodedFrame, WireError> {
    if bytes.len() < HEADER_LEN {
        return Err(WireError::TooShort(bytes.len()));
    }
    if bytes[0..4] != MAGIC {
        return Err(WireError::BadMagic);
    }
    if bytes[4] != PROTOCOL_VERSION {
        return Err(WireError::UnsupportedVersion(bytes[4]));
    }
    let frame_type = FrameType::from_u8(bytes[5])?;
    if bytes[6] != ENDIAN_LE {
        return Err(WireError::UnsupportedEndian(bytes[6]));
    }
    let flags = bytes[7];
    let declared = usize::try_from(read_u32_le(bytes, 8)?).map_err(|_| WireError::TruncatedRecord)?;
    let actual = bytes.len() - HEADER_LEN;
    if declared != actual {
        return Err(WireError::LengthMismatch { declared, actual });
    }
    let negotiated_hz = read_u16_le(bytes, 12)?;
    if !matches!(negotiated_hz, 10 | 30 | 60) {
        return Err(WireError::InvalidHz(negotiated_hz));
    }
    let record_count = usize::from(read_u16_le(bytes, 14)?);
    let seq = read_u64_le(bytes, 16)?;
    let server_ts_ms = read_u64_le(bytes, 24)?;
    let queue_capacity = read_u32_le(bytes, 32)?;
    let queue_peak = read_u32_le(bytes, 36)?;
    let queue_dropped = read_u64_le(bytes, 40)?;

    let mut cursor = HEADER_LEN;
    let mut records = Vec::with_capacity(record_count);
    for _ in 0..record_count {
        let rec_start = cursor;
        if cursor + RECORD_HEADER_LEN > bytes.len() {
            return Err(WireError::TruncatedRecord);
        }
        let h = &bytes[cursor..cursor + RECORD_HEADER_LEN];
        let revision = read_u64_le(h, 0)?;
        let request_id = read_u64_le(h, 8)?;
        let successes = read_u64_le(h, 16)?;
        let failures = read_u64_le(h, 24)?;
        let last_success_raw = read_u64_le(h, 32)?;
        let last_elapsed_ms = read_u64_le(h, 40)?;
        let logs_dropped = read_u64_le(h, 48)?;
        let recent_log_at_ms = read_u64_le(h, 56)?;
        let recent_log_req_id = read_u64_le(h, 64)?;
        let poll_interval_ms = read_u32_le(h, 72)?;
        let backoff_ms = read_u32_le(h, 76)?;
        let record_op = h[80];
        if !matches!(record_op, RECORD_OP_UPSERT | RECORD_OP_REMOVE) {
            return Err(WireError::InvalidRecordOp(record_op));
        }
        let phase = h[81];
        if phase > 3 {
            return Err(WireError::InvalidPhase(phase));
        }
        let quality = h[82];
        if quality > 4 {
            return Err(WireError::InvalidQuality(quality));
        }
        let status_flags = h[83];
        let exc_raw = read_u16_le(h, 84)?;
        let id_len = usize::from(read_u16_le(h, 86)?);
        let name_len = usize::from(read_u16_le(h, 88)?);
        let proto_len = usize::from(read_u16_le(h, 90)?);
        let error_len = usize::from(read_u16_le(h, 92)?);
        let last_vals_cnt = usize::from(read_u16_le(h, 94)?);
        let cur_vals_cnt = usize::from(read_u16_le(h, 96)?);
        let recent_log_len = usize::from(read_u16_le(h, 98)?);
        let tx_hex_len = usize::from(read_u16_le(h, 100)?);
        let rx_hex_len = usize::from(read_u16_le(h, 102)?);

        cursor += RECORD_HEADER_LEN;

        let mut read_u16_vec = |count: usize| -> Result<Vec<u16>, WireError> {
            let byte_len = count.checked_mul(2).ok_or(WireError::TruncatedRecord)?;
            let slice = bytes
                .get(cursor..cursor + byte_len)
                .ok_or(WireError::TruncatedRecord)?;
            cursor += byte_len;
            Ok(slice
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect())
        };
        let last_values = read_u16_vec(last_vals_cnt)?;
        let cur_values = read_u16_vec(cur_vals_cnt)?;

        let mut read_str = |len: usize| -> Result<String, WireError> {
            let slice = bytes
                .get(cursor..cursor + len)
                .ok_or(WireError::TruncatedRecord)?;
            cursor += len;
            std::str::from_utf8(slice)
                .map(str::to_owned)
                .map_err(|_| WireError::InvalidUtf8)
        };
        let id = read_str(id_len)?;
        let name = read_str(name_len)?;
        let protocol = read_str(proto_len)?;
        let error_text = read_str(error_len)?;
        let recent_log_text = read_str(recent_log_len)?;
        let raw_tx_hex = read_str(tx_hex_len)?;
        let raw_rx_hex = read_str(rx_hex_len)?;

        let raw_rec_len = cursor - rec_start;
        let pad = (8 - (raw_rec_len % 8)) % 8;
        let pad_slice = bytes
            .get(cursor..cursor + pad)
            .ok_or(WireError::TruncatedRecord)?;
        if pad_slice.iter().any(|&b| b != 0) {
            return Err(WireError::NonZeroPadding);
        }
        cursor += pad;

        records.push(DecodedRecord {
            revision,
            request_id,
            successes,
            failures,
            last_success_ms: if status_flags & STATUS_HAS_LAST_SUCCESS != 0 {
                Some(last_success_raw)
            } else {
                None
            },
            last_elapsed_ms,
            logs_dropped,
            recent_log_at_ms,
            recent_log_req_id,
            poll_interval_ms,
            backoff_ms,
            record_op,
            phase,
            quality,
            status_flags,
            exception_code: if status_flags & STATUS_HAS_EXCEPTION != 0 {
                Some(exc_raw)
            } else {
                None
            },
            id,
            name,
            protocol,
            error: if error_text.is_empty() {
                None
            } else {
                Some(error_text)
            },
            last_values,
            cur_values,
            recent_log: if recent_log_text.is_empty() {
                None
            } else {
                Some(recent_log_text)
            },
            raw_tx_hex,
            raw_rx_hex,
        });
    }

    if cursor != bytes.len() {
        return Err(WireError::TrailingBytes(bytes.len() - cursor));
    }

    Ok(DecodedFrame {
        frame_type,
        flags,
        negotiated_hz,
        seq,
        server_ts_ms,
        queue_capacity,
        queue_peak,
        queue_dropped,
        records,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::engine::Event;
    use crate::plc::PlcReadResult;
    use std::collections::VecDeque;

    fn sample_snapshot() -> Snapshot {
        let mut logs = VecDeque::new();
        logs.push_back(Event {
            at_ms: 1_700_000_001_234,
            request_id: 7,
            message: "TCP 성립 / 프로토콜 응답 / 읽기 성공".into(),
        });
        Snapshot {
            id: "plc-1".into(),
            name: "라인 A PLC".into(),
            protocol: "Modbus TCP".into(),
            running: true,
            phase: Phase::Polling,
            quality: Quality::Good,
            revision: 15,
            poll_interval_ms: 100,
            request_id: 7,
            in_flight: false,
            successes: 6,
            failures: 1,
            backoff_ms: 0,
            last: Some(PlcReadResult {
                connected: true,
                protocol_responded: true,
                read_succeeded: true,
                values: vec![100, 200, 300],
                exception_code: None,
                error: None,
                elapsed_ms: 4,
                raw_tx_hex: "00 01 00 00".into(),
                raw_rx_hex: "00 01 00 00".into(),
            }),
            last_values: vec![100, 200, 300],
            last_success_ms: Some(1_700_000_001_234),
            logs,
            logs_dropped: 2,
        }
    }

    #[test]
    fn round_trip_full_snapshot_and_alignment() {
        let rec: Arc<[u8]> = record(&sample_snapshot()).into();
        assert_eq!(rec.len() % 8, 0);

        let meta = FrameMeta {
            frame_type: FrameType::FullSnapshot,
            lease_active: true,
            negotiated_hz: 60,
            seq: 1,
            server_ts_ms: 1_700_000_002_000,
            queue_capacity: 16,
            queue_peak: 3,
            queue_dropped: 0,
        };
        let frame = encode_frame(meta, &[rec]);
        assert_eq!(frame.len() % 8, 0);

        let decoded = decode_frame(&frame).unwrap();
        assert_eq!(decoded.frame_type, FrameType::FullSnapshot);
        assert_eq!(decoded.negotiated_hz, 60);
        assert_eq!(decoded.seq, 1);
        assert_eq!(decoded.flags, HEADER_FLAG_LEASE_ACTIVE);
        assert_eq!(decoded.queue_capacity, 16);
        assert_eq!(decoded.queue_peak, 3);
        assert_eq!(decoded.queue_dropped, 0);
        assert_eq!(decoded.records.len(), 1);
        let r = &decoded.records[0];
        assert_eq!(r.id, "plc-1");
        assert_eq!(r.name, "라인 A PLC");
        assert_eq!(r.protocol, "Modbus TCP");
        assert_eq!(r.revision, 15);
        assert_eq!(r.last_values, vec![100, 200, 300]);
        assert_eq!(r.cur_values, vec![100, 200, 300]);
        assert_eq!(r.last_success_ms, Some(1_700_000_001_234));
        assert_eq!(r.quality, 1);
        assert_eq!(r.phase, 1);
        assert_eq!(r.logs_dropped, 2);
    }

    #[test]
    fn rejects_corrupt_truncated_and_unsupported_packets() {
        let rec: Arc<[u8]> = record(&sample_snapshot()).into();
        let meta = FrameMeta {
            frame_type: FrameType::Delta,
            lease_active: false,
            negotiated_hz: 30,
            seq: 2,
            server_ts_ms: 1_700_000_002_100,
            queue_capacity: 8,
            queue_peak: 8,
            queue_dropped: 5,
        };
        let valid = encode_frame(meta, &[rec]);

        assert!(matches!(decode_frame(&valid[..10]), Err(WireError::TooShort(10))));

        let mut bad_magic = valid.clone();
        bad_magic[0] = b'X';
        assert_eq!(decode_frame(&bad_magic), Err(WireError::BadMagic));

        let mut bad_ver = valid.clone();
        bad_ver[4] = 99;
        assert_eq!(decode_frame(&bad_ver), Err(WireError::UnsupportedVersion(99)));

        let mut bad_endian = valid.clone();
        bad_endian[6] = 2;
        assert_eq!(decode_frame(&bad_endian), Err(WireError::UnsupportedEndian(2)));

        let mut bad_hz = valid.clone();
        bad_hz[12..14].copy_from_slice(&45u16.to_le_bytes());
        assert_eq!(decode_frame(&bad_hz), Err(WireError::InvalidHz(45)));

        let truncated = &valid[..valid.len() - 4];
        assert!(matches!(
            decode_frame(truncated),
            Err(WireError::LengthMismatch { .. })
        ));

        let mut extra = valid.clone();
        extra.push(0);
        assert!(matches!(
            decode_frame(&extra),
            Err(WireError::LengthMismatch { .. })
        ));
    }
}
