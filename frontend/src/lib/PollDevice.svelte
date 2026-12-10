<script lang="ts">
  import type { PollSnapshot } from './api';
  import AttemptStages from './AttemptStages.svelte';

  let { device, stale, pending, canControl, onstop, onreset }: {
    device: PollSnapshot;
    stale: boolean;
    pending: boolean;
    canControl: boolean;
    onstop: (id: string) => void;
    onreset: (id: string) => void;
  } = $props();

  const phases = { starting: '시작 중', polling: '폴링 중', backoff: '재연결 대기', stopped: '중지됨' };
  const qualities = {
    init: '초기화',
    good: '정상',
    disconnected_stale: '연결 끊김 · 이전 값 보존',
    device_error: '장비 오류',
    stopped: '중지됨',
  };
  let showLogs = $state(false);
  let internal = $derived(device.protocol === 'Seeded simulator');
  let phase = $derived(!device.running ? 'stopped' : device.phase);
  let quality = $derived(device.quality ?? (phase === 'stopped' ? 'stopped' : device.last?.read_succeeded ? 'good' : 'init'));
  let connection = $derived(
    stale
      ? '스트림 확인 불가'
      : phase === 'stopped'
        ? '중지됨'
        : phase === 'backoff'
          ? '비활성 · 재연결 대기'
          : phase === 'polling' && device.last?.connected
            ? '활성'
            : '확인 중',
  );
  let historic = $derived(stale || quality !== 'good' || phase !== 'polling' || !device.last?.read_succeeded);
  let staleWarning = $derived(quality === 'disconnected_stale' || stale);
  const clock = new Intl.DateTimeFormat('ko-KR', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    fractionalSecondDigits: 3,
    hour12: false,
  });
</script>

<article class={`hmi-device q-${quality}`} aria-label={`장비 ${device.id}`}>
  <header class="dev-head">
    <div class="dev-title">
      <span class={`led q-${quality}`} aria-hidden="true"></span>
      <h3>{device.name}</h3>
      <code class="mono">{device.id}</code>
      <span class="proto">{device.protocol}</span>
      <span class={`quality ${quality}`}>{qualities[quality]}</span>
    </div>
    <div class="btn-group">
      <button type="button" class="ctrl-btn" onclick={() => onreset(device.id)} disabled={pending || !canControl || !device.running}>
        세션 리셋
      </button>
      <button type="button" class="ctrl-btn" onclick={() => onstop(device.id)} disabled={pending || !canControl || !device.running}>
        폴링 중지
      </button>
    </div>
  </header>

  <div class="metrics-strip mono">
    <div class="metric">
      <span class="m-label">수집 상태</span>
      <strong>{phases[phase]}{phase === 'backoff' ? ` (${device.backoff_ms}ms)` : ''}</strong>
    </div>
    <div class="metric">
      <span class="m-label">{internal ? '내부 세션' : 'TCP 소켓'}</span>
      <strong>{internal ? '내부 세션 (네트워크 미사용): ' : 'TCP 소켓: '}{connection}</strong>
    </div>
    <div class="metric">
      <span class="m-label">주기 / 지연</span>
      <strong>{device.poll_interval_ms} ms / {device.last?.elapsed_ms ?? 0} ms</strong>
    </div>
    <div class="metric">
      <span class="m-label">요청 · 성공 / 실패</span>
      <strong>#{device.request_id}{device.in_flight ? '*' : ''} · {device.successes} / {device.failures}</strong>
    </div>
  </div>

  <div class="stage-box">
    <AttemptStages result={device.last} {internal} />
  </div>

  <div class="values" class:stale-warn={staleWarning || historic}>
    <div class="val-head">
      <strong>마지막 성공 값:</strong>
      {#if historic}
        <span class="historic-badge">이전 값 · 현재 유효성 미확인</span>
      {/if}
    </div>
    {#if device.last_success_ms !== null}
      <div class="val-data mono">
        [{device.last_values.join(', ')}] · 성공 시각:
        <time datetime={new Date(device.last_success_ms).toISOString()}>{clock.format(device.last_success_ms)}</time>
      </div>
    {:else}
      <div class="val-empty">아직 성공 이력 없음</div>
    {/if}
  </div>

  <details class="dev-logs" ontoggle={(event) => (showLogs = event.currentTarget.open)}>
    <summary class="mono">장비 로그 ({device.logs.length}건 · 폐기 {device.logs_dropped}건)</summary>
    {#if showLogs}
      {#if device.logs.length}
        <ul class="mono">
          {#each device.logs as log, idx (`${log.at_ms}-${log.request_id}-${idx}`)}
            <li>
              <time datetime={new Date(log.at_ms).toISOString()}>{clock.format(log.at_ms)}</time> · #{log.request_id} · {log.message}
            </li>
          {/each}
        </ul>
      {:else}
        <p class="val-empty">기록된 로그가 없습니다.</p>
      {/if}
    {/if}
  </details>
</article>

<style>
  .hmi-device {
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-left: 3px solid var(--border-strong);
    border-radius: var(--radius-md);
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow-wrap: anywhere;
  }
  .hmi-device.q-good {
    border-left-color: var(--sig-green);
  }
  .hmi-device.q-disconnected_stale {
    border-left-color: var(--sig-amber);
  }
  .hmi-device.q-device_error {
    border-left-color: var(--sig-red);
  }
  .dev-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--border-color);
  }
  .dev-title {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .led {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-muted);
    flex-shrink: 0;
  }
  .led.q-good {
    background: var(--sig-green);
  }
  .led.q-disconnected_stale {
    background: var(--sig-amber);
  }
  .led.q-device_error {
    background: var(--sig-red);
  }
  h3 {
    margin: 0;
    font-size: 0.92rem;
    color: var(--text-primary);
  }
  code {
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    padding: 1px 6px;
    border-radius: var(--radius-sm);
    font-size: 0.76rem;
    color: var(--sig-cyan);
  }
  .proto {
    color: var(--text-secondary);
    font-size: 0.76rem;
  }
  .quality {
    display: inline-block;
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    font-size: 0.74rem;
    font-weight: 700;
    border: 1px solid var(--border-color);
  }
  .quality.good {
    background: var(--sig-green-bg);
    color: var(--sig-green);
    border-color: rgba(34, 197, 94, 0.45);
  }
  .quality.disconnected_stale {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
    border-color: var(--sig-amber);
  }
  .quality.device_error {
    background: var(--sig-red-bg);
    color: var(--sig-red);
    border-color: rgba(239, 68, 68, 0.45);
  }
  .quality.init,
  .quality.stopped {
    background: var(--bg-header);
    color: var(--text-secondary);
  }
  .btn-group {
    display: flex;
    gap: 5px;
  }
  .ctrl-btn {
    min-height: 30px;
    padding: 4px 10px;
    font-size: 0.76rem;
  }
  .metrics-strip {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 6px;
  }
  .metric {
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    padding: 5px 8px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 0.76rem;
  }
  .m-label {
    color: var(--text-muted);
    font-family: 'Segoe UI', system-ui, sans-serif;
    font-size: 0.7rem;
    font-weight: 600;
  }
  .stage-box {
    padding: 2px 0;
  }
  .values {
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    padding: 7px 10px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 0.8rem;
  }
  .values.stale-warn {
    border: 2px solid var(--sig-amber);
    background: rgba(245, 158, 11, 0.09);
  }
  .val-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .historic-badge {
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    background: var(--sig-amber-bg);
    border: 1px solid var(--sig-amber);
    color: #fde68a;
    font-size: 0.74rem;
    font-weight: 700;
  }
  .val-data {
    color: var(--text-primary);
    font-size: 0.8rem;
  }
  .val-empty {
    color: var(--text-muted);
    font-size: 0.78rem;
    margin: 0;
  }
  .dev-logs {
    font-size: 0.78rem;
    color: var(--text-secondary);
  }
  summary {
    cursor: pointer;
    font-weight: 600;
  }
  ul {
    max-height: 9rem;
    overflow-y: auto;
    margin: 6px 0 0;
    padding-left: 1.2rem;
    font-size: 0.74rem;
  }
</style>
