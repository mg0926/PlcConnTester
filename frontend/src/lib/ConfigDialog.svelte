<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { loadConfig, saveConfig, validateConfig, withPollDefaults, type ConfigDraft, type PlcTestConfig, type VendorEntry } from './api';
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

  // All fields are scalars; each mounted editor owns its copy for its entire lifetime.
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
      ...draft, vendor, series: leaf.series?.series ?? '', cpu: leaf.cpu?.cpu ?? '', module: leaf.module?.module ?? '',
      protocol: candidate?.protocol ?? '', interface: candidate?.interface ?? '',
      port: candidate?.default_port ?? undefined,
      serial_port: serial ? draft.serial_port || 'COM1' : draft.serial_port,
      baudrate: serial ? draft.baudrate || 9600 : draft.baudrate ?? 0,
    };
    if (isMc(next)) next.read_function = 'holding_registers';
    draft = next;
  }

  function clearFeedback() { message = ''; error = ''; }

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

<dialog bind:this={dialog} aria-labelledby="config-title" onclose={ondismiss}
  oncancel={(event) => { if (busy) event.preventDefault(); }}>
  <h2 id="config-title">PLC 연결 설정</h2>
  <p class="hint">초안을 열거나 저장해도 통신 설정은 바뀌지 않습니다. ‘적용’을 누르면 검증 후 활성 설정을 교체합니다.</p>
  <fieldset disabled={busy} oninput={clearFeedback}>
    <legend>설정 파일</legend>
    <label>백엔드 파일 경로 (JSON / TOML)
      <input type="text" bind:value={path} placeholder="configs/default_plc.json" />
    </label>
    <div class="buttons">
      <button onclick={() => act('new')}>새로 만들기</button>
      <button disabled={!path.trim()} onclick={() => act('open')}>파일 열기</button>
      <button disabled={!path.trim()} onclick={() => act('save')}>저장</button>
    </div>
  </fieldset>
  <fieldset disabled={busy} oninput={clearFeedback}>
    <legend>장비와 연결 후보</legend>
    <label>프로필 이름 <input type="text" bind:value={draft.name} /></label>
    <div class="grid">
      <label>제조사
        <select value={draft.vendor} onchange={e => choose(e.currentTarget.value)}>
          {#each catalog as v}<option value={v.vendor}>{v.vendor}</option>{/each}
        </select>
      </label>
      <label>시리즈
        <select value={draft.series} onchange={e => choose(draft.vendor, e.currentTarget.value)}>
          {#each selected.vendor?.series_list ?? [] as s}<option value={s.series}>{s.series}</option>{/each}
        </select>
      </label>
      <label>CPU
        <select value={draft.cpu} onchange={e => choose(draft.vendor, draft.series, e.currentTarget.value)}>
          {#each selected.series?.cpus ?? [] as c}<option value={c.cpu}>{c.cpu}</option>{/each}
        </select>
      </label>
      <label>모듈 / 포트
        <select value={draft.module} onchange={e => choose(draft.vendor, draft.series, draft.cpu, e.currentTarget.value)}>
          {#each selected.cpu?.modules ?? [] as m}<option value={m.module}>{m.module}</option>{/each}
        </select>
      </label>
      <label>프로토콜
        <select value={candidates.findIndex(c => c === selected.candidate)}
          onchange={e => choose(draft.vendor, draft.series, draft.cpu, draft.module, Number(e.currentTarget.value))}>
          {#each candidates as c, i}<option value={i}>{c.interface} / {c.protocol}</option>{/each}
        </select>
      </label>
    </div>
    {#if selected.candidate}<CandidateStatus candidate={selected.candidate} supported={hasDriver(draft)} />{/if}
  </fieldset>
  <fieldset disabled={busy} oninput={clearFeedback}>
    <legend>통신 파라미터</legend>
    <div class="grid">
      {#if draft.interface === 'Ethernet'}
        <label>호스트 IP <input type="text" bind:value={draft.host} /></label>
        <label>TCP 포트 <input type="number" bind:value={draft.port} min="1" max="65535"
          placeholder="장비 설정값 입력" /></label>
      {:else if isSerial(draft.interface)}
        <label>시리얼 포트 <input type="text" bind:value={draft.serial_port} /></label>
        <label>Baudrate <input type="number" min="1" bind:value={draft.baudrate} /></label>
      {/if}
      {#if !isMc(draft) && !isInternal(draft)}
        <label>Unit ID <input type="number" bind:value={draft.unit_id} min="0" max="255" /></label>
      {/if}
      <label>타임아웃 (ms) <input type="number" bind:value={draft.timeout_ms} min="1" max="60000" /></label>
      <label>읽기 영역
        <select bind:value={draft.read_function}>
          {#if isMc(draft)}
            {#if draft.read_function === 'coils'}<option value="coils" disabled>이전 Coils 설정 (MC 읽기 미지원)</option>{/if}
            <option value="holding_registers">D 워드 (3E 바이너리)</option>
          {:else}
            <option value="holding_registers">{isInternal(draft) ? '워드' : 'Holding Registers (FC 03)'}</option>
            <option value="coils">{isInternal(draft) ? '비트' : 'Coils (FC 01)'}</option>
          {/if}
        </select>
      </label>
      <label>시작 주소 <input type="number" bind:value={draft.address} min="0" max="65535" /></label>
      <label>개수 <input type="number" bind:value={draft.count} min="1" max="125" /></label>
      <label>폴링 주기 (ms) <input type="number" bind:value={draft.poll_interval_ms} min="10" max="60000" placeholder="100" /></label>
      <label>시뮬레이터 시드 <input type="number" bind:value={draft.seed} min="0" max="4294967295" placeholder="1" /></label>
    </div>
  </fieldset>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if message}<p role="status">{message}</p>{/if}
  <footer class="buttons">
    <button disabled={busy} onclick={() => dialog.close()}>취소</button>
    <button disabled={busy} onclick={() => act('validate')}>검증</button>
    <button class="primary" disabled={busy} onclick={() => act('apply')}>적용</button>
  </footer>
</dialog>

<style>
  dialog { box-sizing: border-box; width: min(690px, 94vw); max-height: 90vh; padding: 1.25rem;
    background: #1e293b; color: #e2e8f0; border: 1px solid #475569; border-radius: 12px; }
  dialog::backdrop { background: rgb(2 6 23 / 76%); }
  h2 { margin: 0; color: #93c5fd; }
  .hint { margin: .5rem 0 1rem; color: #cbd5e1; font-size: .9rem; }
  fieldset { min-width: 0; border: 1px solid #475569; border-radius: 8px; margin: .65rem 0; padding: .8rem; }
  legend { color: #93c5fd; padding: 0 .4rem; font-weight: 600; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 220px), 1fr)); gap: .55rem .8rem; }
  label { display: grid; gap: .25rem; color: #cbd5e1; font-size: .85rem; }
  label + .grid, .grid + :global(.evidence) { margin-top: .6rem; }
  input, select { min-width: 0; }
  .buttons { display: flex; flex-wrap: wrap; gap: .5rem; margin-top: .6rem; }
  footer { justify-content: flex-end; }
  [role="alert"] { color: #fecaca; overflow-wrap: anywhere; }
  [role="status"] { color: #a7f3d0; overflow-wrap: anywhere; }
</style>
