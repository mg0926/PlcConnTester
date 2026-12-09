import { hostBridge } from './hostBridge';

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
  values: number[];
  exception_code: number | null;
  error: string | null;
  elapsed_ms: number;
  raw_tx_hex: string;
  raw_rx_hex: string;
}

export interface PollSnapshot {
  id: string;
  name: string;
  protocol: string;
  running: boolean;
  phase: 'starting' | 'polling' | 'backoff' | 'stopped';
  poll_interval_ms: number;
  request_id: number;
  in_flight?: boolean;
  successes: number;
  failures: number;
  backoff_ms: number;
  last: PlcReadResult | null;
  last_values: number[];
  last_success_ms: number | null;
  logs: { at_ms: number; request_id: number; message: string }[];
  logs_dropped: number;
}

// Old v2 profiles do not contain the new fields. Zero is a valid seed.
export function withPollDefaults<T extends Pick<PlcTestConfig, 'poll_interval_ms' | 'seed'>>(config: T) {
  return { ...config, poll_interval_ms: config.poll_interval_ms ?? 100, seed: config.seed ?? 1 };
}

const base = () => hostBridge.getApiBaseUrl();

async function parseOrThrow<T>(res: Response): Promise<T> {
  if (!res.ok) {
    // Axum's JSON extractor can reject out-of-range numbers before the handler,
    // in which case the diagnostic is plain text rather than an {error} body.
    const body = await res.text();
    let message = body;
    try {
      const data = JSON.parse(body);
      if (typeof data?.error === 'string') message = data.error;
    } catch { /* Plain-text error. */ }
    throw new Error(message || `HTTP ${res.status}`);
  }
  return res.json() as Promise<T>;
}

export async function fetchCatalog(): Promise<VendorEntry[]> {
  const res = await fetch(`${base()}/api/catalog`, { signal: AbortSignal.timeout(6000) });
  return parseOrThrow<VendorEntry[]>(res);
}

export async function loadConfig(path: string): Promise<LoadConfigResult> {
  const res = await fetch(`${base()}/api/config/load`, {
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
  const res = await fetch(`${base()}/api/config/validate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(configPayload(draft), preserveBlank),
  });
  return parseOrThrow<PlcTestConfig>(res);
}

export async function saveConfig(path: string, draft: ConfigDraft): Promise<{ saved_path: string }> {
  const res = await fetch(`${base()}/api/config/save`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, config: configPayload(draft) }, preserveBlank),
  });
  return parseOrThrow<{ saved_path: string }>(res);
}

export async function testRead(config: PlcTestConfig): Promise<PlcReadResult> {
  const res = await fetch(`${base()}/api/plc/test-read`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(config),
  });
  return parseOrThrow<PlcReadResult>(res);
}

export async function fetchPolls(signal: AbortSignal): Promise<PollSnapshot[]> {
  const res = await fetch(`${base()}/api/poll`, { signal, cache: 'no-store' });
  const list = await parseOrThrow<PollSnapshot[]>(res);
  if (!Array.isArray(list)) throw new Error('백엔드에서 장비 목록을 받지 못했습니다.');
  return list;
}

export async function startPoll(id: string, config: PlcTestConfig): Promise<PollSnapshot> {
  const res = await fetch(`${base()}/api/poll/${encodeURIComponent(id)}/start`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(withPollDefaults(config)), signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<PollSnapshot>(res);
}

export async function stopPoll(id: string): Promise<PollSnapshot> {
  const res = await fetch(`${base()}/api/poll/${encodeURIComponent(id)}/stop`, {
    method: 'POST', signal: AbortSignal.timeout(6000),
  });
  return parseOrThrow<PollSnapshot>(res);
}

export async function testWrite(params: {
  host: string;
  port: number;
  unit_id: number;
  timeout_ms: number;
  address: number;
  value: number;
}): Promise<PlcReadResult> {
  const res = await fetch(`${base()}/api/plc/test-write`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  return parseOrThrow<PlcReadResult>(res);
}
