<script lang="ts">
  import { onMount } from 'svelte';
  import {
    fetchCatalog,
    loadConfig,
    saveConfig,
    testRead,
    testWrite,
    type PlcReadResult,
    type PlcTestConfig,
    type VendorEntry,
  } from './lib/api';
  import { hostBridge } from './lib/hostBridge';

  interface LogEntry {
    timestamp: string;
    action: string;
    result: PlcReadResult;
  }

  let catalog = $state<VendorEntry[]>([]);
  let configPath = $state(hostBridge.getDefaultConfigPath());
  let statusMessage = $state('준비 완료');
  let errorMessage = $state<string | null>(null);
  let busy = $state(false);
  let writeValue = $state(777);
  let lastResult = $state<PlcReadResult | null>(null);
  let logs = $state<LogEntry[]>([]);

  let config = $state<PlcTestConfig>({
    schema_version: 1,
    name: '로컬 가상 PLC 테스트',
    vendor: 'Simulator (내장/가상 PLC)',
    series: 'Mock Modbus TCP Server',
    cpu_or_module: 'scripts/mock_plc_server.py (127.0.0.1:5020)',
    interface: 'Ethernet',
    protocol: 'Modbus TCP',
    host: '127.0.0.1',
    port: 5020,
    unit_id: 1,
    timeout_ms: 2000,
    read_function: 'holding_registers',
    address: 0,
    count: 5,
  });

  let selectedVendor = $derived(catalog.find((v) => v.vendor === config.vendor));

  let selectedSeries = $derived(
    selectedVendor?.series_list.find((s) => s.series === config.series)
  );

  let protocolCandidates = $derived(selectedSeries?.candidates ?? []);
  let candidateIndex = $derived(protocolCandidates.findIndex(
    (c) => c.protocol === config.protocol && c.interface === config.interface
  ));
  let canTest = $derived(config.interface === 'Ethernet' && config.protocol === 'Modbus TCP');

  function onVendorChange(vendorName: string) {
    config.vendor = vendorName;
    const v = catalog.find((item) => item.vendor === vendorName);
    const firstSeries = v?.series_list[0];
    if (firstSeries) {
      config.series = firstSeries.series;
      config.cpu_or_module = firstSeries.modules_or_cpus[0] ?? '';
      const firstCand = firstSeries.candidates[0];
      if (firstCand) {
        config.interface = firstCand.interface;
        config.protocol = firstCand.protocol;
        if (firstCand.default_port) {
          config.port = firstCand.default_port;
        }
      }
    }
  }

  function onSeriesChange(seriesName: string) {
    config.series = seriesName;
    const s = selectedVendor?.series_list.find((item) => item.series === seriesName);
    if (s) {
      config.cpu_or_module = s.modules_or_cpus[0] ?? '';
      const firstCand = s.candidates[0];
      if (firstCand) {
        config.interface = firstCand.interface;
        config.protocol = firstCand.protocol;
        if (firstCand.default_port) {
          config.port = firstCand.default_port;
        }
      }
    }
  }

  function onProtocolChange(index: number) {
    const cand = protocolCandidates[index];
    if (cand) {
      config.protocol = cand.protocol;
      config.interface = cand.interface;
      if (cand.default_port) {
        config.port = cand.default_port;
      }
    }
  }

  function resetNewConfig() {
    errorMessage = null;
    statusMessage = '새 설정으로 초기화했습니다.';
    config = {
      schema_version: 1,
      name: '새 PLC 연결 테스트',
      vendor: catalog[0]?.vendor ?? 'Simulator (내장/가상 PLC)',
      series: catalog[0]?.series_list[0]?.series ?? 'Mock Modbus TCP Server',
      cpu_or_module: catalog[0]?.series_list[0]?.modules_or_cpus[0] ?? '',
      interface: 'Ethernet',
      protocol: 'Modbus TCP',
      host: '127.0.0.1',
      port: 5020,
      unit_id: 1,
      timeout_ms: 2000,
      read_function: 'holding_registers',
      address: 0,
      count: 5,
    };
  }

  async function handleSave() {
    busy = true;
    errorMessage = null;
    try {
      const res = await saveConfig(configPath, config);
      statusMessage = `설정 저장 완료: ${res.saved_path}`;
    } catch (e) {
      errorMessage = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function handleLoad() {
    busy = true;
    errorMessage = null;
    try {
      const res = await loadConfig(configPath);
      config = res.config;
      statusMessage = res.recovered_from_backup
        ? `백업(.bak)에서 자동 복구됨: ${res.recovery_reason ?? ''}`
        : `설정 불러오기 완료: ${configPath}`;
    } catch (e) {
      errorMessage = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function handleTestRead() {
    busy = true;
    errorMessage = null;
    try {
      const result = await testRead(config);
      lastResult = result;
      logs = [
        {
          timestamp: new Date().toLocaleTimeString('ko-KR'),
          action: `READ (${config.read_function} @${config.address} x${config.count})`,
          result,
        },
        ...logs.slice(0, 49),
      ];
      statusMessage = result.read_succeeded
        ? `읽기 성공 (${result.elapsed_ms}ms)`
        : `읽기 실패: ${result.error ?? '알 수 없는 오류'}`;
    } catch (e) {
      errorMessage = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function handleTestWrite() {
    busy = true;
    errorMessage = null;
    try {
      const result = await testWrite({
        host: config.host,
        port: config.port,
        unit_id: config.unit_id,
        timeout_ms: config.timeout_ms,
        address: config.address,
        value: writeValue,
      });
      lastResult = result;
      logs = [
        {
          timestamp: new Date().toLocaleTimeString('ko-KR'),
          action: `WRITE (HR @${config.address} = ${writeValue})`,
          result,
        },
        ...logs.slice(0, 49),
      ];
      statusMessage = result.read_succeeded
        ? `쓰기 성공 (${result.elapsed_ms}ms)`
        : `쓰기 실패: ${result.error ?? '알 수 없는 오류'}`;
    } catch (e) {
      errorMessage = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  onMount(async () => {
    try {
      catalog = await fetchCatalog();
      statusMessage = `PLC 카탈로그 ${catalog.length}개 항목 로드 완료 (호스트: ${hostBridge.hostType})`;
    } catch (e) {
      errorMessage = `백엔드 연결 실패: ${e instanceof Error ? e.message : String(e)}`;
    }
  });
</script>

<main class="container">
  <header class="header">
    <div>
      <h1>PlcConnTester</h1>
      <p class="subtitle">PLC 연결 테스트 및 3단계 분리 판정 워크벤치 (MVP 1단계)</p>
    </div>
    <div class="status-pill">{statusMessage}</div>
  </header>

  {#if errorMessage}
    <div class="alert-error">{errorMessage}</div>
  {/if}

  <section class="card">
    <h2>1. 설정 파일 관리 (JSON / TOML 저장 · .bak 복구)</h2>
    <div class="row">
      <input type="text" bind:value={configPath} placeholder="configs/default_plc.json" class="grow" />
      <button onclick={resetNewConfig} disabled={busy}>새로 만들기</button>
      <button onclick={handleLoad} disabled={busy}>불러오기</button>
      <button class="primary" onclick={handleSave} disabled={busy}>저장</button>
    </div>
  </section>

  <div class="grid-2">
    <section class="card">
      <h2>2. PLC 카탈로그 선택</h2>
      <label>
        <span>프로필 이름</span>
        <input type="text" bind:value={config.name} />
      </label>
      <label>
        <span>제조사</span>
        <select value={config.vendor} onchange={(e) => onVendorChange(e.currentTarget.value)}>
          {#if !selectedVendor}<option value={config.vendor}>{config.vendor} (저장값)</option>{/if}
          {#each catalog as v}
            <option value={v.vendor}>{v.vendor}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>시리즈</span>
        <select value={config.series} onchange={(e) => onSeriesChange(e.currentTarget.value)}>
          {#if !selectedSeries}<option value={config.series}>{config.series} (저장값)</option>{/if}
          {#each selectedVendor?.series_list ?? [] as s}
            <option value={s.series}>{s.series}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>CPU / 통신 모듈</span>
        <select bind:value={config.cpu_or_module}>
          {#if !selectedSeries?.modules_or_cpus.includes(config.cpu_or_module)}
            <option value={config.cpu_or_module}>{config.cpu_or_module} (저장값)</option>
          {/if}
          {#each selectedSeries?.modules_or_cpus ?? [] as m}
            <option value={m}>{m}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>인터페이스 / 프로토콜</span>
        <select value={candidateIndex} onchange={(e) => onProtocolChange(Number(e.currentTarget.value))}>
          {#if candidateIndex < 0}
            <option value={-1}>{config.interface} / {config.protocol} (저장값)</option>
          {/if}
          {#each protocolCandidates as c, i}
            <option value={i}>{c.interface} / {c.protocol} ({c.status})</option>
          {/each}
        </select>
      </label>
      {#if protocolCandidates[candidateIndex]}
        <p class="muted">{protocolCandidates[candidateIndex].note}</p>
      {/if}
    </section>

    <section class="card">
      <h2>3. 접속 및 읽기·쓰기 설정</h2>
      <div class="grid-2">
        <label>
          <span>호스트 IP</span>
          <input type="text" bind:value={config.host} />
        </label>
        <label>
          <span>포트</span>
          <input type="number" bind:value={config.port} min="1" max="65535" />
        </label>
        <label>
          <span>Unit ID</span>
          <input type="number" bind:value={config.unit_id} min="0" max="255" />
        </label>
        <label>
          <span>타임아웃 (ms)</span>
          <input type="number" bind:value={config.timeout_ms} min="50" max="60000" />
        </label>
      </div>
      <div class="grid-3">
        <label>
          <span>영역</span>
          <select bind:value={config.read_function}>
            <option value="holding_registers">Holding Registers (FC 03)</option>
            <option value="coils">Coils (FC 01)</option>
          </select>
        </label>
        <label>
          <span>시작 주소</span>
          <input type="number" bind:value={config.address} min="0" max="65535" />
        </label>
        <label>
          <span>개수</span>
          <input type="number" bind:value={config.count} min="1" max="125" />
        </label>
      </div>

      <div class="row actions">
        <button class="primary" onclick={handleTestRead} disabled={busy || !canTest}>1회 읽기 실행</button>
        <input type="number" bind:value={writeValue} min="0" max="65535" class="small-input" />
        <button onclick={handleTestWrite} disabled={busy || !canTest}>단일 레지스터 쓰기 (FC 06)</button>
      </div>
      {#if !canTest}<p class="muted">이 항목은 연결 후보입니다. 현재 시험 드라이버는 Ethernet / Modbus TCP만 지원합니다.</p>{/if}
    </section>
  </div>

  {#if lastResult}
    <section class="card">
      <h2>4. 3단계 분리 판정 결과 ({lastResult.elapsed_ms} ms)</h2>
      <div class="badges">
        <span class="badge" class:ok={lastResult.connected} class:fail={!lastResult.connected}>
          1. TCP 연결: {lastResult.connected ? '성공' : '실패'}
        </span>
        <span class="badge" class:ok={lastResult.protocol_responded} class:fail={!lastResult.protocol_responded}>
          2. 프로토콜 응답: {lastResult.protocol_responded ? '수신' : '미수신'}
        </span>
        <span class="badge" class:ok={lastResult.read_succeeded} class:fail={!lastResult.read_succeeded}>
          3. 데이터 처리: {lastResult.read_succeeded ? '성공' : '실패'}
        </span>
      </div>
      {#if lastResult.values.length > 0}
        <p><strong>읽은 값:</strong> [{lastResult.values.join(', ')}]</p>
      {/if}
      {#if lastResult.error}
        <p class="err-text"><strong>오류 상세:</strong> {lastResult.error}</p>
      {/if}
      <p class="hex"><strong>TX:</strong> {lastResult.raw_tx_hex || '-'}</p>
      <p class="hex"><strong>RX:</strong> {lastResult.raw_rx_hex || '-'}</p>
    </section>
  {/if}

  <section class="card">
    <h2>5. 최근 통신 로그</h2>
    {#if logs.length === 0}
      <p class="muted">아직 실행된 통신 이력이 없습니다.</p>
    {:else}
      <table>
        <thead>
          <tr>
            <th>시각</th>
            <th>동작</th>
            <th>연결</th>
            <th>응답</th>
            <th>데이터</th>
            <th>결과 / 오류</th>
          </tr>
        </thead>
        <tbody>
          {#each logs as log}
            <tr>
              <td>{log.timestamp}</td>
              <td>{log.action}</td>
              <td>{log.result.connected ? 'OK' : 'FAIL'}</td>
              <td>{log.result.protocol_responded ? 'OK' : 'FAIL'}</td>
              <td>{log.result.read_succeeded ? 'OK' : 'FAIL'}</td>
              <td>{log.result.read_succeeded ? `[${log.result.values.join(', ')}]` : log.result.error}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
</main>

<style>
  :global(body) {
    margin: 0;
    font-family: 'Segoe UI', system-ui, sans-serif;
    background: #0f172a;
    color: #e2e8f0;
  }
  .container {
    max-width: 1120px;
    margin: 0 auto;
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  h1 {
    margin: 0;
    font-size: 1.5rem;
  }
  h2 {
    margin: 0 0 12px 0;
    font-size: 1.05rem;
    color: #93c5fd;
  }
  .subtitle {
    margin: 4px 0 0 0;
    color: #94a3b8;
    font-size: 0.9rem;
  }
  .status-pill {
    background: #1e293b;
    border: 1px solid #334155;
    padding: 8px 12px;
    border-radius: 8px;
    font-size: 0.85rem;
  }
  .alert-error {
    background: #450a0a;
    border: 1px solid #ef4444;
    color: #fecaca;
    padding: 10px 14px;
    border-radius: 8px;
  }
  .card {
    background: #1e293b;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .grid-2 {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .grid-3 {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .grow {
    flex: 1;
  }
  .small-input {
    width: 110px;
  }
  .actions {
    margin-top: 8px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 0.85rem;
    color: #cbd5e1;
  }
  input,
  select {
    background: #0f172a;
    color: #f8fafc;
    border: 1px solid #475569;
    border-radius: 6px;
    padding: 7px 10px;
    font-size: 0.9rem;
  }
  button {
    background: #334155;
    color: #f8fafc;
    border: 1px solid #475569;
    border-radius: 6px;
    padding: 8px 14px;
    cursor: pointer;
    font-weight: 600;
  }
  button.primary {
    background: #2563eb;
    border-color: #3b82f6;
  }
  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .badges {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }
  .badge {
    padding: 6px 12px;
    border-radius: 999px;
    font-size: 0.85rem;
    font-weight: 700;
  }
  .badge.ok {
    background: #064e3b;
    color: #6ee7b7;
    border: 1px solid #10b981;
  }
  .badge.fail {
    background: #450a0a;
    color: #fca5a5;
    border: 1px solid #ef4444;
  }
  .hex {
    font-family: Consolas, monospace;
    font-size: 0.82rem;
    color: #94a3b8;
    margin: 2px 0;
  }
  .err-text {
    color: #fca5a5;
  }
  .muted {
    color: #94a3b8;
    margin: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.85rem;
  }
  th,
  td {
    border-bottom: 1px solid #334155;
    padding: 6px 8px;
    text-align: left;
  }
  th {
    color: #94a3b8;
  }
</style>
