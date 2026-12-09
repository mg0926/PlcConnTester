<script lang="ts">
  import type { StreamHz } from './binaryProtocol';
  import type { LeaseStore } from './leaseStore.svelte';
  import type { TelemetryStreamStore } from './streamStore.svelte';

  let { stream, lease, locked = false }: {
    stream: TelemetryStreamStore;
    lease: LeaseStore;
    locked?: boolean;
  } = $props();

  const hzOptions: StreamHz[] = [10, 30, 60];
  const connLabels = {
    connecting: '스트림 접속 중',
    connected: '바이너리 스트림 연결됨',
    reconnecting: '스트림 재접속 중',
    disconnected: '스트림 연결 끊김',
  };
  const frameLabels = {
    full_snapshot: 'FullSnapshot',
    delta: 'Delta',
  };
</script>

<section class="bar" aria-label="실시간 스트림 및 제어권">
  <div class="group">
    <div class="title-row">
      <span class={`badge ${stream.connectionState}`}>
        {connLabels[stream.connectionState]}
      </span>
      <span class="meta">
        협상 {stream.negotiatedHz}Hz · {stream.lastFrameType ? frameLabels[stream.lastFrameType] : '대기'} #{stream.lastSeq}
        · 프레임 {stream.framesReceived}
        · 큐 피크 {stream.queuePeak}/{stream.queueCapacity}
        {#if stream.queueDropped > 0}
          <strong class="warn">· 폐기 {stream.queueDropped}건</strong>
        {/if}
      </span>
    </div>
    <div class="controls" role="group" aria-label="스트리밍 주사율 선택">
      <span class="label">주사율</span>
      {#each hzOptions as option}
        <button
          type="button"
          class:active={stream.hz === option}
          aria-pressed={stream.hz === option}
          disabled={locked}
          onclick={() => !locked && stream.setHz(option)}
        >
          {option}Hz
        </button>
      {/each}
      <button type="button" onclick={() => !locked && stream.requestSnapshot()} disabled={locked || stream.connectionState !== 'connected'}>
        FullSnapshot 재동기화
      </button>
    </div>
    {#if stream.lastError}
      <div class="err" role="status">{stream.lastError}</div>
    {/if}
  </div>

  <div class="group lease-group">
    <div class="title-row">
      {#if lease.isHolder}
        <span class="badge holder">제어권 보유 중</span>
        <span class="meta">
          Epoch #{lease.status?.epoch ?? 0} · 본 세션 ({lease.clientId}) · 잔여 {Math.ceil((lease.status?.remaining_ms ?? 0) / 1000)}s
        </span>
      {:else if lease.heldByOther}
        <span class="badge locked">읽기 전용 · 타 세션 제어 중</span>
        <span class="meta">
          보유자: {lease.status?.holder_name ?? lease.status?.holder_id} ({lease.status?.host_type ?? '-'}) · Epoch #{lease.status?.epoch ?? 0}
        </span>
      {:else}
        <span class="badge readonly">읽기 전용 · 제어권 미할당</span>
        <span class="meta">시작/중지/리셋/쓰기 수행 전 제어권을 획득하세요.</span>
      {/if}
    </div>
    <div class="controls" role="group" aria-label="제어권 관리">
      {#if lease.isHolder}
        <button type="button" onclick={() => !locked && lease.release()} disabled={locked || lease.busy}>
          제어권 반납
        </button>
      {:else if lease.heldByOther}
        <button type="button" class="danger" onclick={() => !locked && lease.takeover()} disabled={locked || lease.busy}>
          관리자 강제 인계
        </button>
      {:else}
        <button type="button" class="primary" onclick={() => !locked && lease.acquire()} disabled={locked || lease.busy}>
          제어권 획득
        </button>
      {/if}
    </div>
    {#if lease.error}
      <div class="err" role="alert">{lease.error}</div>
    {/if}
  </div>
</section>

<style>
  .bar {
    background: #1e293b;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 12px 16px;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
    gap: 14px;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .label {
    color: #94a3b8;
    font-size: 0.85rem;
    font-weight: 600;
  }
  .meta {
    color: #cbd5e1;
    font-size: 0.82rem;
  }
  .badge {
    display: inline-block;
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 0.78rem;
    font-weight: 700;
  }
  .badge.connected, .badge.holder {
    background: #14532d;
    color: #bbf7d0;
    border: 1px solid #22c55e;
  }
  .badge.connecting, .badge.reconnecting, .badge.readonly {
    background: #422006;
    color: #fde68a;
    border: 1px solid #eab308;
  }
  .badge.disconnected, .badge.locked {
    background: #450a0a;
    color: #fecaca;
    border: 1px solid #ef4444;
  }
  button.active {
    background: #2563eb;
    border-color: #60a5fa;
  }
  button.danger {
    background: #991b1b;
    border-color: #ef4444;
  }
  .warn {
    color: #fde68a;
  }
  .err {
    color: #fecaca;
    font-size: 0.82rem;
    overflow-wrap: anywhere;
  }
</style>
