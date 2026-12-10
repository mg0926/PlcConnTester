<script lang="ts">
  import type { StreamHz } from './binaryProtocol';
  import type { LeaseStore } from './leaseStore.svelte';
  import type { TelemetryStreamStore } from './streamStore.svelte';

  let { stream, lease, locked = false, expertMode = false }: {
    stream: TelemetryStreamStore;
    lease: LeaseStore;
    locked?: boolean;
    expertMode?: boolean;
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

<section class="stream-lease-strip" aria-label="실시간 스트림 및 제어권">
  <div class="segment">
    <span class={`led ${stream.connectionState}`} aria-hidden="true"></span>
    <span
      class={`status-tag ${stream.connectionState}`}
      title="바이너리 WebSocket 실시간 스트림 상태"
    >
      {connLabels[stream.connectionState]}
    </span>
    <span class="meta mono">
      협상 {stream.negotiatedHz}Hz
      {#if expertMode}
        · {stream.lastFrameType ? frameLabels[stream.lastFrameType] : '대기'} #{stream.lastSeq}
        · Q {stream.queuePeak}/{stream.queueCapacity}
      {/if}
      {#if stream.queueDropped > 0}
        <strong class="warn">· DROP {stream.queueDropped}</strong>
      {/if}
    </span>

    <div class="btn-group" role="group" aria-label="스트리밍 주사율 선택">
      {#each hzOptions as option (option)}
        <button
          type="button"
          class="strip-btn mono"
          class:active={stream.hz === option}
          aria-pressed={stream.hz === option}
          disabled={locked}
          onclick={() => !locked && stream.setHz(option)}
        >
          {option}Hz
        </button>
      {/each}
      <button
        type="button"
        class="strip-btn"
        onclick={() => !locked && stream.requestSnapshot()}
        disabled={locked || stream.connectionState !== 'connected'}
        title="FullSnapshot 전체 스냅샷 재동기화"
      >
        FullSnapshot 재동기화
      </button>
    </div>
    {#if stream.lastError}
      <span class="err" role="status">{stream.lastError}</span>
    {/if}
  </div>

  <div class="divider" aria-hidden="true"></div>

  <div class="segment">
    {#if lease.isHolder}
      <span class="led connected" aria-hidden="true"></span>
      <span class="status-tag holder" title="Stream Lease: 현재 세션이 제어 권한을 보유 중입니다.">제어권 보유 중</span>
      <span class="meta mono">
        {Math.ceil((lease.status?.remaining_ms ?? 0) / 1000)}s
        {#if expertMode}· E#{lease.status?.epoch ?? 0}{/if}
      </span>
    {:else if lease.heldByOther}
      <span class="led disconnected" aria-hidden="true"></span>
      <span class="status-tag locked" title="Stream Lease: 타 세션이 제어 권한을 점유 중입니다.">읽기 전용 · 타 세션 제어 중</span>
      <span class="meta mono">{lease.status?.holder_name ?? lease.status?.holder_id}</span>
    {:else}
      <span class="led reconnecting" aria-hidden="true"></span>
      <span class="status-tag readonly" title="Stream Lease: 제어 전 제어권을 획득해야 합니다.">읽기 전용 · 제어권 미할당</span>
    {/if}

    <div class="btn-group" role="group" aria-label="제어권 관리">
      {#if lease.isHolder}
        <button type="button" class="strip-btn" onclick={() => !locked && lease.release()} disabled={locked || lease.busy}>
          제어권 반납
        </button>
      {:else if lease.heldByOther}
        <button type="button" class="strip-btn danger" onclick={() => !locked && lease.takeover()} disabled={locked || lease.busy}>
          관리자 강제 인계
        </button>
      {:else}
        <button type="button" class="strip-btn primary" onclick={() => !locked && lease.acquire()} disabled={locked || lease.busy}>
          제어권 획득
        </button>
      {/if}
    </div>
    {#if lease.error}
      <span class="err" role="alert">{lease.error}</span>
    {/if}
  </div>
</section>

<style>
  .stream-lease-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
  }
  .segment {
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: 4px;
  }
  .divider {
    width: 1px;
    height: 18px;
    background: var(--border-color);
    flex-shrink: 0;
  }
  .led {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .led.connected {
    background: var(--sig-green);
  }
  .led.connecting,
  .led.reconnecting {
    background: var(--sig-amber);
  }
  .led.disconnected {
    background: var(--sig-red);
  }
  .status-tag {
    font-size: 0.72rem;
    font-weight: 700;
    padding: 2px 5px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-color);
    white-space: nowrap;
  }
  .status-tag.connected,
  .status-tag.holder {
    background: var(--sig-green-bg);
    color: var(--sig-green);
    border-color: rgba(34, 197, 94, 0.45);
  }
  .status-tag.connecting,
  .status-tag.reconnecting,
  .status-tag.readonly {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
    border-color: rgba(245, 158, 11, 0.45);
  }
  .status-tag.disconnected,
  .status-tag.locked {
    background: var(--sig-red-bg);
    color: var(--sig-red);
    border-color: rgba(239, 68, 68, 0.45);
  }
  .meta {
    color: var(--text-secondary);
    font-size: 0.72rem;
    white-space: nowrap;
  }
  .btn-group {
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .strip-btn {
    min-height: 26px;
    padding: 2px 5px;
    font-size: 0.72rem;
    white-space: nowrap;
  }
  button.active {
    background: var(--sig-cyan-bg);
    border-color: var(--sig-cyan);
    color: var(--sig-cyan);
  }
  button.danger {
    background: rgba(239, 68, 68, 0.2);
    border-color: var(--sig-red);
    color: #fecaca;
  }
  .warn {
    color: var(--sig-amber);
  }
  .err {
    color: var(--sig-red);
    font-size: 0.76rem;
  }
</style>
