import type { PollSnapshot } from './api';
import type { DevicePhase, DeviceQuality } from './binaryProtocol';

export type AlarmSeverity = 'critical' | 'warning' | 'recovery' | 'info';

export type AlarmKind =
  | 'disconnected'
  | 'timeout'
  | 'device_error'
  | 'recovery'
  | 'stopped'
  | 'info';

export interface AlarmEvent {
  readonly id: number;
  readonly timestampMs: number;
  readonly deviceId: string;
  readonly deviceName: string;
  readonly severity: AlarmSeverity;
  readonly kind: AlarmKind;
  readonly code: string;
  readonly message: string;
}

export interface AlarmFilter {
  severity: AlarmSeverity | 'all';
  deviceId: string; // 'all' or specific deviceId
  query?: string;
}

export interface DeviceAlarmTrack {
  quality: DeviceQuality;
  phase: DevicePhase;
  requestId: number;
  failures: number;
  running: boolean;
}

/**
 * 고정 상한 링 버퍼 알람 저장소 (`OPS-QUEUE`, `OPS-VIEW`).
 * - O(1) 삽입, 상한 초과 시 가장 오래된 항목부터 덮어쓰기.
 * - Svelte 깊은 프록시 오버헤드를 피하기 위해 순수 TypeScript 배열 + 원형 인덱스로 관리한다.
 */
export class AlarmRingBuffer {
  private capacity: number;
  private items: (AlarmEvent | undefined)[];
  private head = 0; // 가장 오래된 요소 인덱스
  private size = 0;
  private nextId = 1;
  private totalInserted = 0;
  private droppedCount = 0;
  private peakCount = 0;

  constructor(capacity = 10_000) {
    this.capacity = Math.max(100, Math.floor(capacity));
    this.items = new Array<AlarmEvent | undefined>(this.capacity);
  }

  getCapacity(): number {
    return this.capacity;
  }

  getCount(): number {
    return this.size;
  }

  getTotalInserted(): number {
    return this.totalInserted;
  }

  getDroppedCount(): number {
    return this.droppedCount;
  }

  getPeakCount(): number {
    return this.peakCount;
  }

  push(entry: Omit<AlarmEvent, 'id'>): AlarmEvent {
    const event: AlarmEvent = { ...entry, id: this.nextId++ };
    if (this.size < this.capacity) {
      const tail = (this.head + this.size) % this.capacity;
      this.items[tail] = event;
      this.size += 1;
      if (this.size > this.peakCount) {
        this.peakCount = this.size;
      }
    } else {
      // 버퍼가 가득 찼으므로 가장 오래된 항목을 덮어쓰고 head 전진
      this.items[this.head] = event;
      this.head = (this.head + 1) % this.capacity;
      this.droppedCount += 1;
    }
    this.totalInserted += 1;
    return event;
  }

  pushMany(entries: ReadonlyArray<Omit<AlarmEvent, 'id'>>): number {
    for (let i = 0; i < entries.length; i++) {
      this.push(entries[i]);
    }
    return entries.length;
  }

  /**
   * 최신순 인덱스(0 = 가장 최신 알람, size - 1 = 가장 오래된 알람)로 O(1) 조회.
   */
  getNewestAt(newestIndex: number): AlarmEvent | undefined {
    if (newestIndex < 0 || newestIndex >= this.size) return undefined;
    const oldestIndex = this.size - 1 - newestIndex;
    const physical = (this.head + oldestIndex) % this.capacity;
    return this.items[physical];
  }

  /**
   * 성능 Tier 전환 등에 따른 고정 상한 동적 조정.
   * 새 용량이 현재 개수보다 작으면 최신 항목부터 보존하고 초과된 오래된 항목은 폐기 수에 반영한다.
   */
  resize(nextCapacity: number): void {
    const cap = Math.max(100, Math.floor(nextCapacity));
    if (cap === this.capacity) return;

    const keep = Math.min(this.size, cap);
    const droppedNow = this.size - keep;
    const nextItems = new Array<AlarmEvent | undefined>(cap);

    // 오래된 순서대로 최신 `keep`개만 복사
    const skip = this.size - keep;
    for (let i = 0; i < keep; i++) {
      const physical = (this.head + skip + i) % this.capacity;
      nextItems[i] = this.items[physical];
    }

    this.capacity = cap;
    this.items = nextItems;
    this.head = 0;
    this.size = keep;
    if (droppedNow > 0) {
      this.droppedCount += droppedNow;
    }
    if (this.size > this.peakCount) {
      this.peakCount = this.size;
    }
  }

  clear(): void {
    this.items = new Array<AlarmEvent | undefined>(this.capacity);
    this.head = 0;
    this.size = 0;
  }

  /**
   * 필터 조건에 맞는 항목들의 최신순(newestIndex) 인덱스 배열을 Uint32Array로 반환한다.
   * 필터가 비어 있으면 null을 반환해 호출 측에서 복사 없이 직접 O(1) 접근하도록 한다.
   */
  buildFilteredIndices(filter: AlarmFilter): Uint32Array | null {
    const hasSeverity = filter.severity !== 'all';
    const hasDevice = filter.deviceId !== 'all' && filter.deviceId.length > 0;
    const trimmedQuery = (filter.query ?? '').trim().toLowerCase();
    const hasQuery = trimmedQuery.length > 0;

    if (!hasSeverity && !hasDevice && !hasQuery) {
      return null;
    }

    const matched: number[] = [];
    for (let newestIdx = 0; newestIdx < this.size; newestIdx++) {
      const item = this.getNewestAt(newestIdx);
      if (!item) continue;
      if (hasSeverity && item.severity !== filter.severity) continue;
      if (hasDevice && item.deviceId !== filter.deviceId) continue;
      if (hasQuery) {
        const hay = `${item.deviceId} ${item.deviceName} ${item.code} ${item.message}`.toLowerCase();
        if (!hay.includes(trimmedQuery)) continue;
      }
      matched.push(newestIdx);
    }
    return Uint32Array.from(matched);
  }

  /**
   * 현재 버퍼에 존재하는 고유 장비 ID 목록을 정렬하여 반환한다.
   */
  collectDeviceIds(): string[] {
    const set = new Set<string>();
    for (let i = 0; i < this.size; i++) {
      const item = this.getNewestAt(i);
      if (item) set.add(item.deviceId);
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }
}

/**
 * 실시간 바이너리 스트림의 장비 스냅샷 전이를 검사해 알람 이벤트를 추출한다.
 * - 통신 단절(`disconnected_stale`), 타임아웃(`!protocol_responded`),
 *   장비 오류(`device_error` / `exception_code`), 복구(`good` 복귀)를 정확히 구분한다.
 */
export function detectStreamAlarms(
  prevMap: Map<string, DeviceAlarmTrack>,
  devices: ReadonlyArray<PollSnapshot>,
  nowMs: number,
): Omit<AlarmEvent, 'id'>[] {
  const events: Omit<AlarmEvent, 'id'>[] = [];
  const seen = new Set<string>();

  for (const dev of devices) {
    seen.add(dev.id);
    const quality: DeviceQuality = dev.quality ?? (dev.running ? 'init' : 'stopped');
    const prev = prevMap.get(dev.id);

    const nextTrack: DeviceAlarmTrack = {
      quality,
      phase: dev.phase,
      requestId: dev.request_id,
      failures: dev.failures,
      running: dev.running,
    };

    const qualityChanged = !prev || prev.quality !== quality;
    const newFailure = !!prev && dev.failures > prev.failures;

    if (quality === 'disconnected_stale' && (qualityChanged || (newFailure && dev.backoff_ms > 0))) {
      const isTimeout =
        dev.last != null && dev.last.connected && !dev.last.protocol_responded;
      events.push({
        timestampMs: nowMs,
        deviceId: dev.id,
        deviceName: dev.name || dev.id,
        severity: 'critical',
        kind: isTimeout ? 'timeout' : 'disconnected',
        code: isTimeout ? 'COMM_TIMEOUT' : 'COMM_DISCONNECTED',
        message: isTimeout
          ? `응답 타임아웃 (재접속 백오프 ${dev.backoff_ms}ms · ${dev.last?.error ?? '프로토콜 무응답'})`
          : `통신 단절 · 마지막 유효 값 보존 (백오프 ${dev.backoff_ms}ms · ${dev.last?.error ?? '소켓 끊김'})`,
      });
    } else if (quality === 'device_error' && (qualityChanged || newFailure)) {
      const excHex =
        dev.last?.exception_code != null
          ? `0x${dev.last.exception_code.toString(16).toUpperCase().padStart(4, '0')}`
          : 'DEV_ERR';
      events.push({
        timestampMs: nowMs,
        deviceId: dev.id,
        deviceName: dev.name || dev.id,
        severity: 'warning',
        kind: 'device_error',
        code: excHex,
        message: `장비 오류 응답 (${excHex}): ${dev.last?.error ?? 'PLC 예외 코드 수신'}`,
      });
    } else if (
      quality === 'good' &&
      prev &&
      (prev.quality === 'disconnected_stale' || prev.quality === 'device_error')
    ) {
      events.push({
        timestampMs: nowMs,
        deviceId: dev.id,
        deviceName: dev.name || dev.id,
        severity: 'recovery',
        kind: 'recovery',
        code: 'COMM_RECOVERED',
        message: `정상 통신 복구 (${prev.quality === 'device_error' ? '장비 오류 해제' : '재접속 성공'}, 지연 ${dev.last?.elapsed_ms ?? 0}ms)`,
      });
    } else if (quality === 'stopped' && prev && prev.running && !dev.running) {
      events.push({
        timestampMs: nowMs,
        deviceId: dev.id,
        deviceName: dev.name || dev.id,
        severity: 'info',
        kind: 'stopped',
        code: 'POLL_STOPPED',
        message: '장비 폴링이 중지되었습니다.',
      });
    }

    prevMap.set(dev.id, nextTrack);
  }

  for (const existingId of Array.from(prevMap.keys())) {
    if (!seen.has(existingId)) {
      prevMap.delete(existingId);
    }
  }

  return events;
}
