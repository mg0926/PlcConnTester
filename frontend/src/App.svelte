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

  type NavTab = 'dashboard' | 'connection' | 'data' | 'alarms';

  interface LogEntry {
    timestamp: string;
    action: string;
    result: PlcReadResult;
  }

  const tabs: { id: NavTab; num: string; label: string; hint: string }[] = [
    { id: 'dashboard', num: '01', label: '한눈에 보기', hint: '설비 뷰포트 및 핵심 상태' },
    { id: 'connection', num: '02', label: '연결 테스트', hint: 'PLC 연결 설정 및 3단계 진단' },
    { id: 'data', num: '03', label: '데이터 확인', hint: '실시간 장비 폴링 및 레지스터' },
    { id: 'alarms', num: '04', label: '알람 이력', hint: '가상 스크롤 전체 알람 이력' },
  ];

  const leaseStore = new LeaseStore();
  const streamStore = new TelemetryStreamStore();
  const alarmStore = new AlarmStore();
  const tierStore = new TierStore();
  const touchLock = new TouchLockStore();

  let activeTab = $state<NavTab>('dashboard');
  let isExpertMode = $state(false);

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

  let activeAlarmCount = $derived(alarmStore.count);
  let goodDeviceCount = $derived(
    streamStore.devices.filter((d) => d.quality === 'good').length,
  );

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

<div class="hmi-shell">
  <header class="hmi-header">
    <div class="brand">
      <span class={`conn-led ${streamStore.connectionState}`} aria-hidden="true"></span>
      <h1>PlcConnTester</h1>
      <span class="header-sep" aria-hidden="true">|</span>
      <span class="status-text" title={statusMessage}>{statusMessage}</span>
    </div>

    <div class="header-actions">
      <button
        type="button"
        class="hdr-btn"
        class:expert-on={isExpertMode}
        aria-pressed={isExpertMode}
        onclick={() => (isExpertMode = !isExpertMode)}
      >
        {isExpertMode ? '전문가 모드 ON' : '전문가 모드'}
      </button>
      <button
        type="button"
        class="hdr-btn primary"
        onclick={() => !touchLock.locked && (editing = true)}
        disabled={touchLock.locked || busy || !config}
      >
        설정 열기
      </button>
    </div>
  </header>

  <div class="hmi-status-strip">
    <TouchLockBar {touchLock} />
    <span class="strip-sep" aria-hidden="true"></span>
    <StreamLeaseBar stream={streamStore} lease={leaseStore} locked={touchLock.locked} expertMode={isExpertMode} />
    {#if isExpertMode || tierStore.pendingUpgrade}
      <span class="strip-sep" aria-hidden="true"></span>
      <TierControlBar tier={tierStore} locked={touchLock.locked} />
    {/if}
  </div>

  {#if errorMessage}
    <div class="alert-bar" role="alert">{errorMessage}</div>
  {/if}

  <div class="hmi-body">
    <nav class="hmi-rail" aria-label="주요 화면 탭">
      {#each tabs as tab (tab.id)}
        <button
          type="button"
          class="rail-btn"
          class:active={activeTab === tab.id}
          aria-current={activeTab === tab.id ? 'page' : undefined}
          title={tab.hint}
          onclick={() => (activeTab = tab.id)}
        >
          <span class="rail-num mono">{tab.num}</span>
          <span class="rail-label">{tab.label}</span>
          {#if tab.id === 'alarms' && activeAlarmCount > 0}
            <span class="rail-badge mono">{activeAlarmCount > 999 ? '999+' : activeAlarmCount}</span>
          {/if}
        </button>
      {/each}
    </nav>

    <main class="hmi-workspace">
      {#if activeTab === 'dashboard'}
        <section class="kpi-strip" aria-label="현장 상태 요약">
          <article class="kpi-cell">
            <span class="kpi-label">연결 장비</span>
            <strong class={`kpi-val mono ${streamStore.connectionState === 'connected' ? 'ok' : 'warn'}`}>
              {goodDeviceCount} / {streamStore.devices.length} 대
            </strong>
            <span class="kpi-sub mono">{streamStore.negotiatedHz}Hz · {streamStore.connectionState === 'connected' ? 'ONLINE' : 'SYNC'}</span>
          </article>

          <article class="kpi-cell">
            <span class="kpi-label">활성 알람</span>
            <strong class={`kpi-val mono ${activeAlarmCount > 0 ? 'danger' : 'ok'}`}>
              {activeAlarmCount.toLocaleString()} 건
            </strong>
            <span class="kpi-sub mono">심각 {alarmStore.criticalCount} · 경고 {alarmStore.warningCount}</span>
          </article>

          <article class="kpi-cell">
            <span class="kpi-label">제어 권한</span>
            <strong class={`kpi-val ${leaseStore.isHolder ? 'ok' : 'warn'}`}>
              {leaseStore.isHolder ? '제어 중' : '보기 전용'}
            </strong>
            <span class="kpi-sub">{touchLock.locked ? '화면 잠금 활성' : '운전 제어 허용'}</span>
          </article>
        </section>

        <AgvViewport stream={streamStore} tier={tierStore} />
      {:else if activeTab === 'connection'}
        <div class="conn-layout">
          <div class="conn-top">
            <section class="panel" aria-label="활성 설정">
              <header class="panel-head">
                <h2>활성 연결 설정</h2>
                <button
                  type="button"
                  class="mini-btn"
                  onclick={() => !touchLock.locked && (editing = true)}
                  disabled={touchLock.locked || busy || !config}
                >
                  설정 변경
                </button>
              </header>
              <div class="panel-body">
                {#if config}
                  <div class="cfg-title">
                    <strong>{config.name}</strong>
                    <span class="mono cfg-endpoint">
                      {config.interface}
                      {#if config.interface === 'Ethernet'} · {config.host}:{config.port}
                      {:else if isSerial(config.interface)} · {config.serial_port} / {config.baudrate} baud{/if}
                    </span>
                  </div>
                  <div class="cfg-chain">{config.vendor} → {config.series} → {config.cpu} → {config.module} → {config.protocol}</div>
                  {#if candidate}<CandidateStatus {candidate} supported={hasDriver(config)} />{/if}
                  {#if canRead(config)}
                    <div class="muted mono">
                      {#if isMc(config)}3E 바이너리 · D 워드
                      {:else if isInternal(config)}내부 시뮬레이터 · 시드 {config.seed ?? 1} · {config.read_function === 'coils' ? '비트' : '워드'}
                      {:else}Unit ID {config.unit_id} · {config.read_function}{/if}
                      · @{config.address} ×{config.count} · TO {config.timeout_ms}ms · POLL {config.poll_interval_ms ?? 100}ms
                    </div>
                    <div class="row actions">
                      <button type="button" class="primary touch-btn" onclick={handleTestRead} disabled={touchLock.locked || busy}>
                        1회 읽기 실행
                      </button>
                      {#if isModbus(config)}
                        <input
                          type="number"
                          aria-label="쓸 값"
                          bind:value={writeValue}
                          min="0"
                          max="65535"
                          class="small-input"
                          disabled={touchLock.locked}
                        />
                        <button
                          type="button"
                          class="touch-btn"
                          onclick={handleTestWrite}
                          disabled={touchLock.locked || busy || !validWrite || !leaseStore.isHolder}
                        >
                          단일 레지스터 쓰기 (FC 06)
                        </button>
                      {/if}
                    </div>
                  {:else if isMc(config)}
                    <p class="muted">MC 읽기를 사용하려면 설정 창에서 읽기 영역을 ‘D 워드 (3E 바이너리)’로 바꾸세요.</p>
                  {/if}
                {:else}
                  <p class="muted">활성 설정이 없습니다.</p>
                  {#if !busy}<button type="button" onclick={loadCatalog} disabled={touchLock.locked}>카탈로그 다시 불러오기</button>{/if}
                {/if}
              </div>
            </section>

            <section class="panel">
              <header class="panel-head">
                <h2>3단계 분리 판정 결과 {lastResult ? `(${lastResult.elapsed_ms} ms)` : ''}</h2>
              </header>
              <div class="panel-body">
                <AttemptStages result={lastResult} internal={config ? isInternal(config) : false} write={lastWrite} />
                {#if lastResult && lastResult.values.length > 0}
                  <div class="read-vals mono">
                    <strong>{lastWrite ? '쓴 값' : '읽은 값'}:</strong> [{lastResult.values.join(', ')}]
                  </div>
                {/if}
                {#if lastResult}
                  <details class="raw-packets" open={isExpertMode}>
                    <summary>원시 패킷 보기 (TX / RX HEX)</summary>
                    <p class="hex mono"><strong>TX:</strong> {lastResult.raw_tx_hex || '-'}</p>
                    <p class="hex mono"><strong>RX:</strong> {lastResult.raw_rx_hex || '-'}</p>
                  </details>
                {/if}
              </div>
            </section>
          </div>

          <section class="panel log-panel">
            <header class="panel-head">
              <h2>최근 통신 로그</h2>
              <span class="muted mono">{logs.length}건</span>
            </header>
            <div class="log-scroll">
              {#if logs.length === 0}
                <p class="muted empty-pad">아직 실행된 통신 이력이 없습니다.</p>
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
                  <tbody class="mono">
                    {#each logs as log, idx (idx)}
                      <tr>
                        <td>{log.timestamp}</td>
                        <td>{log.action}</td>
                        <td class={log.result.connected ? 'ok' : 'fail'}>{log.result.connected ? 'OK' : 'FAIL'}</td>
                        <td class={log.result.protocol_responded ? 'ok' : 'fail'}>{log.result.protocol_responded ? 'OK' : 'FAIL'}</td>
                        <td class={log.result.read_succeeded ? 'ok' : 'fail'}>{log.result.read_succeeded ? 'OK' : 'FAIL'}</td>
                        <td>{log.result.read_succeeded ? `[${log.result.values.join(', ')}]` : log.result.error}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              {/if}
            </div>
          </section>
        </div>
      {:else if activeTab === 'data'}
        <PollPanel {config} stream={streamStore} lease={leaseStore} locked={touchLock.locked} />
      {:else if activeTab === 'alarms'}
        <AlarmVirtualTable alarms={alarmStore} locked={touchLock.locked} expertMode={isExpertMode} />
      {/if}
    </main>
  </div>

  {#if editing && config && !touchLock.locked}
    <ConfigDialog
      {catalog}
      initial={config}
      initialPath={configPath}
      onapply={applyConfig}
      ondismiss={() => (editing = false)}
    />
  {/if}
</div>

<style>
  .hmi-shell {
    width: 100vw;
    height: 100vh;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    background: var(--bg-chassis);
  }
  .hmi-header {
    height: 52px;
    flex-shrink: 0;
    background: var(--bg-header);
    border-bottom: 1px solid var(--border-color);
    padding: 0 14px;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .conn-led {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--sig-amber);
    flex-shrink: 0;
  }
  .conn-led.connected {
    background: var(--sig-green);
  }
  .conn-led.disconnected {
    background: var(--sig-red);
  }
  h1 {
    margin: 0;
    font-size: 1.05rem;
    letter-spacing: 0.02em;
    color: var(--text-primary);
    white-space: nowrap;
  }
  .header-sep {
    color: var(--border-strong);
  }
  .status-text {
    color: var(--text-secondary);
    font-size: 0.8rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .header-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .hdr-btn {
    min-height: 36px;
    padding: 6px 14px;
  }
  .hdr-btn.expert-on {
    background: var(--sig-cyan-bg);
    border-color: var(--sig-cyan);
    color: var(--sig-cyan);
  }
  .hmi-status-strip {
    flex-shrink: 0;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border-color);
    padding: 4px 8px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
  }
  .strip-sep {
    width: 1px;
    height: 18px;
    background: var(--border-color);
    flex-shrink: 0;
  }
  .alert-bar {
    flex-shrink: 0;
    background: var(--sig-red-bg);
    border-bottom: 1px solid var(--sig-red);
    color: #fecaca;
    padding: 6px 14px;
    font-size: 0.82rem;
    font-weight: 600;
  }
  .hmi-body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 176px minmax(0, 1fr);
    overflow: hidden;
  }
  .hmi-rail {
    background: var(--bg-panel);
    border-right: 1px solid var(--border-color);
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    overflow-y: auto;
  }
  .rail-btn {
    min-height: 48px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    text-align: left;
    background: var(--bg-subtle);
    border: 1px solid var(--border-color);
    border-left: 3px solid transparent;
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
  }
  .rail-btn:hover:not(:disabled) {
    background: var(--bg-header);
    color: var(--text-primary);
  }
  .rail-btn.active {
    background: var(--bg-header);
    border-color: var(--border-strong);
    border-left-color: var(--sig-cyan);
    color: var(--text-primary);
  }
  .rail-num {
    font-size: 0.72rem;
    color: var(--text-muted);
  }
  .rail-btn.active .rail-num {
    color: var(--sig-cyan);
  }
  .rail-label {
    flex: 1;
    font-size: 0.84rem;
    font-weight: 700;
  }
  .rail-badge {
    font-size: 0.7rem;
    padding: 1px 6px;
    border-radius: var(--radius-sm);
    background: var(--sig-red-bg);
    border: 1px solid var(--sig-red);
    color: var(--sig-red);
  }
  .hmi-workspace {
    flex: 1;
    min-height: 0;
    min-width: 0;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow: hidden;
  }
  .kpi-strip {
    flex-shrink: 0;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 10px;
  }
  .kpi-cell {
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    padding: 8px 12px;
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .kpi-label {
    font-size: 0.76rem;
    font-weight: 700;
    color: var(--text-secondary);
  }
  .kpi-val {
    font-size: 1.05rem;
  }
  .kpi-val.ok {
    color: var(--sig-green);
  }
  .kpi-val.warn {
    color: var(--sig-amber);
  }
  .kpi-val.danger {
    color: var(--sig-red);
  }
  .kpi-sub {
    font-size: 0.74rem;
    color: var(--text-muted);
  }
  .conn-layout {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow: hidden;
  }
  .conn-top {
    flex-shrink: 0;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  .panel {
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .panel-head {
    flex-shrink: 0;
    background: var(--bg-header);
    border-bottom: 1px solid var(--border-color);
    padding: 6px 10px;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .panel-head h2 {
    margin: 0;
    font-size: 0.88rem;
    color: var(--text-primary);
  }
  .mini-btn {
    min-height: 26px;
    padding: 2px 9px;
    font-size: 0.75rem;
  }
  .panel-body {
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .cfg-title {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
  }
  .cfg-endpoint {
    font-size: 0.8rem;
    color: var(--sig-cyan);
  }
  .cfg-chain {
    font-size: 0.82rem;
    color: var(--text-secondary);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .small-input {
    width: 100px;
    min-height: var(--touch-min);
  }
  .touch-btn {
    min-height: var(--touch-min);
    padding: 8px 14px;
  }
  .actions {
    margin-top: 2px;
  }
  .read-vals {
    padding: 6px 8px;
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    font-size: 0.8rem;
  }
  .raw-packets {
    padding: 6px 8px;
    border-radius: var(--radius-sm);
    background: var(--bg-input);
    border: 1px solid var(--border-color);
  }
  .raw-packets summary {
    cursor: pointer;
    font-size: 0.78rem;
    font-weight: 600;
    color: var(--text-secondary);
  }
  .hex {
    font-size: 0.76rem;
    color: var(--text-secondary);
    margin: 4px 0 0;
    overflow-wrap: anywhere;
  }
  .log-panel {
    flex: 1;
    min-height: 0;
  }
  .log-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .empty-pad {
    padding: 18px 12px;
  }
  .muted {
    color: var(--text-secondary);
    font-size: 0.78rem;
    margin: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.78rem;
  }
  th,
  td {
    border-bottom: 1px solid rgba(52, 64, 84, 0.6);
    padding: 6px 10px;
    text-align: left;
  }
  thead th {
    position: sticky;
    top: 0;
    background: var(--bg-chassis);
    color: var(--text-muted);
    font-weight: 700;
  }
  td.ok {
    color: var(--sig-green);
    font-weight: 700;
  }
  td.fail {
    color: var(--sig-red);
    font-weight: 700;
  }
</style>
