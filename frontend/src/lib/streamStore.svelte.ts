import { fetchPolls, type DeviceLogEvent, type PollSnapshot } from './api';
import {
  decodeBinaryFrame,
  type DecodedDeviceRecord,
  type FrameKind,
  type StreamHz,
} from './binaryProtocol';
import { hostBridge } from './hostBridge';

export type StreamConnectionState = 'connecting' | 'connected' | 'reconnecting' | 'disconnected';

const LOG_LIMIT = 64;
const RECONNECT_MS = [500, 1000, 2000, 3000];

export class TelemetryStreamStore {
  connectionState = $state<StreamConnectionState>('disconnected');
  hz = $state<StreamHz>(30);
  negotiatedHz = $state<StreamHz>(30);
  devices = $state.raw<PollSnapshot[]>([]);
  hasFullSnapshot = $state(false);
  lastSeq = $state(0);
  lastFrameType = $state<FrameKind | null>(null);
  framesReceived = $state(0);
  malformedCount = $state(0);
  seqGapCount = $state(0);
  reconnectCount = $state(0);
  queueCapacity = $state(16);
  queuePeak = $state(0);
  queueDropped = $state(0);
  leaseActiveFromStream = $state(false);
  lastError = $state('');

  private ws: WebSocket | null = null;
  private active = false;
  private reconnectAttempt = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private deviceMap = new Map<string, PollSnapshot>();
  private clientId = 'ui-client';
  private listeners = new Set<(devices: PollSnapshot[], serverTsMs: number) => void>();

  onDevicesUpdated(cb: (devices: PollSnapshot[], serverTsMs: number) => void): () => void {
    this.listeners.add(cb);
    return () => {
      this.listeners.delete(cb);
    };
  }

  start(clientId: string): () => void {
    this.clientId = clientId;
    this.active = true;
    this.reconnectAttempt = 0;
    this.connect(false);
    return () => this.stop();
  }

  stop(): void {
    this.active = false;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.ws) {
      const sock = this.ws;
      this.ws = null;
      sock.onopen = null;
      sock.onmessage = null;
      sock.onerror = null;
      sock.onclose = null;
      sock.close();
    }
    this.connectionState = 'disconnected';
  }

  setHz(nextHz: StreamHz): void {
    this.hz = nextHz;
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ type: 'set_hz', hz: nextHz }));
    }
  }

  requestSnapshot(): void {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ type: 'request_snapshot' }));
    }
  }

  /** Apply an immediate REST control response without waiting for the next WS tick. */
  applyRestSnapshot(snapshot: PollSnapshot): void {
    this.deviceMap.set(snapshot.id, snapshot);
    this.publishSorted();
  }

  private connect(isReconnect: boolean): void {
    if (!this.active) return;
    this.connectionState = isReconnect ? 'reconnecting' : 'connecting';
    this.hasFullSnapshot = false;
    this.lastSeq = 0;

    const url = `${hostBridge.getWsBaseUrl()}/api/ws/stream?hz=${this.hz}&client_id=${encodeURIComponent(this.clientId)}`;
    let sock: WebSocket;
    try {
      sock = new WebSocket(url);
    } catch (e) {
      this.lastError = e instanceof Error ? e.message : String(e);
      this.scheduleReconnect();
      return;
    }
    sock.binaryType = 'arraybuffer';
    this.ws = sock;

    sock.onopen = () => {
      if (!this.active || this.ws !== sock) return;
      this.connectionState = 'connected';
      this.reconnectAttempt = 0;
      this.lastError = '';
      void this.hydrateLogs();
    };

    sock.onmessage = (event: MessageEvent) => {
      if (!this.active || this.ws !== sock) return;
      if (!(event.data instanceof ArrayBuffer)) return;
      this.handleBinaryFrame(event.data);
    };

    sock.onerror = () => {
      if (!this.active || this.ws !== sock) return;
      this.lastError = 'WebSocket 스트림 통신 오류';
    };

    sock.onclose = () => {
      if (!this.active || this.ws !== sock) return;
      this.ws = null;
      this.hasFullSnapshot = false;
      this.scheduleReconnect();
    };
  }

  private scheduleReconnect(): void {
    if (!this.active) return;
    const delayMs = RECONNECT_MS[Math.min(this.reconnectAttempt, RECONNECT_MS.length - 1)];
    this.reconnectAttempt += 1;
    this.reconnectCount += 1;
    this.connectionState = 'reconnecting';
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect(true);
    }, delayMs);
  }

  private async hydrateLogs(): Promise<void> {
    try {
      const restList = await fetchPolls(AbortSignal.timeout(4000));
      if (!this.active) return;
      let updated = false;
      for (const snap of restList) {
        const existing = this.deviceMap.get(snap.id);
        if (!existing) {
          this.deviceMap.set(snap.id, snap);
          updated = true;
        } else if (existing.logs.length < snap.logs.length) {
          this.deviceMap.set(snap.id, { ...existing, logs: snap.logs });
          updated = true;
        }
      }
      if (updated) this.publishSorted();
    } catch {
      // Binary stream remains primary; log hydration is best-effort.
    }
  }

  private handleBinaryFrame(buffer: ArrayBuffer): void {
    let frame;
    try {
      frame = decodeBinaryFrame(buffer);
    } catch (e) {
      // OPS-STREAM: Never overwrite state on malformed / unsupported / truncated packets.
      this.malformedCount += 1;
      this.lastError = e instanceof Error ? e.message : String(e);
      this.requestSnapshot();
      return;
    }

    // OPS-STREAM: Must receive FullSnapshot before applying any Delta.
    if (!this.hasFullSnapshot && frame.frameType !== 'full_snapshot') {
      this.requestSnapshot();
      return;
    }

    // Detect sequence gaps and request FullSnapshot resync without applying partial delta.
    if (this.lastSeq > 0 && frame.seq !== this.lastSeq + 1) {
      this.seqGapCount += 1;
      if (frame.frameType !== 'full_snapshot') {
        this.requestSnapshot();
        return;
      }
    }

    this.lastSeq = frame.seq;
    this.lastFrameType = frame.frameType;
    this.negotiatedHz = frame.negotiatedHz;
    this.framesReceived += 1;
    this.queueCapacity = frame.queueCapacity;
    this.queuePeak = frame.queuePeak;
    this.queueDropped = frame.queueDropped;
    this.leaseActiveFromStream = frame.leaseActive;
    this.lastError = '';

    if (frame.frameType === 'full_snapshot') {
      const nextMap = new Map<string, PollSnapshot>();
      for (const rec of frame.records) {
        if (rec.recordOp === 'remove') continue;
        const prev = this.deviceMap.get(rec.id);
        nextMap.set(rec.id, mergeRecord(prev, rec));
      }
      this.deviceMap = nextMap;
      this.hasFullSnapshot = true;
      this.publishSorted(frame.serverTsMs);
    } else if (frame.records.length > 0) {
      for (const rec of frame.records) {
        if (rec.recordOp === 'remove') {
          this.deviceMap.delete(rec.id);
        } else {
          const prev = this.deviceMap.get(rec.id);
          this.deviceMap.set(rec.id, mergeRecord(prev, rec));
        }
      }
      this.publishSorted(frame.serverTsMs);
    }
  }

  private publishSorted(serverTsMs = Date.now()): void {
    const next = Array.from(this.deviceMap.values()).sort((a, b) => a.id.localeCompare(b.id));
    this.devices = next;
    for (const cb of this.listeners) {
      cb(next, serverTsMs);
    }
  }
}

function mergeRecord(prev: PollSnapshot | undefined, rec: DecodedDeviceRecord): PollSnapshot {
  let logs: DeviceLogEvent[] = prev ? prev.logs : [];
  if (rec.recent_log) {
    const tail = logs[logs.length - 1];
    const same =
      tail &&
      tail.at_ms === rec.recent_log.at_ms &&
      tail.request_id === rec.recent_log.request_id &&
      tail.message === rec.recent_log.message;
    if (!same) {
      logs = [...logs.slice(-(LOG_LIMIT - 1)), rec.recent_log];
    }
  }
  return {
    id: rec.id,
    name: rec.name,
    protocol: rec.protocol,
    running: rec.running,
    phase: rec.phase,
    quality: rec.quality,
    revision: rec.revision,
    poll_interval_ms: rec.poll_interval_ms,
    request_id: rec.request_id,
    in_flight: rec.in_flight,
    successes: rec.successes,
    failures: rec.failures,
    backoff_ms: rec.backoff_ms,
    last: rec.last,
    last_values: rec.last_values,
    last_success_ms: rec.last_success_ms,
    logs,
    logs_dropped: rec.logs_dropped,
  };
}
