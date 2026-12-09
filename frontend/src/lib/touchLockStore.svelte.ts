import {
  DEFAULT_UNLOCK_CODE,
  HOLD_UNLOCK_DURATION_MS,
  TouchLockMachine,
  type CodeUnlockResult,
  type UpdateCodeResult,
} from './touchLockMachine';

export class TouchLockStore {
  private readonly machine: TouchLockMachine;
  private holdTimer: ReturnType<typeof setInterval> | null = null;

  locked = $state(false);
  holding = $state(false);
  holdProgress = $state(0);
  holdRemainingMs = $state(0);
  failedAttempts = $state(0);
  lastError = $state('');
  lastNotice = $state('');
  readonly holdDurationMs = HOLD_UNLOCK_DURATION_MS;
  readonly defaultCodeHint = DEFAULT_UNLOCK_CODE;

  constructor() {
    const storage = typeof globalThis.localStorage !== 'undefined' ? globalThis.localStorage : null;
    this.machine = new TouchLockMachine({ storage });
    this.sync();
  }

  lock(): void {
    this.clearHoldTimer();
    this.machine.lock();
    this.sync();
  }

  startHold(): void {
    if (!this.locked || this.holding) return;
    this.machine.startHold();
    this.sync();
    this.clearHoldTimer();
    this.holdTimer = setInterval(() => {
      const { unlocked } = this.machine.tickHold();
      this.sync();
      if (unlocked) {
        this.clearHoldTimer();
      }
    }, 40);
  }

  cancelHold(): void {
    this.clearHoldTimer();
    this.machine.cancelHold();
    this.sync();
  }

  unlockWithCode(code: string): CodeUnlockResult {
    const res = this.machine.unlockWithCode(code);
    if (res.unlocked) {
      this.clearHoldTimer();
    }
    this.sync();
    return res;
  }

  setUnlockCode(nextCode: string): UpdateCodeResult {
    const res = this.machine.setUnlockCode(nextCode);
    this.sync();
    return res;
  }

  dispose(): void {
    this.clearHoldTimer();
  }

  private clearHoldTimer(): void {
    if (this.holdTimer !== null) {
      clearInterval(this.holdTimer);
      this.holdTimer = null;
    }
  }

  private sync(): void {
    const snap = this.machine.getSnapshot();
    this.locked = snap.locked;
    this.holding = snap.holding;
    this.holdProgress = snap.holdProgress;
    this.holdRemainingMs = snap.holdRemainingMs;
    this.failedAttempts = snap.failedAttempts;
    this.lastError = snap.lastError;
    this.lastNotice = snap.lastNotice;
  }
}
