import type { AlarmStore } from './alarmStore.svelte';
import type { TelemetryStreamStore } from './streamStore.svelte';
import {
  TierMachine,
  TIER_PROFILES,
  type EffectiveTier,
  type PendingUpgrade,
  type TierMode,
  type TierProfile,
} from './tierMachine';

export class TierStore {
  private machine: TierMachine;
  private stream: TelemetryStreamStore | null = null;
  private alarms: AlarmStore | null = null;
  private tickTimer: ReturnType<typeof setInterval> | null = null;

  // FPS 측정용 슬라이딩 윈도우
  private frameWindowStartMs = 0;
  private frameWindowCount = 0;

  mode = $state<TierMode>('standard');
  confirmedMode = $state<TierMode>('standard');
  effectiveTier = $state<EffectiveTier>('standard');
  profile = $state<TierProfile>(TIER_PROFILES.standard);
  pendingUpgrade = $state<PendingUpgrade | null>(null);
  remainingMs = $state(0);
  lastNotice = $state('');
  autoDowngradeCount = $state(0);
  measuredFps = $state(0);

  constructor() {
    const storage = typeof globalThis.localStorage !== 'undefined' ? globalThis.localStorage : null;
    this.machine = new TierMachine({ storage, defaultMode: 'standard' });
    this.syncFromMachine(false);
  }

  /**
   * 스트림과 알람 스토어에 연결하고 15초 카운트다운 타이머를 시작한다.
   */
  start(stream: TelemetryStreamStore, alarms: AlarmStore): () => void {
    this.stream = stream;
    this.alarms = alarms;
    this.applyEffectsToConnectedStores();

    if (this.tickTimer) clearInterval(this.tickTimer);
    this.tickTimer = setInterval(() => {
      const rolledBack = this.machine.tick();
      this.syncFromMachine(rolledBack);
    }, 200);

    return () => this.stop();
  }

  stop(): void {
    if (this.tickTimer) {
      clearInterval(this.tickTimer);
      this.tickTimer = null;
    }
    this.stream = null;
    this.alarms = null;
  }

  requestMode(nextMode: TierMode): void {
    this.machine.requestMode(nextMode);
    this.syncFromMachine(true);
  }

  confirmUpgrade(): void {
    this.machine.confirmUpgrade();
    this.syncFromMachine(true);
  }

  revertUpgrade(): void {
    this.machine.revertUpgrade('manual');
    this.syncFromMachine(true);
  }

  /**
   * Canvas 2D 렌더링 루프에서 매 프레임 호출해 실측 FPS를 갱신하고 Auto 모드 하향을 평가한다.
   */
  reportFrame(nowMs: number): void {
    if (this.frameWindowStartMs === 0) {
      this.frameWindowStartMs = nowMs;
      this.frameWindowCount = 1;
      return;
    }
    this.frameWindowCount += 1;
    const elapsed = nowMs - this.frameWindowStartMs;
    if (elapsed >= 1000) {
      const fps = Math.round((this.frameWindowCount * 1000) / elapsed);
      this.measuredFps = fps;
      this.frameWindowStartMs = nowMs;
      this.frameWindowCount = 0;

      const downgraded = this.machine.reportMeasuredFps(fps);
      if (downgraded) {
        this.syncFromMachine(true);
      }
    }
  }

  private syncFromMachine(applyEffects: boolean): void {
    const snap = this.machine.getSnapshot();
    const profileChanged = this.effectiveTier !== snap.effectiveTier;
    this.mode = snap.mode;
    this.confirmedMode = snap.confirmedMode;
    this.effectiveTier = snap.effectiveTier;
    this.profile = snap.profile;
    this.pendingUpgrade = snap.pendingUpgrade;
    this.remainingMs = snap.remainingMs;
    this.lastNotice = snap.lastNotice;
    this.autoDowngradeCount = snap.autoDowngradeCount;

    if (applyEffects || profileChanged) {
      this.applyEffectsToConnectedStores();
    }
  }

  private applyEffectsToConnectedStores(): void {
    if (this.stream && this.stream.hz !== this.profile.streamHz) {
      this.stream.setHz(this.profile.streamHz);
    }
    if (this.alarms && this.alarms.capacity !== this.profile.alarmBufferCapacity) {
      this.alarms.setCapacity(this.profile.alarmBufferCapacity);
    }
  }
}
