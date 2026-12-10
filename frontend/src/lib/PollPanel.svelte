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
  const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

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
      pending = pending.filter((value) => value !== target);
    }
  }
</script>

<section class="poll-panel" aria-label="장비 폴링">
  <header class="poll-toolbar">
    <div class="title-block">
      <h2>실시간 데이터 확인 (장비 폴링)</h2>
      <span class="hint mono">등록 {stream.devices.length}대</span>
    </div>

    <div class="controls">
      <label class="id-field">
        <span>장비 ID</span>
        <input
          type="text"
          class="mono"
          bind:value={id}
          disabled={locked}
          aria-describedby="id-hint"
          aria-invalid={!validId}
        />
      </label>
      <button
        type="button"
        class="primary start-btn"
        disabled={!validId || !config || !canRead(config) || !canControl || pending.includes(id)}
        onclick={() => change(id, 'start')}
      >
        폴링 시작
      </button>
      <span id="id-hint" class="hint">영문·숫자·-·_ (1~64자)</span>
      {#if locked}
        <span class="readonly-hint">터치 잠금 활성 · 조회 전용</span>
      {:else if !lease.isHolder}
        <span class="readonly-hint">제어권 획득 후 제어 가능</span>
      {/if}
    </div>
  </header>

  {#if actionError}
    <div class="err-banner" role="alert">{actionError}</div>
  {/if}
  {#if streamStale && stream.framesReceived > 0}
    <div role="status" class="stale-banner">
      바이너리 스트림 재연결 중 · 표시된 기록은 마지막 수신 스냅샷입니다.
    </div>
  {/if}

  <div class="device-scroll">
    <div class="device-grid">
      {#each stream.devices as device (device.id)}
        <PollDevice
          {device}
          stale={streamStale}
          pending={pending.includes(device.id)}
          {canControl}
          onstop={(target) => change(target, 'stop')}
          onreset={(target) => change(target, 'reset')}
        />
      {:else}
        <div class="empty-box">
          {stream.hasFullSnapshot
            ? '등록된 폴링 장비가 없습니다. 상단에서 장비 ID를 입력해 폴링을 시작하세요.'
            : '실시간 바이너리 스냅샷을 수신하는 중입니다.'}
        </div>
      {/each}
    </div>
  </div>
</section>

<style>
  .poll-panel {
    flex: 1;
    min-height: 0;
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .poll-toolbar {
    flex-shrink: 0;
    background: var(--bg-header);
    border-bottom: 1px solid var(--border-color);
    padding: 8px 12px;
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .title-block {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  h2 {
    margin: 0;
    font-size: 0.92rem;
    color: var(--text-primary);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .id-field {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 0.8rem;
    color: var(--text-secondary);
    font-weight: 600;
  }
  .id-field input {
    width: 130px;
  }
  .start-btn {
    min-height: 36px;
    padding: 6px 14px;
  }
  .hint {
    color: var(--text-muted);
    font-size: 0.76rem;
  }
  .readonly-hint {
    color: var(--sig-amber);
    font-size: 0.78rem;
    font-weight: 600;
  }
  .err-banner {
    flex-shrink: 0;
    padding: 6px 12px;
    background: var(--sig-red-bg);
    border-bottom: 1px solid var(--sig-red);
    color: #fecaca;
    font-size: 0.8rem;
  }
  .stale-banner {
    flex-shrink: 0;
    padding: 6px 12px;
    background: var(--sig-amber-bg);
    border-bottom: 1px solid var(--sig-amber);
    color: #fde68a;
    font-size: 0.8rem;
  }
  .device-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 10px;
  }
  .device-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(460px, 1fr));
    gap: 10px;
  }
  .empty-box {
    grid-column: 1 / -1;
    padding: 32px 16px;
    text-align: center;
    color: var(--text-secondary);
    background: var(--bg-subtle);
    border: 1px dashed var(--border-color);
    border-radius: var(--radius-sm);
    font-size: 0.85rem;
  }
</style>
