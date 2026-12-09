import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import { transform } from 'esbuild';

async function loadTsModule(relPath) {
  const srcPath = fileURLToPath(new URL(relPath, import.meta.url));
  const tsCode = await readFile(srcPath, 'utf8');
  const { code } = await transform(tsCode, { loader: 'ts', format: 'esm' });
  return import(`data:text/javascript;base64,${Buffer.from(code, 'utf8').toString('base64')}`);
}

const alarmMod = await loadTsModule('../src/lib/alarmBuffer.ts');
const tierMod = await loadTsModule('../src/lib/tierMachine.ts');
const lockMod = await loadTsModule('../src/lib/touchLockMachine.ts');

const { AlarmRingBuffer, detectStreamAlarms } = alarmMod;
const { TierMachine, CONFIRMATION_TIMEOUT_MS, TIER_PROFILES } = tierMod;
const { TouchLockMachine, HOLD_UNLOCK_DURATION_MS, DEFAULT_UNLOCK_CODE } = lockMod;

// ---------------------------------------------------------------------------
// 1. OPS-VIEW / OPS-QUEUE: 고정 상한 링 버퍼 대량(25,000건) 삽입·필터·리사이즈 성능 검증
// ---------------------------------------------------------------------------
{
  const buf = new AlarmRingBuffer(10_000);
  const start = performance.now();
  const total = 25_000;
  for (let i = 0; i < total; i++) {
    const sev = i % 4 === 0 ? 'critical' : i % 4 === 1 ? 'warning' : i % 4 === 2 ? 'recovery' : 'info';
    buf.push({
      timestampMs: 1_700_000_000_000 + i * 10,
      deviceId: `plc-${(i % 5) + 1}`,
      deviceName: `PLC-${(i % 5) + 1}`,
      severity: sev,
      kind: sev === 'critical' ? 'disconnected' : sev === 'warning' ? 'device_error' : 'recovery',
      code: sev === 'warning' ? '0xC051' : 'COMM_EVT',
      message: `알람 메시지 #${i + 1}`,
    });
  }
  const elapsedMs = performance.now() - start;

  assert.equal(buf.getCount(), 10_000, '링 버퍼는 고정 상한(10,000건)을 초과할 수 없습니다.');
  assert.equal(buf.getPeakCount(), 10_000);
  assert.equal(buf.getDroppedCount(), 15_000, '상한 초과분(15,000건)이 오래된 순서대로 폐기되어야 합니다.');
  assert.equal(buf.getTotalInserted(), 25_000);
  assert.ok(elapsedMs < 500, `25,000건 링 버퍼 삽입이 너무 느립니다: ${elapsedMs.toFixed(1)}ms`);

  // 최신순 O(1) 조회 검증 (0번이 가장 최신 #25000, 9999번이 #15001)
  assert.equal(buf.getNewestAt(0)?.message, '알람 메시지 #25000');
  assert.equal(buf.getNewestAt(9_999)?.message, '알람 메시지 #15001');
  assert.equal(buf.getNewestAt(10_000), undefined);

  // 필터 미적용 시 null 반환(복사 없음), 적용 시 정확한 Uint32Array 반환
  assert.equal(buf.buildFilteredIndices({ severity: 'all', deviceId: 'all', query: '' }), null);
  const critPlc1 = buf.buildFilteredIndices({ severity: 'critical', deviceId: 'plc-1', query: '' });
  assert.ok(critPlc1 instanceof Uint32Array && critPlc1.length > 0);
  for (let i = 0; i < Math.min(critPlc1.length, 50); i++) {
    const item = buf.getNewestAt(critPlc1[i]);
    assert.equal(item?.severity, 'critical');
    assert.equal(item?.deviceId, 'plc-1');
  }

  // Tier 하향(Lite 2,000건) 시 최신 2,000건만 유지되고 8,000건 추가 폐기
  buf.resize(2_000);
  assert.equal(buf.getCapacity(), 2_000);
  assert.equal(buf.getCount(), 2_000);
  assert.equal(buf.getDroppedCount(), 23_000);
  assert.equal(buf.getNewestAt(0)?.message, '알람 메시지 #25000');
  assert.equal(buf.getNewestAt(1_999)?.message, '알람 메시지 #23001');
}

// ---------------------------------------------------------------------------
// 2. 스트림 상태 전이 감지 (정상 -> DeviceError -> 타임아웃/단절 -> 복구)
// ---------------------------------------------------------------------------
{
  const tracks = new Map();
  const baseDev = {
    id: 'mc-B',
    name: 'MELSEC-Q',
    protocol: 'MC',
    running: true,
    phase: 'polling',
    quality: 'good',
    poll_interval_ms: 100,
    request_id: 1,
    successes: 1,
    failures: 0,
    backoff_ms: 0,
    last: { connected: true, protocol_responded: true, read_succeeded: true, values: [1, 2], exception_code: null, error: null, elapsed_ms: 5, raw_tx_hex: '', raw_rx_hex: '' },
    last_values: [1, 2],
    last_success_ms: 1000,
    logs: [],
    logs_dropped: 0,
  };

  assert.equal(detectStreamAlarms(tracks, [baseDev], 1000).length, 0);

  // DeviceError 발생
  const errEvents = detectStreamAlarms(
    tracks,
    [{
      ...baseDev,
      quality: 'device_error',
      failures: 1,
      last: { ...baseDev.last, read_succeeded: false, exception_code: 0xc051, error: 'MC end code 0xC051' },
    }],
    2000,
  );
  assert.equal(errEvents.length, 1);
  assert.equal(errEvents[0].severity, 'warning');
  assert.equal(errEvents[0].kind, 'device_error');
  assert.equal(errEvents[0].code, '0xC051');

  // 타임아웃 단절 발생
  const timeoutEvents = detectStreamAlarms(
    tracks,
    [{
      ...baseDev,
      phase: 'backoff',
      quality: 'disconnected_stale',
      failures: 2,
      backoff_ms: 500,
      last: { ...baseDev.last, connected: true, protocol_responded: false, read_succeeded: false, exception_code: null, error: 'timeout' },
    }],
    3000,
  );
  assert.equal(timeoutEvents.length, 1);
  assert.equal(timeoutEvents[0].severity, 'critical');
  assert.equal(timeoutEvents[0].kind, 'timeout');
  assert.equal(timeoutEvents[0].code, 'COMM_TIMEOUT');

  // 정상 복구
  const recEvents = detectStreamAlarms(
    tracks,
    [{ ...baseDev, quality: 'good', successes: 2, failures: 2, backoff_ms: 0 }],
    4000,
  );
  assert.equal(recEvents.length, 1);
  assert.equal(recEvents[0].severity, 'recovery');
  assert.equal(recEvents[0].kind, 'recovery');
}

// ---------------------------------------------------------------------------
// 3. OPS-TIER: 상위 Tier 전환 후 15초 미확인 시 자동 롤백 + 재기동 복구 + Auto FPS 하향
// ---------------------------------------------------------------------------
function makeMemoryStorage() {
  const map = new Map();
  return {
    getItem: key => (map.has(key) ? map.get(key) : null),
    setItem: (key, val) => { map.set(key, val); },
  };
}

{
  let clock = 100_000;
  const storage = makeMemoryStorage();
  const machine = new TierMachine({ storage, now: () => clock, defaultMode: 'standard' });

  // 3-1. Standard -> Ultra (상위 전환): 즉시 적용 + 15초 확인 대기
  let snap = machine.requestMode('ultra');
  assert.equal(snap.mode, 'ultra');
  assert.equal(snap.effectiveTier, 'ultra');
  assert.equal(snap.profile.streamHz, 60);
  assert.equal(snap.profile.alarmBufferCapacity, 50_000);
  assert.ok(snap.pendingUpgrade !== null);
  assert.equal(snap.pendingUpgrade.fromMode, 'standard');
  assert.equal(snap.remainingMs, CONFIRMATION_TIMEOUT_MS);

  // 14.9초 경과 시에는 아직 유지 중
  clock += CONFIRMATION_TIMEOUT_MS - 100;
  assert.equal(machine.tick(), false);
  assert.equal(machine.getSnapshot().mode, 'ultra');

  // 15초 경과 시 직전 안전 Tier(standard)로 자동 롤백
  clock += 100;
  assert.equal(machine.tick(), true);
  snap = machine.getSnapshot();
  assert.equal(snap.mode, 'standard');
  assert.equal(snap.confirmedMode, 'standard');
  assert.equal(snap.pendingUpgrade, null);
  assert.match(snap.lastNotice, /자동 롤백/);

  // 3-2. 상위 전환 후 15초 이내 '변경 유지' 확인 -> 확정
  machine.requestMode('ultra');
  clock += 4_000;
  snap = machine.confirmUpgrade();
  assert.equal(snap.mode, 'ultra');
  assert.equal(snap.confirmedMode, 'ultra');
  assert.equal(snap.pendingUpgrade, null);

  // 3-3. 하향 전환(Ultra -> Lite)은 안전하므로 확인 창 없이 즉시 확정
  snap = machine.requestMode('lite');
  assert.equal(snap.mode, 'lite');
  assert.equal(snap.confirmedMode, 'lite');
  assert.equal(snap.pendingUpgrade, null);
  assert.equal(snap.profile.streamHz, 10);
  assert.equal(snap.profile.targetFps, 15);

  // 3-4. 미확인 상태로 창 종료 후 앱 재기동 시 15초 만료 -> 자동 롤백 (OPS-TIER)
  machine.requestMode('ultra'); // Lite -> Ultra 미확인
  assert.equal(machine.getSnapshot().pendingUpgrade?.fromMode, 'lite');

  // 5초 뒤 재기동: 남은 10초 카운트다운 복원
  clock += 5_000;
  const restartedEarly = new TierMachine({ storage, now: () => clock, defaultMode: 'standard' });
  assert.equal(restartedEarly.getSnapshot().mode, 'ultra');
  assert.equal(restartedEarly.getSnapshot().pendingUpgrade?.fromMode, 'lite');
  assert.equal(restartedEarly.getSnapshot().remainingMs, 10_000);

  // 16초 경과 후 재기동: 미확인 만료로 Lite 즉시 자동 복구
  clock += 11_000;
  const restartedExpired = new TierMachine({ storage, now: () => clock, defaultMode: 'standard' });
  assert.equal(restartedExpired.getSnapshot().mode, 'lite');
  assert.equal(restartedExpired.getSnapshot().confirmedMode, 'lite');
  assert.equal(restartedExpired.getSnapshot().pendingUpgrade, null);
  assert.match(restartedExpired.getSnapshot().lastNotice, /자동 복구/);
}

// 3-5. Auto 모드 프레임 드롭 감지 시 하위 Tier 자동 하향
{
  let clock = 500_000;
  const machine = new TierMachine({ now: () => clock, defaultMode: 'auto' });
  assert.equal(machine.getSnapshot().effectiveTier, 'standard');
  assert.equal(TIER_PROFILES.standard.targetFps, 30);

  // 목표 30fps의 65%(19.5fps) 미만인 12fps가 3초 이상 지속되면 Lite로 자동 하향
  assert.equal(machine.reportMeasuredFps(12), false);
  clock += 2_000;
  assert.equal(machine.reportMeasuredFps(12), false);
  clock += 1_100;
  assert.equal(machine.reportMeasuredFps(12), true);

  const snap = machine.getSnapshot();
  assert.equal(snap.mode, 'auto');
  assert.equal(snap.effectiveTier, 'lite');
  assert.equal(snap.autoDowngradeCount, 1);
  assert.match(snap.lastNotice, /자동 하향/);
}

// ---------------------------------------------------------------------------
// 4. OPS-HOST: 현장 터치 잠금/해제 상태 머신 (2초 Long-Press / 해제 코드 / 복원)
// ---------------------------------------------------------------------------
{
  let clock = 900_000;
  const storage = makeMemoryStorage();
  const lock = new TouchLockMachine({ storage, now: () => clock });
  assert.equal(lock.canPerformControl(), true);
  assert.equal(lock.holdDurationMs, HOLD_UNLOCK_DURATION_MS);

  // 잠금 활성화
  let snap = lock.lock();
  assert.equal(snap.locked, true);
  assert.equal(lock.canPerformControl(), false);

  // 잠금 상태에서는 해제 코드 변경 불가
  const deniedUpdate = lock.setUnlockCode('9999');
  assert.equal(deniedUpdate.ok, false);

  // 2초 미만(1,900ms) 길게 누르다 취소 시 잠금 유지
  lock.startHold();
  clock += 1_900;
  const partial = lock.tickHold();
  assert.equal(partial.unlocked, false);
  assert.equal(partial.snapshot.locked, true);
  assert.ok(partial.snapshot.holdProgress >= 0.9 && partial.snapshot.holdProgress < 1);
  snap = lock.cancelHold();
  assert.equal(snap.locked, true);
  assert.equal(snap.holding, false);
  assert.equal(snap.holdProgress, 0);

  // 정확히 2초(2,000ms) 유지 시 잠금 해제
  lock.startHold();
  clock += HOLD_UNLOCK_DURATION_MS;
  const completed = lock.tickHold();
  assert.equal(completed.unlocked, true);
  assert.equal(completed.snapshot.locked, false);
  assert.equal(lock.canPerformControl(), true);

  // 잠금 해제 상태에서 커스텀 코드 변경 후 다시 잠금 -> 오답 거부 / 정답 해제
  assert.equal(lock.setUnlockCode('12').ok, false);
  assert.equal(lock.setUnlockCode('7890').ok, true);
  lock.lock();
  assert.equal(lock.unlockWithCode(DEFAULT_UNLOCK_CODE).unlocked, false);
  assert.equal(lock.getSnapshot().failedAttempts, 1);
  assert.equal(lock.getSnapshot().locked, true);

  // 재기동(스토리지 복원) 시 잠금 상태와 변경된 해제 코드가 유지되어야 한다.
  const restored = new TouchLockMachine({ storage, now: () => clock });
  assert.equal(restored.getSnapshot().locked, true);
  assert.equal(restored.unlockWithCode('7890').unlocked, true);
  assert.equal(restored.getSnapshot().locked, false);
}

// ---------------------------------------------------------------------------
// 5. OPS-SOAK (프론트엔드 링 버퍼): 100,000건 연속 알람 폭주 후 상한·메모리 안정성
// ---------------------------------------------------------------------------
{
  const soakBuf = new AlarmRingBuffer(10_000);
  const start = performance.now();
  for (let i = 0; i < 100_000; i++) {
    soakBuf.push({
      timestampMs: 1_700_000_000_000 + i,
      deviceId: `plc-${(i % 8) + 1}`,
      deviceName: `PLC-${(i % 8) + 1}`,
      severity: i % 2 === 0 ? 'critical' : 'warning',
      kind: i % 2 === 0 ? 'timeout' : 'device_error',
      code: i % 2 === 0 ? 'COMM_TIMEOUT' : '0xC051',
      message: `연속 폭주 알람 #${i + 1}`,
    });
  }
  const elapsed = performance.now() - start;
  assert.equal(soakBuf.getCount(), 10_000);
  assert.equal(soakBuf.getDroppedCount(), 90_000);
  assert.equal(soakBuf.getNewestAt(0)?.message, '연속 폭주 알람 #100000');
  assert.ok(elapsed < 1000, `100,000건 연속 알람 폭주 처리 지연: ${elapsed.toFixed(1)}ms`);
}

console.log('OPS-VIEW(가상 스크롤 링 버퍼·폭주), OPS-TIER(15초 롤백·Auto FPS 하향), OPS-HOST(터치 잠금 2초 Long-Press/코드) 단위 검증 통과');
