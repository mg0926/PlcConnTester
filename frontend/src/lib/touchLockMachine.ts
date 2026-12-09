/**
 * 현장 터치 패널 오조작 방지 잠금/해제 상태 머신 (OPS-HOST).
 * - 잠금 활성 시 조회·모니터링(뷰포트 줌/팬, 알람 스크롤/필터)만 허용하고 모든 제어·쓰기·설정을 차단한다.
 * - 잠금 해제는 2초 길게 누르기(Long-Press) 또는 설정된 해제 코드(PIN)로만 허용된다.
 */

export const HOLD_UNLOCK_DURATION_MS = 2_000;
export const DEFAULT_UNLOCK_CODE = '2470';
export const TOUCH_LOCK_STORAGE_KEY = 'plc_conn_tester_touch_lock_v1';

export interface TouchLockStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export interface TouchLockSnapshot {
  locked: boolean;
  holding: boolean;
  holdProgress: number;
  holdRemainingMs: number;
  failedAttempts: number;
  lastError: string;
  lastNotice: string;
  unlockCodeLength: number;
}

export interface CodeUnlockResult {
  unlocked: boolean;
  error?: string;
}

export interface UpdateCodeResult {
  ok: boolean;
  error?: string;
}

interface PersistedTouchLock {
  locked: boolean;
  unlockCode: string;
}

export interface TouchLockMachineOptions {
  storage?: TouchLockStorage | null;
  now?: () => number;
  holdDurationMs?: number;
  defaultCode?: string;
}

const VALID_CODE_RE = /^[A-Za-z0-9]{4,12}$/;

export function isValidUnlockCode(code: string): boolean {
  return VALID_CODE_RE.test(code.trim());
}

export class TouchLockMachine {
  private readonly storage: TouchLockStorage | null;
  private readonly now: () => number;
  readonly holdDurationMs: number;

  private locked = false;
  private holding = false;
  private holdStartedAtMs: number | null = null;
  private holdProgress = 0;
  private holdRemainingMs = 0;
  private unlockCode: string;
  private failedAttempts = 0;
  private lastError = '';
  private lastNotice = '';

  constructor(options: TouchLockMachineOptions = {}) {
    this.storage = options.storage ?? null;
    this.now = options.now ?? (() => Date.now());
    this.holdDurationMs = Math.max(500, options.holdDurationMs ?? HOLD_UNLOCK_DURATION_MS);
    this.unlockCode = isValidUnlockCode(options.defaultCode ?? '')
      ? (options.defaultCode ?? DEFAULT_UNLOCK_CODE).trim()
      : DEFAULT_UNLOCK_CODE;
    this.restore();
  }

  canPerformControl(): boolean {
    return !this.locked;
  }

  lock(): TouchLockSnapshot {
    this.locked = true;
    this.holding = false;
    this.holdStartedAtMs = null;
    this.holdProgress = 0;
    this.holdRemainingMs = this.holdDurationMs;
    this.lastError = '';
    this.lastNotice = '터치 잠금이 활성화되었습니다. 조회·모니터링만 허용됩니다.';
    this.persist();
    return this.getSnapshot();
  }

  startHold(): TouchLockSnapshot {
    if (!this.locked) {
      return this.getSnapshot();
    }
    this.holding = true;
    this.holdStartedAtMs = this.now();
    this.holdProgress = 0;
    this.holdRemainingMs = this.holdDurationMs;
    this.lastError = '';
    return this.getSnapshot();
  }

  tickHold(): { unlocked: boolean; snapshot: TouchLockSnapshot } {
    if (!this.locked || !this.holding || this.holdStartedAtMs === null) {
      return { unlocked: false, snapshot: this.getSnapshot() };
    }
    const elapsed = Math.max(0, this.now() - this.holdStartedAtMs);
    const ratio = Math.min(1, elapsed / this.holdDurationMs);
    this.holdProgress = ratio;
    this.holdRemainingMs = Math.max(0, this.holdDurationMs - elapsed);

    if (elapsed >= this.holdDurationMs) {
      this.completeUnlock('2초 길게 누르기로 터치 잠금이 해제되었습니다.');
      return { unlocked: true, snapshot: this.getSnapshot() };
    }
    return { unlocked: false, snapshot: this.getSnapshot() };
  }

  cancelHold(): TouchLockSnapshot {
    if (this.holding) {
      this.holding = false;
      this.holdStartedAtMs = null;
      this.holdProgress = 0;
      this.holdRemainingMs = this.locked ? this.holdDurationMs : 0;
      if (this.locked) {
        this.lastNotice = '2초를 채우지 못해 터치 잠금이 유지됩니다.';
      }
    }
    return this.getSnapshot();
  }

  unlockWithCode(candidate: string): CodeUnlockResult {
    if (!this.locked) {
      return { unlocked: true };
    }
    const trimmed = candidate.trim();
    if (!trimmed) {
      const error = '해제 코드를 입력하세요.';
      this.lastError = error;
      return { unlocked: false, error };
    }
    if (trimmed === this.unlockCode) {
      this.completeUnlock('해제 코드 인증으로 터치 잠금이 해제되었습니다.');
      return { unlocked: true };
    }
    this.failedAttempts += 1;
    const error = `해제 코드가 일치하지 않습니다. (실패 ${this.failedAttempts}회)`;
    this.lastError = error;
    return { unlocked: false, error };
  }

  setUnlockCode(nextCode: string): UpdateCodeResult {
    if (this.locked) {
      const error = '잠금 상태에서는 해제 코드를 변경할 수 없습니다.';
      this.lastError = error;
      return { ok: false, error };
    }
    const trimmed = nextCode.trim();
    if (!isValidUnlockCode(trimmed)) {
      const error = '해제 코드는 4~12자의 영문 또는 숫자여야 합니다.';
      this.lastError = error;
      return { ok: false, error };
    }
    this.unlockCode = trimmed;
    this.lastError = '';
    this.lastNotice = '터치 잠금 해제 코드가 변경되었습니다.';
    this.persist();
    return { ok: true };
  }

  getSnapshot(): TouchLockSnapshot {
    return {
      locked: this.locked,
      holding: this.holding,
      holdProgress: this.holdProgress,
      holdRemainingMs: this.locked ? (this.holding ? this.holdRemainingMs : this.holdDurationMs) : 0,
      failedAttempts: this.failedAttempts,
      lastError: this.lastError,
      lastNotice: this.lastNotice,
      unlockCodeLength: this.unlockCode.length,
    };
  }

  private completeUnlock(notice: string): void {
    this.locked = false;
    this.holding = false;
    this.holdStartedAtMs = null;
    this.holdProgress = 0;
    this.holdRemainingMs = 0;
    this.failedAttempts = 0;
    this.lastError = '';
    this.lastNotice = notice;
    this.persist();
  }

  private restore(): void {
    if (!this.storage) return;
    try {
      const raw = this.storage.getItem(TOUCH_LOCK_STORAGE_KEY);
      if (!raw) return;
      const parsed = JSON.parse(raw) as Partial<PersistedTouchLock>;
      if (typeof parsed.unlockCode === 'string' && isValidUnlockCode(parsed.unlockCode)) {
        this.unlockCode = parsed.unlockCode.trim();
      }
      if (parsed.locked === true) {
        this.locked = true;
        this.holdRemainingMs = this.holdDurationMs;
      }
    } catch {
      // 손상된 로컬 스토리지 값은 기본값으로 안전하게 무시한다.
    }
  }

  private persist(): void {
    if (!this.storage) return;
    try {
      const data: PersistedTouchLock = {
        locked: this.locked,
        unlockCode: this.unlockCode,
      };
      this.storage.setItem(TOUCH_LOCK_STORAGE_KEY, JSON.stringify(data));
    } catch {
      // 스토리지 접근 불가 환경에서도 메모리 상태 머신은 정상 동작한다.
    }
  }
}
