import { hostBridge } from './hostBridge';

export type ReadFunction = 'coils' | 'holding_registers';

export interface ProtocolCandidate {
  interface: string;
  protocol: string;
  default_port: number | null;
  status: string;
  note: string;
}

export interface SeriesEntry {
  series: string;
  modules_or_cpus: string[];
  candidates: ProtocolCandidate[];
}

export interface VendorEntry {
  vendor: string;
  series_list: SeriesEntry[];
}

export interface PlcTestConfig {
  schema_version: number;
  name: string;
  vendor: string;
  series: string;
  cpu_or_module: string;
  interface: string;
  protocol: string;
  host: string;
  port: number;
  unit_id: number;
  timeout_ms: number;
  read_function: ReadFunction;
  address: number;
  count: number;
}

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
  const data = await res.json();
  if (!res.ok) {
    throw new Error((data as { error?: string }).error ?? `HTTP ${res.status}`);
  }
  return data as T;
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

export async function saveConfig(path: string, config: PlcTestConfig): Promise<{ saved_path: string }> {
  const res = await fetch(`${base()}/api/config/save`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, config }),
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
