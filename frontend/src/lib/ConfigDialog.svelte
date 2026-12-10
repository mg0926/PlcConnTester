<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import {
    loadConfig,
    saveConfig,
    validateConfig,
    withPollDefaults,
    type ConfigDraft,
    type PlcTestConfig,
    type VendorEntry,
  } from './api';
  import { hasDriver, isInternal, isMc, isSerial, newSimulatorConfig, selection } from './catalog';
  import { hostBridge } from './hostBridge';
  import CandidateStatus from './CandidateStatus.svelte';

  let { catalog, initial, initialPath, onapply, ondismiss }: {
    catalog: VendorEntry[];
    initial: PlcTestConfig;
    initialPath: string;
    onapply: (config: PlcTestConfig, path: string) => void;
    ondismiss: () => void;
  } = $props();

  let draft = $state<ConfigDraft>(untrack(() => withPollDefaults(initial)));
  let path = $state(untrack(() => initialPath));
  let dialog: HTMLDialogElement;
  let busy = $state(false);
  let message = $state('');
  let error = $state('');
  let selected = $derived(selection(catalog, draft));
  let candidates = $derived(selected.module?.candidates ?? []);

  onMount(() => dialog.showModal());

  function choose(vendor: string, series?: string, cpu?: string, module?: string, index = 0) {
    const leaf = selection(catalog, { vendor, series, cpu, module });
    const candidate = leaf.module?.candidates[index];
    const serial = isSerial(candidate?.interface ?? '');
    const next = {
      ...draft,
      vendor,
      series: leaf.series?.series ?? '',
      cpu: leaf.cpu?.cpu ?? '',
      module: leaf.module?.module ?? '',
      protocol: candidate?.protocol ?? '',
      interface: candidate?.interface ?? '',
      port: candidate?.default_port ?? undefined,
      serial_port: serial ? draft.serial_port || 'COM1' : draft.serial_port,
      baudrate: serial ? draft.baudrate || 9600 : draft.baudrate ?? 0,
    };
    if (isMc(next)) next.read_function = 'holding_registers';
    draft = next;
  }

  function clearFeedback() {
    message = '';
    error = '';
  }

  async function act(action: 'new' | 'open' | 'save' | 'validate' | 'apply') {
    if (busy) return;
    busy = true;
    clearFeedback();
    try {
      if (action === 'new') {
        draft = newSimulatorConfig(catalog);
        path = hostBridge.getDefaultConfigPath();
        message = '시뮬레이터 기본값으로 새 초안을 만들었습니다.';
      } else if (action === 'open') {
        const result = await loadConfig(path);
        draft = withPollDefaults(result.config);
        message = result.recovered_from_backup
          ? `백업(.bak)에서 자동 복구됨: ${result.recovery_reason ?? ''}`
          : `설정 불러오기 완료: ${path}`;
      } else if (action === 'save') {
        const result = await saveConfig(path, draft);
        message = `설정 저장 완료: ${result.saved_path}`;
      } else {
        const normalized = withPollDefaults(await validateConfig(draft));
        if (action === 'apply') {
          onapply(normalized, path);
          dialog.close();
        } else {
          draft = normalized;
          message = '설정 검증 완료';
        }
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="config-title"
  onclose={ondismiss}
  oncancel={(event) => {
    if (busy) event.preventDefault();
  }}
>
  <header class="dialog-header">
    <h2 id="config-title">PLC 연결 설정</h2>
    <p class="hint">
      초안을 열거나 저장해도 통신 설정은 바뀌지 않습니다. ‘적용’을 누르면 검증 후 활성 설정을 교체합니다.
    </p>
  </header>

  <fieldset disabled={busy} oninput={clearFeedback}>
    <legend>1. 장비와 연결 후보</legend>
    <label>
      프로필 이름
      <input type="text" bind:value={draft.name} placeholder="예: 1호기 메인 PLC" />
    </label>
    <div class="grid">
      <label>
        제조사
        <select value={draft.vendor} onchange={(e) => choose(e.currentTarget.value)}>
          {#each catalog as v (v.vendor)}
            <option value={v.vendor}>{v.vendor}</option>
          {/each}
        </select>
      </label>
      <label>
        시리즈
        <select value={draft.series} onchange={(e) => choose(draft.vendor, e.currentTarget.value)}>
          {#each selected.vendor?.series_list ?? [] as s (s.series)}
            <option value={s.series}>{s.series}</option>
          {/each}
        </select>
      </label>
      <label>
        CPU
        <select value={draft.cpu} onchange={(e) => choose(draft.vendor, draft.series, e.currentTarget.value)}>
          {#each selected.series?.cpus ?? [] as c (c.cpu)}
            <option value={c.cpu}>{c.cpu}</option>
          {/each}
        </select>
      </label>
      <label>
        모듈 / 포트
        <select
          value={draft.module}
          onchange={(e) => choose(draft.vendor, draft.series, draft.cpu, e.currentTarget.value)}
        >
          {#each selected.cpu?.modules ?? [] as m (m.module)}
            <option value={m.module}>{m.module}</option>
          {/each}
        </select>
      </label>
      <label>
        프로토콜
        <select
          value={candidates.findIndex((c) => c === selected.candidate)}
          onchange={(e) => choose(draft.vendor, draft.series, draft.cpu, draft.module, Number(e.currentTarget.value))}
        >
          {#each candidates as c, i (`${c.interface}-${c.protocol}-${i}`)}
            <option value={i}>{c.interface} / {c.protocol}</option>
          {/each}
        </select>
      </label>
    </div>
    {#if selected.candidate}
      <CandidateStatus candidate={selected.candidate} supported={hasDriver(draft)} />
    {/if}
  </fieldset>

  <fieldset disabled={busy} oninput={clearFeedback}>
    <legend>2. 기본 통신 설정</legend>
    <div class="grid">
      {#if draft.interface === 'Ethernet'}
        <label>
          호스트 IP
          <input type="text" class="mono" bind:value={draft.host} placeholder="예: 192.168.0.10" />
        </label>
        <label>
          TCP 포트
          <input type="number" bind:value={draft.port} min="1" max="65535" placeholder="예: 502" />
        </label>
      {:else if isSerial(draft.interface)}
        <label>
          시리얼 포트
          <input type="text" class="mono" bind:value={draft.serial_port} placeholder="예: COM1" />
        </label>
        <label>
          Baudrate
          <input type="number" min="1" bind:value={draft.baudrate} placeholder="예: 9600" />
        </label>
      {/if}
      {#if !isMc(draft) && !isInternal(draft)}
        <label>
          Unit ID
          <input type="number" bind:value={draft.unit_id} min="0" max="255" placeholder="예: 1" />
        </label>
      {/if}
      <label>
        읽기 영역
        <select bind:value={draft.read_function}>
          {#if isMc(draft)}
            {#if draft.read_function === 'coils'}
              <option value="coils" disabled>이전 Coils 설정 (MC 읽기 미지원)</option>
            {/if}
            <option value="holding_registers">D 워드 (3E 바이너리)</option>
          {:else}
            <option value="holding_registers">{isInternal(draft) ? '워드' : 'Holding Registers (FC 03)'}</option>
            <option value="coils">{isInternal(draft) ? '비트' : 'Coils (FC 01)'}</option>
          {/if}
        </select>
      </label>
      <label>
        시작 주소
        <input type="number" bind:value={draft.address} min="0" max="65535" placeholder="예: 0" />
      </label>
      <label>
        개수
        <input type="number" bind:value={draft.count} min="1" max="125" placeholder="예: 10" />
      </label>
    </div>
  </fieldset>

  <details class="advanced-section">
    <summary>고급 설정 및 파일 저장/불러오기</summary>
    <div class="advanced-body">
      <fieldset disabled={busy} oninput={clearFeedback}>
        <legend>설정 파일</legend>
        <label>
          백엔드 파일 경로 (JSON / TOML)
          <input type="text" class="mono" bind:value={path} placeholder="configs/default_plc.json" />
        </label>
        <div class="buttons">
          <button type="button" onclick={() => act('new')}>새로 만들기</button>
          <button type="button" disabled={!path.trim()} onclick={() => act('open')}>파일 열기</button>
          <button type="button" disabled={!path.trim()} onclick={() => act('save')}>저장</button>
        </div>
      </fieldset>

      <fieldset disabled={busy} oninput={clearFeedback}>
        <legend>타이밍 및 시뮬레이터</legend>
        <div class="grid">
          <label>
            타임아웃 (ms)
            <input type="number" bind:value={draft.timeout_ms} min="1" max="60000" placeholder="예: 2000" />
          </label>
          <label>
            폴링 주기 (ms)
            <input type="number" bind:value={draft.poll_interval_ms} min="10" max="60000" placeholder="100" />
          </label>
          <label>
            시뮬레이터 시드
            <input type="number" bind:value={draft.seed} min="0" max="4294967295" placeholder="1" />
          </label>
        </div>
      </fieldset>
    </div>
  </details>

  {#if error}
    <p class="feedback-error" role="alert">{error}</p>
  {/if}
  {#if message}
    <p class="feedback-status" role="status">{message}</p>
  {/if}

  <footer class="buttons footer-actions">
    <button type="button" disabled={busy} onclick={() => dialog.close()}>취소</button>
    <button type="button" disabled={busy} onclick={() => act('validate')}>검증</button>
    <button type="button" class="primary" disabled={busy} onclick={() => act('apply')}>적용</button>
  </footer>
</dialog>

<style>
  dialog {
    box-sizing: border-box;
    width: min(720px, 94vw);
    max-height: 90vh;
    padding: 16px;
    background: var(--bg-panel);
    color: var(--text-primary);
    border: 2px solid var(--border-strong);
    border-radius: var(--radius-lg);
  }
  dialog::backdrop {
    background: rgb(9 12 16 / 75%);
  }
  .dialog-header h2 {
    margin: 0;
    font-size: 1.05rem;
    color: var(--sig-cyan);
  }
  .hint {
    margin: 4px 0 10px;
    color: var(--text-secondary);
    font-size: 0.82rem;
  }
  fieldset {
    min-width: 0;
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    margin: 8px 0;
    padding: 10px 12px;
    background: var(--bg-subtle);
  }
  legend {
    color: var(--text-primary);
    padding: 0 6px;
    font-weight: 700;
    font-size: 0.84rem;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 200px), 1fr));
    gap: 8px 10px;
  }
  label {
    display: grid;
    gap: 3px;
    color: var(--text-secondary);
    font-size: 0.78rem;
    font-weight: 600;
  }
  label + .grid,
  .grid + :global(.evidence) {
    margin-top: 8px;
  }
  input,
  select {
    min-width: 0;
    min-height: 38px;
  }
  .advanced-section {
    margin: 10px 0;
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    background: var(--bg-chassis);
    padding: 6px 10px;
  }
  .advanced-section summary {
    cursor: pointer;
    font-weight: 700;
    font-size: 0.84rem;
    color: var(--text-primary);
    min-height: 34px;
    display: flex;
    align-items: center;
  }
  .advanced-body {
    margin-top: 6px;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  .buttons button {
    min-height: var(--touch-min);
    padding: 8px 16px;
  }
  .footer-actions {
    justify-content: flex-end;
    padding-top: 8px;
    border-top: 1px solid var(--border-color);
  }
  .feedback-error {
    margin: 8px 0 0;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--sig-red-bg);
    border: 1px solid var(--sig-red);
    color: #fecaca;
    font-size: 0.82rem;
    overflow-wrap: anywhere;
  }
  .feedback-status {
    margin: 8px 0 0;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--sig-green-bg);
    border: 1px solid var(--sig-green);
    color: #bbf7d0;
    font-size: 0.82rem;
    overflow-wrap: anywhere;
  }
</style>
