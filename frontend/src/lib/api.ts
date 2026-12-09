import { hostBridge } from './hostBridge';
import type { DeviceQuality } from './binaryProtocol';

export type ReadFunction = 'coils' | 'holding_registers';

export interface ProtocolCandidate {
  interface: string;
  protocol: string;
  default_port: number | null;
  status: string;
  note: string;
}

export interface ModuleEntry {
  module: string;
  candidates: ProtocolCandidate[];
}

export interface CpuEntry {
  cpu: string;
  modules: ModuleEntry[];
}

export interface SeriesEntry {
  series: string;
  cpus: CpuEntry[];
}

export interface VendorEntry {
  vendor: string;
  series_list: SeriesEntry[];
}

export interface PlcTestConfig {
  schema_version: 2;
  name: string;
  vendor: string;
  series: string;
  cpu: string;
  module: string;
  interface: string;
  protocol: string;
  host: string;
  port: number;
  serial_port: string;
  baudrate: number;
  unit_id: number;
  timeout_ms: number;
  read_function: ReadFunction;
  address: number;
  count: number;
  poll_interval_ms?: number;
  seed?: number;
}

type NumericInput = 'port' | 'unit_id' | 'baudrate' | 'timeout_ms' | 'address' | 'count';
export type ConfigDraft = Omit<PlcTestConfig, NumericInput> & Record<NumericInput, number | undefined>;

export interface LoadConfigResult {
  config: PlcTestConfig;
  recovered_from_backup: boolean;
  recovery_reason: string | null;
}

export interface PlcReadResult {
  connected: boolean;
  protocol_responded: boolean;
  read_succeeded: boolean;
  values: number[] | Uint16Array;
  exception_code: number | null;
  error: string | null;
  elapsed_ms: number;
  raw_tx_hex: string;
  raw_rx_hex: string;
}

export interface DeviceLogEvent {
  at_ms: number;
  request_id: number;
  message: string;
}

export interface PollSnapshot {
  id: string;
  name: string;
  protocol: string;
  running: boolean;
  phase: 'starting' | 'polling' | 'backoff' | 'stopped';
  quality?: DeviceQuality;
  revision?: number;
  poll_interval_ms: number;
  request_id: number;
  in_flight?: boolean;
  successes: number;
  failures: number;
  backoff_ms: number;
  last: PlcReadResult | null;
  last_values: number[] | Uint16Array;
  last_success_ms: number | null;
  logs: DeviceLogEvent[];
  logs_dropped: number;
}

export interface LeaseEvent {
  at_ms: number;
  epoch: number;
  kind: string;
  actor: string;
  detail: string;
}

export interface LeaseStatus {
  active: boolean;
  holder_id: string | null;
  holder_name: string | null;
  host_type: string | null;
  acquired_at_ms: number | null;
  expires_at_ms: number | null;
  ttl_ms: number;
  remaining_ms: number;
  epoch: number;
  recent_events: LeaseEvent[];
}

export interface LeaseGrant {
  token: string;
  status: LeaseStatus;
}

export interface TakeoverGrant {
  token: string;
  previous_holder: string | null;
  status: LeaseStatus;
}

export interface LeaseAuth {
  token?: string | null;
  clientId?: string;
}

export class ApiHttpError extends Error {
  readonly status: number;
  readonly code?: string;
  readonly holder?: LeaseStatus;

  constructor(message: string, status: number, code?: string, holder?: LeaseStatus) {
    super(message);
    this.name = 'ApiHttpError';
    this.status = status;
    this.code = code;
    this.holder = holder;
  }
}

// Old v2 profiles do not contain the new fields. Zero is a valid seed.
export function withPollDefaults<T extends Pick<PlcTestConfig, 'poll_interval_ms' | 'seed'>>(config: T) {
  return { ...config, poll_interval_ms: config.poll_interval_ms ?? 100, seed: config.seed ?? 1 };
}

const base = () => hostBridge.getApiBaseUrl();

// OPS-HOST: 모든 REST 요청에 cache: 'no-store'를 강제해 구버전 응답 캐시를 차단한다.
function apiFetch(path: string, init: RequestInit = {}): Promise<Response> {
  return fetch(`${base()}${path}`, { ...init, cache: 'no-store' });
}

function leaseHeaders(auth?: LeaseAuth, json = false): Record<string, string> {
  const headers: Record<string, string> = {};
  if (json) headers['Content-Type'] = 'application/json';
  if (auth?.token) headers['X-Lease-Token'] = auth.token;
  if (auth?.clientId) headers['X-Client-Id'] = auth.clientId;
  return headers;
}

async function parseOrThrow<T>(res: Response): Promise<T> {
  if (!res.ok) {
    // Axum's JSON extractor can reject out-of-range numbers before the handler,
    // in which case the diagnostic is plain text rather than an {error} body.
    const body = await res.text();
    let message = body;
    let code: string | undefined;
    let holder: LeaseStatus | undefined;
    try {
      const data = JSON.parse(body);
      if (typeof data?.error === 'string') message = data.error;
      if (typeof data?.code === 'string') code = data.code;
      if (data?.holder && typeof data.holder === 'object') holder = data.holder as LeaseStatus;
    } catch { /* Plain-text error. */ }
    throw new ApiHttpError(message || `HTTP ${res.status}`, res.status, code, holder);
  }
  return res.json() as Promise<T>;
}

export async function fetchCatalog(): Promise<VendorEntry[]> {
  const res = await apiFetch('/api/catalog', { signal: AbortSignal.timeout(6000) });
  return parseOrThrow<VendorEntry[]>(res);
}

export async function loadConfig(path: string): Promise<LoadConfigResult> {
  const res = await apiFetch('/api/config/load', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  });
  return parseOrThrow<LoadConfigResult>(res);
}

// A cleared numeric input must not silently become a serde default. For
// non-Ethernet leaves the canonical model uses 0 for an unused TCP port.
function configPayload(draft: ConfigDraft) {
  return { ...withPollDefaults(draft), port: draft.interface !== 'Ethernet' ? draft.port ?? 0 : draft.port };
}
const preserveBlank = (_key: string, value: unknown) => value === undefined ? null : value;

export async function validateConfig(draft: ConfigDraft): Promise<PlcTestConfig> {
  const res = await apiFetch('/api/config/validate', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(configPayload(draft), preserveBlank),
  });
  return parseOrThrow<PlcTestConfig>(res);
}

export async function saveConfig(path: string, draft: ConfigDraft): Promise<{ saved_path: string }> {
  const res = await apiFetch('/api/config/save', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, config: configPayload(draft) }, preserveBlank),
  });
  return parseOrThrow<{ saved_path: string }>(res);
}

export async function testRead(config: PlcTestConfig): Promise<PlcReadResult> {
  const res = await apiFetch('/api/plc/test-read', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(config),
  });
  return parseOrThrow<PlcReadResult>(res);
}

export async function fetchPolls(signal?: AbortSignal): Promise<PollSnapshot[]> {
  const res = await apiFetch('/api/poll', { signal });
  const list = await parseOrThrow<PollSnapshot[]>(res);
  if (!Array.isArray(list)) throw new Error('백엔드에서 장비 목록을 받지 못했습니다.');
  return list;
}

export async function startPoll(id: string, config: PlcTestConfig, auth?: LeaseAuth): Promise<PollSnapshot> {
  const res = await apiFetch(`/api/poll/${encodeURIComponent(id)}/start`, {
    method: 'POST',
    headers: leaseHeaders(auth, true),
    body: JSON.stringify(withPollDefaults(config)),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<PollSnapshot>(res);
}

export async function stopPoll(id: string, auth?: LeaseAuth): Promise<PollSnapshot> {
  const res = await apiFetch(`/api/poll/${encodeURIComponent(id)}/stop`, {
    method: 'POST',
    headers: leaseHeaders(auth, false),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<PollSnapshot>(res);
}

export async function resetPoll(id: string, auth?: LeaseAuth): Promise<PollSnapshot> {
  const res = await apiFetch(`/api/poll/${encodeURIComponent(id)}/reset`, {
    method: 'POST',
    headers: leaseHeaders(auth, false),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<PollSnapshot>(res);
}

export async function testWrite(
  params: {
    host: string;
    port: number;
    unit_id: number;
    timeout_ms: number;
    address: number;
    value: number;
  },
  auth?: LeaseAuth,
): Promise<PlcReadResult> {
  const res = await apiFetch('/api/plc/test-write', {
    method: 'POST',
    headers: leaseHeaders(auth, true),
    body: JSON.stringify(params),
  });
  return parseOrThrow<PlcReadResult>(res);
}

export async function fetchLease(signal?: AbortSignal): Promise<LeaseStatus> {
  const res = await apiFetch('/api/lease', { signal });
  return parseOrThrow<LeaseStatus>(res);
}

export async function acquireLease(req: {
  client_id: string;
  client_name?: string;
  host_type?: string;
  ttl_ms?: number;
}): Promise<LeaseGrant> {
  const res = await apiFetch('/api/lease/acquire', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(req),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<LeaseGrant>(res);
}

export async function renewLease(req: {
  client_id: string;
  token: string;
  ttl_ms?: number;
}): Promise<LeaseGrant> {
  const res = await apiFetch('/api/lease/renew', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(req),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<LeaseGrant>(res);
}

export async function releaseLease(req: {
  client_id: string;
  token: string;
}): Promise<LeaseStatus> {
  const res = await apiFetch('/api/lease/release', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(req),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<LeaseStatus>(res);
}

export async function takeoverLease(req: {
  client_id: string;
  client_name?: string;
  host_type?: string;
  reason?: string;
  admin_key?: string;
  force: boolean;
  ttl_ms?: number;
}): Promise<TakeoverGrant> {
  const res = await apiFetch('/api/lease/takeover', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(req),
    signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<TakeoverGrant>(res);
}
