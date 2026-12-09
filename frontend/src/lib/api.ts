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
  const res = await fetch(`${base()}/api/catalog`);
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
  return { ...draft, port: draft.interface !== 'Ethernet' ? draft.port ?? 0 : draft.port };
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
