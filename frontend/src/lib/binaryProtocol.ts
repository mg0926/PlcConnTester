/**
 * Fixed-layout Little-Endian binary WebSocket protocol decoder (`PLCS` v1).
 * Byte-for-byte mirror of `backend/src/engine/wire.rs`.
 */

export const HEADER_LEN = 48;
export const RECORD_HEADER_LEN = 104;
export const PROTOCOL_VERSION = 1;
export const ENDIAN_LE = 1;

export const FRAME_FULL_SNAPSHOT = 1;
export const FRAME_DELTA = 2;

export const RECORD_OP_UPSERT = 1;
export const RECORD_OP_REMOVE = 2;

export const HEADER_FLAG_LEASE_ACTIVE = 1 << 0;
export const HEADER_FLAG_QUEUE_DROPPED = 1 << 1;

export const STATUS_RUNNING = 1 << 0;
export const STATUS_IN_FLIGHT = 1 << 1;
export const STATUS_HAS_LAST = 1 << 2;
export const STATUS_CONNECTED = 1 << 3;
export const STATUS_PROTOCOL_RESPONDED = 1 << 4;
export const STATUS_READ_SUCCEEDED = 1 << 5;
export const STATUS_HAS_EXCEPTION = 1 << 6;
export const STATUS_HAS_LAST_SUCCESS = 1 << 7;

export type StreamHz = 10 | 30 | 60;
export type FrameKind = 'full_snapshot' | 'delta';
export type DevicePhase = 'starting' | 'polling' | 'backoff' | 'stopped';
export type DeviceQuality = 'init' | 'good' | 'disconnected_stale' | 'device_error' | 'stopped';

export interface DecodedAttempt {
  connected: boolean;
  protocol_responded: boolean;
  read_succeeded: boolean;
  values: Uint16Array;
  exception_code: number | null;
  error: string | null;
  elapsed_ms: number;
  raw_tx_hex: string;
  raw_rx_hex: string;
}

export interface DecodedDeviceRecord {
  recordOp: 'upsert' | 'remove';
  id: string;
  name: string;
  protocol: string;
  revision: number;
  running: boolean;
  in_flight: boolean;
  phase: DevicePhase;
  quality: DeviceQuality;
  poll_interval_ms: number;
  request_id: number;
  successes: number;
  failures: number;
  backoff_ms: number;
  last: DecodedAttempt | null;
  last_values: Uint16Array;
  last_success_ms: number | null;
  logs_dropped: number;
  recent_log: { at_ms: number; request_id: number; message: string } | null;
}

export interface DecodedBinaryFrame {
  version: number;
  frameType: FrameKind;
  flags: number;
  leaseActive: boolean;
  queueDroppedAny: boolean;
  negotiatedHz: StreamHz;
  seq: number;
  serverTsMs: number;
  queueCapacity: number;
  queuePeak: number;
  queueDropped: number;
  records: DecodedDeviceRecord[];
}

export class BinaryProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'BinaryProtocolError';
  }
}

const PHASES: readonly DevicePhase[] = ['starting', 'polling', 'backoff', 'stopped'];
const QUALITIES: readonly DeviceQuality[] = [
  'init',
  'good',
  'disconnected_stale',
  'device_error',
  'stopped',
];

const utf8Decoder = new TextDecoder('utf-8', { fatal: true });

// Detect host endianness once to choose zero-copy Uint16Array vs DataView fallback.
const HOST_IS_LE = (() => {
  const probe = new ArrayBuffer(2);
  new DataView(probe).setUint16(0, 0x0102, true);
  return new Uint8Array(probe)[0] === 0x02;
})();

function readU64Number(view: DataView, offset: number): number {
  const big = view.getBigUint64(offset, true);
  return Number(big);
}

function readU16Slice(buffer: ArrayBuffer, byteOffset: number, count: number): Uint16Array {
  if (count === 0) return new Uint16Array(0);
  if (HOST_IS_LE && byteOffset % 2 === 0) {
    // Zero-copy typed view over the underlying ArrayBuffer.
    return new Uint16Array(buffer, byteOffset, count);
  }
  const view = new DataView(buffer, byteOffset, count * 2);
  const out = new Uint16Array(count);
  for (let i = 0; i < count; i++) {
    out[i] = view.getUint16(i * 2, true);
  }
  return out;
}

export function decodeBinaryFrame(buffer: ArrayBuffer): DecodedBinaryFrame {
  const totalLen = buffer.byteLength;
  if (totalLen < HEADER_LEN) {
    throw new BinaryProtocolError(`프레임이 최소 헤더 길이(48B)보다 짧습니다: ${totalLen}B`);
  }

  const bytes = new Uint8Array(buffer);
  const view = new DataView(buffer);

  if (
    bytes[0] !== 0x50 || // 'P'
    bytes[1] !== 0x4c || // 'L'
    bytes[2] !== 0x43 || // 'C'
    bytes[3] !== 0x53 // 'S'
  ) {
    throw new BinaryProtocolError('바이너리 프레임 매직 바이트가 일치하지 않습니다.');
  }

  const version = view.getUint8(4);
  if (version !== PROTOCOL_VERSION) {
    throw new BinaryProtocolError(`지원하지 않는 바이너리 패킷 버전입니다: v${version}`);
  }

  const frameTypeCode = view.getUint8(5);
  let frameType: FrameKind;
  if (frameTypeCode === FRAME_FULL_SNAPSHOT) {
    frameType = 'full_snapshot';
  } else if (frameTypeCode === FRAME_DELTA) {
    frameType = 'delta';
  } else {
    throw new BinaryProtocolError(`알 수 없는 프레임 타입 코드입니다: ${frameTypeCode}`);
  }

  const endian = view.getUint8(6);
  if (endian !== ENDIAN_LE) {
    throw new BinaryProtocolError(`지원하지 않는 바이트 순서(endian)입니다: ${endian}`);
  }

  const flags = view.getUint8(7);
  const payloadLen = view.getUint32(8, true);
  const actualPayload = totalLen - HEADER_LEN;
  if (payloadLen !== actualPayload) {
    throw new BinaryProtocolError(
      `페이로드 길이 불일치 (선언: ${payloadLen}B, 실제: ${actualPayload}B)`,
    );
  }

  const hzRaw = view.getUint16(12, true);
  if (hzRaw !== 10 && hzRaw !== 30 && hzRaw !== 60) {
    throw new BinaryProtocolError(`유효하지 않은 주사율(Hz)입니다: ${hzRaw}`);
  }
  const negotiatedHz: StreamHz = hzRaw;

  const recordCount = view.getUint16(14, true);
  const seq = readU64Number(view, 16);
  const serverTsMs = readU64Number(view, 24);
  const queueCapacity = view.getUint32(32, true);
  const queuePeak = view.getUint32(36, true);
  const queueDropped = readU64Number(view, 40);

  let cursor = HEADER_LEN;
  const records: DecodedDeviceRecord[] = [];

  const readUtf8 = (len: number): string => {
    if (cursor + len > totalLen) {
      throw new BinaryProtocolError('문자열 필드가 프레임 경계를 초과했습니다.');
    }
    const sub = bytes.subarray(cursor, cursor + len);
    cursor += len;
    if (len === 0) return '';
    try {
      return utf8Decoder.decode(sub);
    } catch {
      throw new BinaryProtocolError('레코드 문자열이 유효한 UTF-8이 아닙니다.');
    }
  };

  for (let i = 0; i < recordCount; i++) {
    const recStart = cursor;
    if (cursor + RECORD_HEADER_LEN > totalLen) {
      throw new BinaryProtocolError('레코드 헤더가 프레임 경계를 초과했습니다.');
    }

    const revision = readU64Number(view, cursor);
    const request_id = readU64Number(view, cursor + 8);
    const successes = readU64Number(view, cursor + 16);
    const failures = readU64Number(view, cursor + 24);
    const lastSuccessRaw = readU64Number(view, cursor + 32);
    const lastElapsedMs = readU64Number(view, cursor + 40);
    const logs_dropped = readU64Number(view, cursor + 48);
    const recentLogAtMs = readU64Number(view, cursor + 56);
    const recentLogReqId = readU64Number(view, cursor + 64);
    const poll_interval_ms = view.getUint32(cursor + 72, true);
    const backoff_ms = view.getUint32(cursor + 76, true);

    const opCode = view.getUint8(cursor + 80);
    if (opCode !== RECORD_OP_UPSERT && opCode !== RECORD_OP_REMOVE) {
      throw new BinaryProtocolError(`잘못된 레코드 연산 코드입니다: ${opCode}`);
    }
    const phaseCode = view.getUint8(cursor + 81);
    const phase = PHASES[phaseCode];
    if (!phase) {
      throw new BinaryProtocolError(`잘못된 Phase 코드입니다: ${phaseCode}`);
    }
    const qualityCode = view.getUint8(cursor + 82);
    const quality = QUALITIES[qualityCode];
    if (!quality) {
      throw new BinaryProtocolError(`잘못된 Quality 코드입니다: ${qualityCode}`);
    }
    const statusFlags = view.getUint8(cursor + 83);
    const excRaw = view.getUint16(cursor + 84, true);

    const idLen = view.getUint16(cursor + 86, true);
    const nameLen = view.getUint16(cursor + 88, true);
    const protoLen = view.getUint16(cursor + 90, true);
    const errorLen = view.getUint16(cursor + 92, true);
    const lastValsCount = view.getUint16(cursor + 94, true);
    const curValsCount = view.getUint16(cursor + 96, true);
    const recentLogLen = view.getUint16(cursor + 98, true);
    const txHexLen = view.getUint16(cursor + 100, true);
    const rxHexLen = view.getUint16(cursor + 102, true);

    cursor += RECORD_HEADER_LEN;

    const lastValsBytes = lastValsCount * 2;
    if (cursor + lastValsBytes > totalLen) {
      throw new BinaryProtocolError('last_values 배열이 프레임 경계를 초과했습니다.');
    }
    const last_values = readU16Slice(buffer, cursor, lastValsCount);
    cursor += lastValsBytes;

    const curValsBytes = curValsCount * 2;
    if (cursor + curValsBytes > totalLen) {
      throw new BinaryProtocolError('cur_values 배열이 프레임 경계를 초과했습니다.');
    }
    const cur_values = readU16Slice(buffer, cursor, curValsCount);
    cursor += curValsBytes;

    const id = readUtf8(idLen);
    const name = readUtf8(nameLen);
    const protocol = readUtf8(protoLen);
    const errorText = readUtf8(errorLen);
    const recentLogText = readUtf8(recentLogLen);
    const raw_tx_hex = readUtf8(txHexLen);
    const raw_rx_hex = readUtf8(rxHexLen);

    const rawRecLen = cursor - recStart;
    const pad = (8 - (rawRecLen % 8)) % 8;
    if (cursor + pad > totalLen) {
      throw new BinaryProtocolError('레코드 정렬 패딩이 프레임 경계를 초과했습니다.');
    }
    for (let p = 0; p < pad; p++) {
      if (bytes[cursor + p] !== 0) {
        throw new BinaryProtocolError('정렬 패딩 바이트가 0이 아닙니다.');
      }
    }
    cursor += pad;

    const hasLast = (statusFlags & STATUS_HAS_LAST) !== 0;
    const last: DecodedAttempt | null = hasLast
      ? {
          connected: (statusFlags & STATUS_CONNECTED) !== 0,
          protocol_responded: (statusFlags & STATUS_PROTOCOL_RESPONDED) !== 0,
          read_succeeded: (statusFlags & STATUS_READ_SUCCEEDED) !== 0,
          values: cur_values,
          exception_code: (statusFlags & STATUS_HAS_EXCEPTION) !== 0 ? excRaw : null,
          error: errorText.length > 0 ? errorText : null,
          elapsed_ms: lastElapsedMs,
          raw_tx_hex,
          raw_rx_hex,
        }
      : null;

    records.push({
      recordOp: opCode === RECORD_OP_REMOVE ? 'remove' : 'upsert',
      id,
      name,
      protocol,
      revision,
      running: (statusFlags & STATUS_RUNNING) !== 0,
      in_flight: (statusFlags & STATUS_IN_FLIGHT) !== 0,
      phase,
      quality,
      poll_interval_ms,
      request_id,
      successes,
      failures,
      backoff_ms,
      last,
      last_values,
      last_success_ms: (statusFlags & STATUS_HAS_LAST_SUCCESS) !== 0 ? lastSuccessRaw : null,
      logs_dropped,
      recent_log:
        recentLogText.length > 0
          ? { at_ms: recentLogAtMs, request_id: recentLogReqId, message: recentLogText }
          : null,
    });
  }

  if (cursor !== totalLen) {
    throw new BinaryProtocolError(`디코딩 후 잔여 바이트가 존재합니다: ${totalLen - cursor}B`);
  }

  return {
    version,
    frameType,
    flags,
    leaseActive: (flags & HEADER_FLAG_LEASE_ACTIVE) !== 0,
    queueDroppedAny: (flags & HEADER_FLAG_QUEUE_DROPPED) !== 0,
    negotiatedHz,
    seq,
    serverTsMs,
    queueCapacity,
    queuePeak,
    queueDropped,
    records,
  };
}
