import {
  ApiHttpError,
  acquireLease,
  fetchLease,
  releaseLease,
  renewLease,
  takeoverLease,
  type LeaseAuth,
  type LeaseStatus,
} from './api';
import { hostBridge } from './hostBridge';

function makeClientId(): string {
  const suffix =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID().slice(0, 8)
      : Math.random().toString(36).slice(2, 10);
  return `${hostBridge.hostType}-${suffix}`;
}

export class LeaseStore {
  readonly clientId = makeClientId();
  readonly clientName = hostBridge.hostType === 'tauri' ? '데스크톱 운영자' : '웹 운영자';
  readonly hostType = hostBridge.hostType;

  status = $state.raw<LeaseStatus | null>(null);
  token = $state<string | null>(null);
  busy = $state(false);
  error = $state('');

  isHolder = $derived(
    Boolean(this.token && this.status?.active && this.status.holder_id === this.clientId),
  );

  heldByOther = $derived(
    Boolean(this.status?.active && this.status.holder_id !== this.clientId),
  );

  auth = $derived<LeaseAuth>({
    token: this.token,
    clientId: this.clientId,
  });

  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private renewTimer: ReturnType<typeof setInterval> | null = null;
  private active = false;

  start(): () => void {
    this.active = true;
    void this.refresh();
    this.pollTimer = setInterval(() => {
      void this.refresh();
    }, 2000);
    this.renewTimer = setInterval(() => {
      if (this.token) {
        void this.heartbeat();
      }
    }, 4000);
    return () => this.stop();
  }

  stop(): void {
    this.active = false;
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = null;
    }
    if (this.renewTimer) {
      clearInterval(this.renewTimer);
      this.renewTimer = null;
    }
  }

  async refresh(): Promise<void> {
    try {
      const next = await fetchLease(AbortSignal.timeout(4000));
      if (!this.active) return;
      this.status = next;
      if (this.token && (!next.active || next.holder_id !== this.clientId)) {
        this.token = null;
      }
    } catch {
      // Transient status refresh failures are surfaced by streamStore / action errors.
    }
  }

  private async heartbeat(): Promise<void> {
    const token = this.token;
    if (!token || !this.active) return;
    try {
      const grant = await renewLease({ client_id: this.clientId, token });
      if (!this.active) return;
      this.token = grant.token;
      this.status = grant.status;
    } catch (e) {
      if (!this.active) return;
      if (e instanceof ApiHttpError && (e.status === 403 || e.status === 423)) {
        this.token = null;
        if (e.holder) this.status = e.holder;
        this.error = `제어권 갱신 실패: ${e.message}`;
      }
    }
  }

  async acquire(): Promise<boolean> {
    if (this.busy) return false;
    this.busy = true;
    this.error = '';
    try {
      const grant = await acquireLease({
        client_id: this.clientId,
        client_name: this.clientName,
        host_type: this.hostType,
      });
      this.token = grant.token;
      this.status = grant.status;
      return true;
    } catch (e) {
      this.handleError(e, '제어권 획득 실패');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async release(): Promise<boolean> {
    if (this.busy || !this.token) return false;
    this.busy = true;
    this.error = '';
    try {
      const status = await releaseLease({ client_id: this.clientId, token: this.token });
      this.token = null;
      this.status = status;
      return true;
    } catch (e) {
      this.token = null;
      this.handleError(e, '제어권 반납 실패');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async takeover(reason = '운영 화면 관리자 강제 인계'): Promise<boolean> {
    if (this.busy) return false;
    this.busy = true;
    this.error = '';
    try {
      const grant = await takeoverLease({
        client_id: this.clientId,
        client_name: `${this.clientName} (인계)`,
        host_type: this.hostType,
        reason,
        force: true,
      });
      this.token = grant.token;
      this.status = grant.status;
      return true;
    } catch (e) {
      this.handleError(e, '제어권 강제 인계 실패');
      return false;
    } finally {
      this.busy = false;
    }
  }

  handleControlError(err: unknown): void {
    if (err instanceof ApiHttpError && (err.status === 403 || err.status === 423)) {
      if (err.holder) {
        this.status = err.holder;
        if (!err.holder.active || err.holder.holder_id !== this.clientId) {
          this.token = null;
        }
      } else {
        this.token = null;
      }
      this.error = err.message;
    }
  }

  private handleError(err: unknown, prefix: string): void {
    if (err instanceof ApiHttpError) {
      if (err.holder) this.status = err.holder;
      this.error = `${prefix}: ${err.message}`;
    } else {
      this.error = `${prefix}: ${err instanceof Error ? err.message : String(err)}`;
    }
  }
}
