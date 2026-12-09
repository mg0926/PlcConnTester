<script lang="ts">
  import { resetPoll, startPoll, stopPoll, type PlcTestConfig } from './api';
  import { canRead } from './catalog';
  import type { LeaseStore } from './leaseStore.svelte';
  import PollDevice from './PollDevice.svelte';
  import type { TelemetryStreamStore } from './streamStore.svelte';

  let { config, stream, lease, locked = false }: {
    config: PlcTestConfig | null;
    stream: TelemetryStreamStore;
    lease: LeaseStore;
    locked?: boolean;
  } = $props();

  let id = $state('plc-1');
  let validId = $derived(/^[A-Za-z0-9_-]{1,64}$/.test(id));
  let pending = $state<string[]>([]);
  let actionError = $state('');
  let streamStale = $derived(stream.connectionState !== 'connected' || !stream.hasFullSnapshot);
  let canControl = $derived(lease.isHolder && !locked);
  const reason = (e: unknown) => e instanceof Error ? e.message : String(e);

  async function change(target: string, action: 'start' | 'stop' | 'reset') {
    if (locked || pending.includes(target)) return;
    if (action === 'start' && (!validId || !config || !canRead(config))) return;
    pending = [...pending, target];
    actionError = '';
    try {
      const snapshot =
        action === 'start' && config
          ? await startPoll(target, config, lease.auth)
          : action === 'reset'
            ? await resetPoll(target, lease.auth)
            : await stopPoll(target, lease.auth);
      stream.applyRestSnapshot(snapshot);
    } catch (e) {
      lease.handleControlError(e);
      const verb = action === 'start' ? '시작' : action === 'reset' ? '리셋' : '중지';
      actionError = `${target} ${verb} 실패: ${reason(e)}`;
    } finally {
      pending = pending.filter(value => value !== target);
    }
  }
</script>

<section aria-label="장비 폴링">
  <h2>장비별 폴링 (바이너리 실시간 스트림)</h2>
  <p>활성 설정으로 장비를 시작합니다. 설정 창을 바꿔도 실행 중인 장비의 설정은 바뀌지 않으며, 제어는 단일 제어권 보유 세션에서만 허용됩니다.</p>
  <div class="controls">
    <label>장비 ID <input type="text" bind:value={id} disabled={locked} aria-describedby="id-hint" aria-invalid={!validId} /></label>
    <button
      class="primary"
      disabled={!validId || !config || !canRead(config) || !canControl || pending.includes(id)}
      onclick={() => change(id, 'start')}
    >
      폴링 시작
    </button>
    <span id="id-hint">영문, 숫자, - 또는 _ (1~64자)</span>
    {#if locked}
      <span class="readonly-hint">터치 잠금 활성 · 조회 전용</span>
    {:else if !lease.isHolder}
      <span class="readonly-hint">제어권 획득 후 시작/중지/리셋 가능</span>
    {/if}
  </div>
  {#if actionError}<div role="alert">{actionError}</div>{/if}
  {#if streamStale && stream.framesReceived > 0}
    <div role="status" class="stale">바이너리 스트림 재연결 중 · 표시된 기록은 마지막 수신 스냅샷입니다.</div>
  {/if}
  {#each stream.devices as device (device.id)}
    <PollDevice
      {device}
      stale={streamStale}
      pending={pending.includes(device.id)}
      {canControl}
      onstop={target => change(target, 'stop')}
      onreset={target => change(target, 'reset')}
    />
  {:else}
    <p>{stream.hasFullSnapshot ? '등록된 폴링 장비가 없습니다.' : '실시간 바이너리 스냅샷을 수신하는 중입니다.'}</p>
  {/each}
</section>

<style>
  section { background: #1e293b; border: 1px solid #334155; border-radius: 10px; padding: 16px; display: grid; gap: .75rem; }
  h2 { margin: 0; font-size: 1.05rem; color: #93c5fd; }
  p, #id-hint { color: #cbd5e1; font-size: .88rem; margin: 0; }
  .controls { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
  input { max-width: 12rem; }
  .stale, .readonly-hint { color: #fde68a; font-size: .85rem; overflow-wrap: anywhere; }
  [role="alert"] { color: #fecaca; overflow-wrap: anywhere; }
</style>
