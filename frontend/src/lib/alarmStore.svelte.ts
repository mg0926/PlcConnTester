import type { PollSnapshot } from './api';
import {
  AlarmRingBuffer,
  detectStreamAlarms,
  type AlarmEvent,
  type AlarmFilter,
  type AlarmKind,
  type AlarmSeverity,
  type DeviceAlarmTrack,
} from './alarmBuffer';

export class AlarmStore {
  private buffer: AlarmRingBuffer;
  private prevTracks = new Map<string, DeviceAlarmTrack>();

  // Svelte 5 반응성은 버전 카운터와 요약 수치만 추적해 대량 알람(10,000+)에서 O(1) 갱신 유지
  version = $state(0);
  count = $state(0);
  capacity = $state(10_000);
  droppedCount = $state(0);
  peakCount = $state(0);
  totalInserted = $state(0);
  criticalCount = $state(0);
  warningCount = $state(0);
  recoveryCount = $state(0);
  deviceIds = $state.raw<string[]>([]);

  private knownDevices = new Set<string>();

  constructor(initialCapacity = 10_000) {
    this.buffer = new AlarmRingBuffer(initialCapacity);
    this.capacity = this.buffer.getCapacity();
  }

  ingestDevices(devices: ReadonlyArray<PollSnapshot>, nowMs = Date.now()): number {
    const events = detectStreamAlarms(this.prevTracks, devices, nowMs);
    if (events.length === 0) return 0;
    return this.pushBatch(events);
  }

  push(entry: Omit<AlarmEvent, 'id'>): AlarmEvent {
    const ev = this.buffer.push(entry);
    this.trackCounters(entry.severity, entry.deviceId);
    this.syncMeta();
    return ev;
  }

  pushBatch(entries: ReadonlyArray<Omit<AlarmEvent, 'id'>>): number {
    if (entries.length === 0) return 0;
    this.buffer.pushMany(entries);
    let deviceAdded = false;
    for (let i = 0; i < entries.length; i++) {
      const e = entries[i];
      if (e.severity === 'critical') this.criticalCount += 1;
      else if (e.severity === 'warning') this.warningCount += 1;
      else if (e.severity === 'recovery') this.recoveryCount += 1;
      if (!this.knownDevices.has(e.deviceId)) {
        this.knownDevices.add(e.deviceId);
        deviceAdded = true;
      }
    }
    if (deviceAdded) {
      this.deviceIds = Array.from(this.knownDevices).sort((a, b) => a.localeCompare(b));
    }
    this.syncMeta();
    return entries.length;
  }

  /**
   * 대량 알람 가상 스크롤 성능 검증 및 현장 스트레스 테스트용 버스트 주입.
   */
  injectBurst(burstSize: number, deviceIds: ReadonlyArray<string> = ['plc-1', 'plc-2', 'mc-B', 'agv-01']): number {
    const count = Math.max(1, Math.min(50_000, Math.floor(burstSize)));
    const templates: ReadonlyArray<{ severity: AlarmSeverity; kind: AlarmKind; code: string; msg: string }> = [
      { severity: 'critical', kind: 'disconnected', code: 'COMM_DISCONNECTED', msg: '통신 단절 · 마지막 유효 값 보존 (백오프 1000ms)' },
      { severity: 'critical', kind: 'timeout', code: 'COMM_TIMEOUT', msg: '응답 타임아웃 · 기한 만료 지연 패킷 폐기' },
      { severity: 'warning', kind: 'device_error', code: '0xC051', msg: '장비 오류 응답 (PLC 예외 코드 0xC051)' },
      { severity: 'recovery', kind: 'recovery', code: 'COMM_RECOVERED', msg: '정상 통신 복구 · 새 세션 유효 응답 수신' },
    ];
    const now = Date.now();
    const batch = new Array<Omit<AlarmEvent, 'id'>>(count);
    for (let i = 0; i < count; i++) {
      const tpl = templates[i % templates.length];
      const devId = deviceIds[i % deviceIds.length] ?? 'plc-1';
      batch[i] = {
        timestampMs: now - (count - i) * 5,
        deviceId: devId,
        deviceName: devId.toUpperCase(),
        severity: tpl.severity,
        kind: tpl.kind,
        code: tpl.code,
        message: `[#${i + 1}] ${tpl.msg}`,
      };
    }
    return this.pushBatch(batch);
  }

  setCapacity(nextCapacity: number): void {
    this.buffer.resize(nextCapacity);
    this.capacity = this.buffer.getCapacity();
    this.syncMeta();
  }

  clear(): void {
    this.buffer.clear();
    this.criticalCount = 0;
    this.warningCount = 0;
    this.recoveryCount = 0;
    this.knownDevices.clear();
    this.deviceIds = [];
    this.syncMeta();
  }

  getNewestAt(newestIndex: number): AlarmEvent | undefined {
    return this.buffer.getNewestAt(newestIndex);
  }

  buildFilteredIndices(filter: AlarmFilter): Uint32Array | null {
    return this.buffer.buildFilteredIndices(filter);
  }

  private trackCounters(severity: AlarmSeverity, deviceId: string): void {
    if (severity === 'critical') this.criticalCount += 1;
    else if (severity === 'warning') this.warningCount += 1;
    else if (severity === 'recovery') this.recoveryCount += 1;
    if (!this.knownDevices.has(deviceId)) {
      this.knownDevices.add(deviceId);
      this.deviceIds = Array.from(this.knownDevices).sort((a, b) => a.localeCompare(b));
    }
  }

  private syncMeta(): void {
    this.count = this.buffer.getCount();
    this.droppedCount = this.buffer.getDroppedCount();
    this.peakCount = this.buffer.getPeakCount();
    this.totalInserted = this.buffer.getTotalInserted();
    this.version += 1;
  }
}
