import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { transform } from 'esbuild';

const srcPath = fileURLToPath(new URL('../src/lib/binaryProtocol.ts', import.meta.url));
const tsCode = await readFile(srcPath, 'utf8');
const { code } = await transform(tsCode, { loader: 'ts', format: 'esm' });
const mod = await import(`data:text/javascript;base64,${Buffer.from(code, 'utf8').toString('base64')}`);
const { decodeBinaryFrame, BinaryProtocolError, HEADER_LEN, RECORD_HEADER_LEN } = mod;

function buildSampleFrame({
  version = 1,
  frameType = 1,
  endian = 1,
  flags = 1,
  hz = 30,
  seq = 1n,
  lastValues = [0x1234, 0xabcd],
  curValues = [0x1234, 0xabcd],
  id = 'plc-1',
  name = '시뮬레이터',
  protocol = 'Modbus TCP',
} = {}) {
  const enc = new TextEncoder();
  const idB = enc.encode(id);
  const nameB = enc.encode(name);
  const protoB = enc.encode(protocol);
  const rawRecLen = RECORD_HEADER_LEN + lastValues.length * 2 + curValues.length * 2 + idB.length + nameB.length + protoB.length;
  const pad = (8 - (rawRecLen % 8)) % 8;
  const recLen = rawRecLen + pad;
  const buf = new ArrayBuffer(HEADER_LEN + recLen);
  const u8 = new Uint8Array(buf);
  const dv = new DataView(buf);

  u8.set([0x50, 0x4c, 0x43, 0x53], 0); // "PLCS"
  dv.setUint8(4, version);
  dv.setUint8(5, frameType);
  dv.setUint8(6, endian);
  dv.setUint8(7, flags);
  dv.setUint32(8, recLen, true);
  dv.setUint16(12, hz, true);
  dv.setUint16(14, 1, true);
  dv.setBigUint64(16, seq, true);
  dv.setBigUint64(24, 1700000000000n, true);
  dv.setUint32(32, 16, true);
  dv.setUint32(36, 2, true);
  dv.setBigUint64(40, 0n, true);

  const r = HEADER_LEN;
  dv.setBigUint64(r + 0, 7n, true); // revision
  dv.setBigUint64(r + 8, 3n, true); // request_id
  dv.setBigUint64(r + 16, 3n, true); // successes
  dv.setBigUint64(r + 24, 0n, true); // failures
  dv.setBigUint64(r + 32, 1700000000000n, true); // last_success_ms
  dv.setBigUint64(r + 40, 12n, true); // elapsed_ms
  dv.setUint32(r + 72, 100, true); // poll_interval_ms
  dv.setUint32(r + 76, 0, true); // backoff_ms
  dv.setUint8(r + 80, 1); // upsert
  dv.setUint8(r + 81, 1); // polling
  dv.setUint8(r + 82, 1); // good
  dv.setUint8(r + 83, (1 << 0) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 7));
  dv.setUint16(r + 86, idB.length, true);
  dv.setUint16(r + 88, nameB.length, true);
  dv.setUint16(r + 90, protoB.length, true);
  dv.setUint16(r + 94, lastValues.length, true);
  dv.setUint16(r + 96, curValues.length, true);

  let pos = r + RECORD_HEADER_LEN;
  for (const v of lastValues) { dv.setUint16(pos, v, true); pos += 2; }
  for (const v of curValues) { dv.setUint16(pos, v, true); pos += 2; }
  u8.set(idB, pos); pos += idB.length;
  u8.set(nameB, pos); pos += nameB.length;
  u8.set(protoB, pos);
  return buf;
}

// 1. Valid frame & zero-copy Uint16Array view on little-endian host
const validBuf = buildSampleFrame();
const decoded = decodeBinaryFrame(validBuf);
assert.equal(decoded.frameType, 'full_snapshot');
assert.equal(decoded.negotiatedHz, 30);
assert.equal(decoded.seq, 1);
assert.equal(decoded.leaseActive, true);
assert.equal(decoded.records.length, 1);
assert.equal(decoded.records[0].id, 'plc-1');
assert.equal(decoded.records[0].name, '시뮬레이터');
assert.equal(decoded.records[0].quality, 'good');
assert.deepEqual(Array.from(decoded.records[0].last_values), [0x1234, 0xabcd]);
assert.equal(decoded.records[0].last_values.buffer, validBuf, 'LE 호스트에서 zero-copy Uint16Array 뷰여야 합니다.');

// 2. Malformed packets must throw BinaryProtocolError
const badMagic = buildSampleFrame();
new Uint8Array(badMagic)[0] = 0x58;
assert.throws(() => decodeBinaryFrame(badMagic), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(buildSampleFrame({ version: 2 })), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(buildSampleFrame({ endian: 0 })), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(buildSampleFrame({ hz: 15 })), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(buildSampleFrame({ frameType: 9 })), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(validBuf.slice(0, HEADER_LEN - 1)), BinaryProtocolError);
assert.throws(() => decodeBinaryFrame(validBuf.slice(0, validBuf.byteLength - 4)), BinaryProtocolError);

// Non-zero trailing byte / length mismatch
const extraBuf = new ArrayBuffer(validBuf.byteLength + 8);
new Uint8Array(extraBuf).set(new Uint8Array(validBuf), 0);
assert.throws(() => decodeBinaryFrame(extraBuf), BinaryProtocolError);

console.log('binaryProtocol.ts 정상·제로카피·비정상 패킷 거부 단위 검증 통과');
