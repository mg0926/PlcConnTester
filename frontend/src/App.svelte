<script lang="ts">
  import { onMount } from 'svelte';
  import {
    fetchCatalog,
    testRead,
    testWrite,
    type PlcReadResult,
    type PlcTestConfig,
    type VendorEntry,
  } from './lib/api';
  import ConfigDialog from './lib/ConfigDialog.svelte';
  import CandidateStatus from './lib/CandidateStatus.svelte';
  import AttemptStages from './lib/AttemptStages.svelte';
  import PollPanel from './lib/PollPanel.svelte';
  import StreamLeaseBar from './lib/StreamLeaseBar.svelte';
  import TierControlBar from './lib/TierControlBar.svelte';
  import AgvViewport from './lib/AgvViewport.svelte';
  import AlarmVirtualTable from './lib/AlarmVirtualTable.svelte';
  import TouchLockBar from './lib/TouchLockBar.svelte';
  import { canRead, hasDriver, isInternal, isMc, isModbus, isSerial, newSimulatorConfig, selection } from './lib/catalog';
  import { hostBridge } from './lib/hostBridge';
  import { installOpsGuard } from './lib/opsGuard';
  import { AlarmStore } from './lib/alarmStore.svelte';
  import { LeaseStore } from './lib/leaseStore.svelte';
  import { TelemetryStreamStore } from './lib/streamStore.svelte';
  import { TierStore } from './lib/tierStore.svelte';
  import { TouchLockStore } from './lib/touchLockStore.svelte';

  interface LogEntry {
    timestamp: string;
    action: string;
    result: PlcReadResult;
  }

  const leaseStore = new LeaseStore();
  const streamStore = new TelemetryStreamStore();
  const alarmStore = new AlarmStore();
  const tierStore = new TierStore();
  const touchLock = new TouchLockStore();

  let catalog = $state<VendorEntry[]>([]);
  let configPath = $state(hostBridge.getDefaultConfigPath());
  let statusMessage = $state('준비 완료');
  let errorMessage = $state<string | null>(null);
  let busy = $state(false);
  let writeValue = $state(777);
  let validWrite = $derived(Number.isInteger(writeValue) && writeValue >= 0 && writeValue <= 65535);
  let lastWrite = $state(false);
  let lastResult = $state<PlcReadResult | null>(null);
  let logs = $state<LogEntry[]>([]);

  let config = $state<PlcTestConfig | null>(null);
  let editing = $state(false);
  let candidate = $derived(config && selection(catalog, config).candidate);

  function applyConfig(normalized: PlcTestConfig, path: string) {
    config = normalized;
    configPath = path;
    lastResult = null;
    errorMessage = null;
    statusMessage = `활성 설정 적용: ${normalized.name}`;
  }

  async function handleTestRead() {
    if (touchLock.locked || !config || !canRead(config) || busy) return;
    busy = true;
    errorMessage = null;
    try {
      const result = await testRead(config);
      lastResult = result;
      lastWrite = false;
      logs = [
        {
          timestamp: new Date().toLocaleTimeString('ko-KR'),
          action: `${config.name} · READ (${config.read_function} @${config.address} x${config.count})`,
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
    if (touchLock.locked || !config || !isModbus(config) || !validWrite || busy) return;
    busy = true;
    errorMessage = null;
    try {
      const result = await testWrite(
        {
          host: config.host,
          port: config.port,
          unit_id: config.unit_id,
          timeout_ms: config.timeout_ms,
          address: config.address,
          value: writeValue,
        },
        leaseStore.auth,
      );
      lastResult = result;
      lastWrite = true;
      logs = [
        {
          timestamp: new Date().toLocaleTimeString('ko-KR'),
          action: `${config.name} · WRITE (HR @${config.address} = ${writeValue})`,
          result,
        },
        ...logs.slice(0, 49),
      ];
      statusMessage = result.read_succeeded
        ? `쓰기 성공 (${result.elapsed_ms}ms)`
        : `쓰기 실패: ${result.error ?? '알 수 없는 오류'}`;
    } catch (e) {
      leaseStore.handleControlError(e);
      errorMessage = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function loadCatalog() {
    busy = true;
    errorMessage = null;
    try {
      catalog = await fetchCatalog();
      config = newSimulatorConfig(catalog);
      statusMessage = `PLC 카탈로그 ${catalog.length}개 항목 로드 완료 (호스트: ${hostBridge.hostType})`;
    } catch (e) {
      errorMessage = `백엔드 연결 실패: ${e instanceof Error ? e.message : String(e)}`;
    } finally {
      busy = false;
    }
  }

  $effect(() => {
    if (touchLock.locked && editing) {
      editing = false;
    }
    if (typeof document !== 'undefined') {
      document.documentElement.classList.toggle(
        'ops-restricted',
        hostBridge.hostType === 'tauri' || touchLock.locked,
      );
    }
  });

  onMount(() => {
    const stopOpsGuard = installOpsGuard({
      hostType: hostBridge.hostType,
      isLocked: () => touchLock.locked,
    });
    const stopLease = leaseStore.start();
    const stopStream = streamStore.start(leaseStore.clientId);
    const stopAlarmFeed = streamStore.onDevicesUpdated((devices, serverTsMs) => {
      alarmStore.ingestDevices(devices, serverTsMs);
    });
    const stopTier = tierStore.start(streamStore, alarmStore);
    void loadCatalog();
    return () => {
      stopTier();
      stopAlarmFeed();
      stopStream();
      stopLease();
      touchLock.dispose();
      stopOpsGuard();
    };
  });
</script>

<main class="container">
  <header class="header">
    <div>
      <h1>PlcConnTester</h1>
      <p class="subtitle">PLC 연결 테스트 · 실시간 운영 화면, AGV 뷰포트, 가상 스크롤 알람 및 성능 Tier</p>
    </div>
    <div class="status-pill">{statusMessage}</div>
  </header>

  <TouchLockBar {touchLock} />
  <StreamLeaseBar stream={streamStore} lease={leaseStore} locked={touchLock.locked} />
  <TierControlBar tier={tierStore} locked={touchLock.locked} />

  {#if errorMessage}
    <div class="alert-error">{errorMessage}</div>
  {/if}

  <section class="card" aria-label="활성 설정">
    <div class="section-header">
      <h2>활성 연결 설정</h2>
      <button onclick={() => !touchLock.locked && (editing = true)} disabled={touchLock.locked || busy || !config}>설정 열기</button>
    </div>
    {#if config}
      <strong>{config.name}</strong>
      <div>{config.vendor} → {config.series} → {config.cpu} → {config.module} → {config.protocol}</div>
      <div class="muted">
        {config.interface}
        {#if config.interface === 'Ethernet'} · {config.host}:{config.port}
        {:else if isSerial(config.interface)} · {config.serial_port} / {config.baudrate} baud{/if}
      </div>
      {#if candidate}<CandidateStatus {candidate} supported={hasDriver(config)} />{/if}
      {#if canRead(config)}
        <div class="muted">
          {#if isMc(config)}3E 바이너리 · D 워드
          {:else if isInternal(config)}내부 시뮬레이터 · 시드 {config.seed ?? 1} · {config.read_function === 'coils' ? '비트' : '워드'}
          {:else}Unit ID {config.unit_id} · {config.read_function}{/if}
          · 시작 주소 {config.address} · 개수 {config.count} · 타임아웃 {config.timeout_ms} ms · 폴링 {config.poll_interval_ms ?? 100} ms
        </div>
        <div class="row actions">
          <button class="primary" onclick={handleTestRead} disabled={touchLock.locked || busy}>1회 읽기 실행</button>
          {#if isModbus(config)}
            <input type="number" aria-label="쓸 값" bind:value={writeValue} min="0" max="65535" class="small-input" disabled={touchLock.locked} />
            <button onclick={handleTestWrite} disabled={touchLock.locked || busy || !validWrite || !leaseStore.isHolder}>
              단일 레지스터 쓰기 (FC 06)
            </button>
          {/if}
        </div>
      {:else if isMc(config)}
        <p>MC 읽기를 사용하려면 설정 창에서 읽기 영역을 ‘D 워드 (3E 바이너리)’로 바꾸세요.</p>
      {/if}
    {:else}
      <p class="muted">활성 설정이 없습니다.</p>
      {#if !busy}<button onclick={loadCatalog} disabled={touchLock.locked}>카탈로그 다시 불러오기</button>{/if}
    {/if}
  </section>

  {#if editing && config && !touchLock.locked}
    <ConfigDialog {catalog} initial={config} initialPath={configPath}
      onapply={applyConfig} ondismiss={() => editing = false} />
  {/if}

  <PollPanel {config} stream={streamStore} lease={leaseStore} locked={touchLock.locked} />

  <AgvViewport stream={streamStore} tier={tierStore} />

  <AlarmVirtualTable alarms={alarmStore} locked={touchLock.locked} />

  {#if lastResult}
    <section class="card">
      <h2>3단계 분리 판정 결과 ({lastResult.elapsed_ms} ms)</h2>
      <AttemptStages result={lastResult} internal={config ? isInternal(config) : false} write={lastWrite} />
      {#if lastResult.values.length > 0}
        <p><strong>{lastWrite ? '쓴 값' : '읽은 값'}:</strong> [{lastResult.values.join(', ')}]</p>
      {/if}
      <p class="hex"><strong>TX:</strong> {lastResult.raw_tx_hex || '-'}</p>
      <p class="hex"><strong>RX:</strong> {lastResult.raw_rx_hex || '-'}</p>
    </section>
  {/if}

  <section class="card">
    <h2>최근 통신 로그</h2>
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
  :global(:root) {
    color-scheme: dark;
    --bg-canvas: #0b1120;
    --bg-surface: #131c31;
    --bg-elevated: #1e293b;
    --bg-input: #090f1d;
    --border-subtle: #263449;
    --border-strong: #475569;
    --text-primary: #e2e8f0;
    --text-muted: #94a3b8;
    --accent: #3b82f6;
    --accent-hover: #2563eb;
  }
  :global(html),
  :global(body) {
    margin: 0;
    font-family: 'Segoe UI', system-ui, sans-serif;
    background: var(--bg-canvas);
    color: var(--text-primary);
    color-scheme: dark;
  }
  :global(*::-webkit-scrollbar) {
    width: 10px;
    height: 10px;
  }
  :global(*::-webkit-scrollbar-track) {
    background: var(--bg-canvas);
  }
  :global(*::-webkit-scrollbar-thumb) {
    background: #334155;
    border-radius: 999px;
    border: 2px solid var(--bg-canvas);
  }
  :global(*::-webkit-scrollbar-thumb:hover) {
    background: #475569;
  }
  :global(html.ops-restricted body) {
    user-select: none;
    -webkit-user-select: none;
  }
  :global(html.ops-restricted input),
  :global(html.ops-restricted textarea),
  :global(html.ops-restricted select) {
    user-select: text;
    -webkit-user-select: text;
  }
  .container {
    max-width: 1120px;
    margin: 0 auto;
    padding: 20px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .header, .section-header {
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
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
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
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: 10px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .small-input {
    width: 110px;
  }
  .actions {
    margin-top: 8px;
  }
  :global(input),
  :global(select) {
    background: var(--bg-input);
    color: #f8fafc;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    padding: 7px 10px;
    font-size: 0.9rem;
    color-scheme: dark;
  }
  :global(input:focus-visible),
  :global(select:focus-visible),
  :global(button:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  :global(button) {
    background: #1e293b;
    color: #f8fafc;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    padding: 8px 14px;
    cursor: pointer;
    font-weight: 600;
    transition: background 0.15s ease, border-color 0.15s ease;
  }
  :global(button:hover:not(:disabled)) {
    background: #334155;
  }
  :global(button.primary) {
    background: var(--accent-hover);
    border-color: var(--accent);
  }
  :global(button.primary:hover:not(:disabled)) {
    background: #1d4ed8;
  }
  :global(button:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .hex {
    font-family: Consolas, monospace;
    font-size: 0.82rem;
    color: #94a3b8;
    margin: 2px 0;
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
