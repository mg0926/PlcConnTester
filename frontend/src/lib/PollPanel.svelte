<script lang="ts">
  import { onMount } from 'svelte';
  import { fetchPolls, startPoll, stopPoll, type PlcTestConfig, type PollSnapshot } from './api';
  import { canRead } from './catalog';
  import PollDevice from './PollDevice.svelte';

  let { config }: { config: PlcTestConfig | null } = $props();
  let id = $state('plc-1');
  let validId = $derived(/^[A-Za-z0-9_-]{1,64}$/.test(id));
  let devices = $state.raw<PollSnapshot[]>([]);
  let pending = $state<string[]>([]);
  let listError = $state('');
  let actionError = $state('');
  let loaded = $state(false);
  let version = 0;
  const reason = (e: unknown) => e instanceof Error ? e.message : String(e);

  onMount(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const lifetime = new AbortController();
    async function refresh() {
      const observed = version;
      try {
        const list = await fetchPolls(AbortSignal.any([lifetime.signal, AbortSignal.timeout(4000)]));
        // A slower list response must not undo the snapshot returned by a newer start/stop.
        if (active && observed === version) {
          devices = list;
          listError = '';
          loaded = true;
        }
      } catch (e) {
        if (active) listError = reason(e);
      } finally {
        if (active) timer = setTimeout(refresh, 750);
      }
    }
    void refresh();
    return () => { active = false; clearTimeout(timer); lifetime.abort(); };
  });

  async function change(target: string, start: boolean) {
    if (pending.includes(target) || (start && (!validId || !config || !canRead(config)))) return;
    pending = [...pending, target];
    actionError = '';
    try {
      const snapshot = start && config ? await startPoll(target, config) : await stopPoll(target);
      version++;
      devices = devices.some(d => d.id === target) ?
        devices.map(d => d.id === target ? snapshot : d) : [...devices, snapshot];
    } catch (e) {
      actionError = `${target} ${start ? '시작' : '중지'} 실패: ${reason(e)}`;
    } finally {
      pending = pending.filter(value => value !== target);
    }
  }
</script>

<section aria-label="장비 폴링">
  <h2>장비별 폴링</h2>
  <p>활성 설정으로 장비를 시작합니다. 설정 창을 바꿔도 실행 중인 장비의 설정은 바뀌지 않습니다.</p>
  <div class="controls">
    <label>장비 ID <input type="text" bind:value={id} aria-describedby="id-hint" aria-invalid={!validId} /></label>
    <button class="primary" disabled={!validId || !config || !canRead(config) || pending.includes(id)}
      onclick={() => change(id, true)}>폴링 시작</button>
    <span id="id-hint">영문, 숫자, - 또는 _ (1~64자)</span>
  </div>
  {#if actionError}<div role="alert">{actionError}</div>{/if}
  {#if listError}
    <div role="status" class="stale">폴링 상태 갱신 불가 · 자동 재시도 중. 표시된 기록은 현재 상태가 아닙니다. ({listError})</div>
  {/if}
  {#each devices as device (device.id)}
    <PollDevice {device} stale={Boolean(listError)} pending={pending.includes(device.id)} onstop={target => change(target, false)} />
  {:else}
    {#if !listError}<p>{loaded ? '등록된 폴링 장비가 없습니다.' : '장비 상태를 불러오는 중입니다.'}</p>{/if}
  {/each}
</section>

<style>
  section { background: #1e293b; border: 1px solid #334155; border-radius: 10px; padding: 16px; display: grid; gap: .75rem; }
  h2 { margin: 0; font-size: 1.05rem; color: #93c5fd; }
  p, #id-hint { color: #cbd5e1; font-size: .88rem; margin: 0; }
  .controls { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
  input { max-width: 12rem; }
  .stale { color: #fde68a; overflow-wrap: anywhere; }
  [role="alert"] { color: #fecaca; overflow-wrap: anywhere; }
</style>
