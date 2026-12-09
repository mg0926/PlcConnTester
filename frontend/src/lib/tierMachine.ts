import type { StreamHz } from './binaryProtocol';

export type TierMode = 'auto' | 'lite' | 'standard' | 'ultra';
export type EffectiveTier = 'lite' | 'standard' | 'ultra';

export interface TierProfile {
  readonly id: EffectiveTier;
  readonly label: string;
  readonly rank: 1 | 2 | 3;
  readonly streamHz: StreamHz;
  readonly targetFps: 15 | 30 | 60;
  readonly canvasEffects: boolean;
  readonly alarmBufferCapacity: number;
}

export const TIER_PROFILES: Record<EffectiveTier, TierProfile> = {
  lite: {
    id: 'lite',
    label: 'Lite (절전)',
    rank: 1,
    streamHz: 10,
    targetFps: 15,
    canvasEffects: false,
    alarmBufferCapacity: 2_000,
  },
  standard: {
    id: 'standard',
    label: 'Standard (표준)',
    rank: 2,
    streamHz: 30,
    targetFps: 30,
    canvasEffects: true,
    alarmBufferCapacity: 10_000,
  },
  ultra: {
    id: 'ultra',
    label: 'Ultra (고성능)',
    rank: 3,
    streamHz: 60,
    targetFps: 60,
    canvasEffects: true,
    alarmBufferCapacity: 50_000,
  },
};

export const CONFIRMATION_TIMEOUT_MS = 15_000;
export const AUTO_LOW_FPS_DURATION_MS = 3_000;
export const AUTO_DOWNGRADE_COOLDOWN_MS = 5_000;
export const AUTO_LOW_FPS_RATIO = 0.65;

export interface PendingUpgrade {
  readonly fromMode: TierMode;
  readonly toMode: TierMode;
  readonly startedAtMs: number;
  readonly deadlineMs: number;
}

export interface PersistedTierState {
  confirmedMode: TierMode;
  pendingUpgrade: PendingUpgrade | null;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export interface TierSnapshot {
  mode: TierMode;
  confirmedMode: TierMode;
  effectiveTier: EffectiveTier;
  profile: TierProfile;
  pendingUpgrade: PendingUpgrade | null;
  remainingMs: number;
  lastNotice: string;
  autoDowngradeCount: number;
}

const STORAGE_KEY = 'plc_conn_tester.tier.v1';

function isTierMode(v: unknown): v is TierMode {
  return v === 'auto' || v === 'lite' || v === 'standard' || v === 'ultra';
}

function defaultEffectiveForMode(mode: TierMode): EffectiveTier {
  if (mode === 'auto') return 'standard';
  return mode;
}

function tierRank(mode: TierMode, autoCurrent: EffectiveTier): number {
  const eff = mode === 'auto' ? autoCurrent : mode;
  return TIER_PROFILES[eff].rank;
}

/**
 * 성능 Tier(`Auto / Lite / Standard / Ultra`) 상태 머신 (`OPS-TIER`).
 * - 상위 Tier 전환 시 15초 확인 카운트다운을 시작하고, 미확인 시 직전 안전 Tier로 자동 롤백한다.
 * - `localStorage`에 `pendingUpgrade`를 영속화해 창 종료 후 재기동해도 미확인 변경을 안전하게 롤백한다.
 * - `Auto` 모드에서는 프레임 드롭(FPS 저하)이 일정 시간 지속되면 자동으로 하위 Tier로 하향한다.
 */
export class TierMachine {
  private confirmedMode: TierMode = 'standard';
  private activeMode: TierMode = 'standard';
  private autoEffective: EffectiveTier = 'standard';
  private pendingUpgrade: PendingUpgrade | null = null;
  private lastNotice = '';
  private autoDowngradeCount = 0;

  private lowFpsSinceMs: number | null = null;
  private lastDowngradeMs = 0;

  private readonly storage: StorageLike | null;
  private readonly now: () => number;

  constructor(options?: { storage?: StorageLike | null; now?: () => number; defaultMode?: TierMode }) {
    this.storage = options?.storage ?? null;
    this.now = options?.now ?? (() => Date.now());
    if (options?.defaultMode) {
      this.confirmedMode = options.defaultMode;
      this.activeMode = options.defaultMode;
      this.autoEffective = defaultEffectiveForMode(options.defaultMode);
    }
    this.restoreFromStorage();
  }

  private restoreFromStorage(): void {
    if (!this.storage) return;
    try {
      const raw = this.storage.getItem(STORAGE_KEY);
      if (!raw) return;
      const parsed = JSON.parse(raw) as Partial<PersistedTierState>;
      if (isTierMode(parsed.confirmedMode)) {
        this.confirmedMode = parsed.confirmedMode;
        this.activeMode = parsed.confirmedMode;
        this.autoEffective = defaultEffectiveForMode(parsed.confirmedMode);
      }

      const pending = parsed.pendingUpgrade;
      if (
        pending &&
        isTierMode(pending.fromMode) &&
        isTierMode(pending.toMode) &&
        typeof pending.deadlineMs === 'number' &&
        typeof pending.startedAtMs === 'number'
      ) {
        const currentMs = this.now();
        if (currentMs >= pending.deadlineMs) {
          // OPS-TIER: 미확인 상태로 종료 후 15초 경과 재기동 -> 직전 안전 Tier로 자동 롤백
          this.confirmedMode = pending.fromMode;
          this.activeMode = pending.fromMode;
          this.autoEffective = defaultEffectiveForMode(pending.fromMode);
          this.pendingUpgrade = null;
          this.lastNotice = `미확인 Tier 변경(${pending.toMode.toUpperCase()})이 시간 초과되어 직전 안전 설정(${pending.fromMode.toUpperCase()})으로 자동 복구되었습니다.`;
          this.persist();
        } else {
          // 아직 15초가 남았으면 확인 카운트다운을 이어서 수행
          this.confirmedMode = pending.fromMode;
          this.activeMode = pending.toMode;
          this.autoEffective = defaultEffectiveForMode(pending.toMode);
          this.pendingUpgrade = pending;
        }
      }
    } catch {
      // 손상된 스토리지 항목은 무시하고 안전한 기본값(standard) 유지
    }
  }

  private persist(): void {
    if (!this.storage) return;
    try {
      const payload: PersistedTierState = {
        confirmedMode: this.confirmedMode,
        pendingUpgrade: this.pendingUpgrade,
      };
      this.storage.setItem(STORAGE_KEY, JSON.stringify(payload));
    } catch {
      // 스토리지 쓰기 불가 환경(프라이빗 모드 등)에서도 런타임 상태 머신은 정상 동작
    }
  }

  getSnapshot(): TierSnapshot {
    const currentMs = this.now();
    const effectiveTier: EffectiveTier =
      this.activeMode === 'auto' ? this.autoEffective : this.activeMode;
    const remainingMs = this.pendingUpgrade
      ? Math.max(0, this.pendingUpgrade.deadlineMs - currentMs)
      : 0;
    return {
      mode: this.activeMode,
      confirmedMode: this.confirmedMode,
      effectiveTier,
      profile: TIER_PROFILES[effectiveTier],
      pendingUpgrade: this.pendingUpgrade,
      remainingMs,
      lastNotice: this.lastNotice,
      autoDowngradeCount: this.autoDowngradeCount,
    };
  }

  /**
   * 사용자가 새 성능 Tier를 선택했을 때 호출한다.
   * - 현재 확정 Tier보다 상위 Tier로 전환하면 즉시 시험 적용 + 15초 확인 카운트다운 시작.
   * - 같거나 하위 Tier로 전환하면 즉시 확정한다.
   */
  requestMode(nextMode: TierMode): TierSnapshot {
    const currentMs = this.now();
    const baseMode = this.pendingUpgrade ? this.pendingUpgrade.fromMode : this.confirmedMode;

    if (nextMode === baseMode) {
      this.activeMode = baseMode;
      this.confirmedMode = baseMode;
      this.autoEffective = defaultEffectiveForMode(baseMode);
      this.pendingUpgrade = null;
      this.lastNotice = '';
      this.lowFpsSinceMs = null;
      this.persist();
      return this.getSnapshot();
    }

    const baseRank = tierRank(baseMode, defaultEffectiveForMode(baseMode));
    const nextRank = tierRank(nextMode, defaultEffectiveForMode(nextMode));

    if (nextRank > baseRank) {
      this.confirmedMode = baseMode;
      this.activeMode = nextMode;
      this.autoEffective = defaultEffectiveForMode(nextMode);
      this.pendingUpgrade = {
        fromMode: baseMode,
        toMode: nextMode,
        startedAtMs: currentMs,
        deadlineMs: currentMs + CONFIRMATION_TIMEOUT_MS,
      };
      this.lastNotice = `${nextMode.toUpperCase()} 모드를 시험 적용 중입니다. 15초 내에 유지 확인이 없으면 ${baseMode.toUpperCase()}로 자동 복원됩니다.`;
      this.lowFpsSinceMs = null;
      this.persist();
      return this.getSnapshot();
    }

    // 하향 또는 동급(예: standard <-> auto) 전환은 안전하므로 즉시 확정
    this.confirmedMode = nextMode;
    this.activeMode = nextMode;
    this.autoEffective = defaultEffectiveForMode(nextMode);
    this.pendingUpgrade = null;
    this.lastNotice = `성능 Tier가 ${nextMode.toUpperCase()}로 변경되었습니다.`;
    this.lowFpsSinceMs = null;
    this.persist();
    return this.getSnapshot();
  }

  /**
   * 15초 카운트다운 내 사용자가 '변경 유지'를 확인했을 때 호출한다.
   */
  confirmUpgrade(): TierSnapshot {
    if (!this.pendingUpgrade) return this.getSnapshot();
    const committed = this.pendingUpgrade.toMode;
    this.confirmedMode = committed;
    this.activeMode = committed;
    this.pendingUpgrade = null;
    this.lastNotice = `성능 Tier ${committed.toUpperCase()} 변경이 확정되었습니다.`;
    this.persist();
    return this.getSnapshot();
  }

  /**
   * 사용자가 '즉시 복원'을 누르거나 15초 만료 시 직전 안전 Tier로 롤백한다.
   */
  revertUpgrade(reason: 'manual' | 'timeout' = 'manual'): TierSnapshot {
    if (!this.pendingUpgrade) return this.getSnapshot();
    const { fromMode, toMode } = this.pendingUpgrade;
    this.confirmedMode = fromMode;
    this.activeMode = fromMode;
    this.autoEffective = defaultEffectiveForMode(fromMode);
    this.pendingUpgrade = null;
    this.lowFpsSinceMs = null;
    this.lastNotice =
      reason === 'timeout'
        ? `15초 내 미확인으로 ${toMode.toUpperCase()} → ${fromMode.toUpperCase()}로 자동 롤백되었습니다.`
        : `${toMode.toUpperCase()} 전환을 취소하고 ${fromMode.toUpperCase()}로 복원했습니다.`;
    this.persist();
    return this.getSnapshot();
  }

  /**
   * 주기적 틱(예: 200ms)에서 호출해 15초 만료 여부를 검사한다.
   * 만료로 롤백이 발생했으면 true를 반환한다.
   */
  tick(): boolean {
    if (!this.pendingUpgrade) return false;
    if (this.now() >= this.pendingUpgrade.deadlineMs) {
      this.revertUpgrade('timeout');
      return true;
    }
    return false;
  }

  /**
   * Auto 모드에서 실측 FPS를 보고받아 프레임 드롭이 지속되면 하위 Tier로 자동 하향한다.
   * 하향이 발생했으면 true를 반환한다.
   */
  reportMeasuredFps(measuredFps: number): boolean {
    if (this.activeMode !== 'auto') {
      this.lowFpsSinceMs = null;
      return false;
    }
    if (this.autoEffective === 'lite') {
      this.lowFpsSinceMs = null;
      return false;
    }

    const currentMs = this.now();
    const target = TIER_PROFILES[this.autoEffective].targetFps;
    const threshold = target * AUTO_LOW_FPS_RATIO;

    if (measuredFps > 0 && measuredFps < threshold) {
      if (this.lowFpsSinceMs === null) {
        this.lowFpsSinceMs = currentMs;
        return false;
      }
      const sustained = currentMs - this.lowFpsSinceMs >= AUTO_LOW_FPS_DURATION_MS;
      const cooledDown = currentMs - this.lastDowngradeMs >= AUTO_DOWNGRADE_COOLDOWN_MS;
      if (sustained && cooledDown) {
        const prev = this.autoEffective;
        this.autoEffective = prev === 'ultra' ? 'standard' : 'lite';
        this.autoDowngradeCount += 1;
        this.lastDowngradeMs = currentMs;
        this.lowFpsSinceMs = null;
        this.lastNotice = `Auto 모드 FPS 저하 감지(${Math.round(measuredFps)}fps < 목표 ${target}fps): ${prev.toUpperCase()} → ${this.autoEffective.toUpperCase()} 자동 하향`;
        return true;
      }
    } else {
      this.lowFpsSinceMs = null;
    }
    return false;
  }
}
