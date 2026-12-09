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
  let connection = $derived(stale ? '스트림 확인 불가' : phase === 'stopped' ? '중지됨' :
    phase === 'backoff' ? '비활성 · 재연결 대기' :
    phase === 'polling' && device.last?.connected ? '활성' : '확인 중');
  let historic = $derived(stale || quality !== 'good' || phase !== 'polling' || !device.last?.read_succeeded);
  const clock = new Intl.DateTimeFormat('ko-KR', {
    year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit',
    minute: '2-digit', second: '2-digit', fractionalSecondDigits: 3, hour12: false,
  });
</script>

<article aria-label={`장비 ${device.id}`}>
  <div class="top">
    <div>
      <h3>{device.name}</h3>
      <code>{device.id}</code> · {device.protocol}
      <span class={`quality ${quality}`}>{qualities[quality]}</span>
    </div>
    <div class="btn-group">
      <button onclick={() => onreset(device.id)} disabled={pending || !canControl || !device.running}>세션 리셋</button>
      <button onclick={() => onstop(device.id)} disabled={pending || !canControl || !device.running}>폴링 중지</button>
    </div>
  </div>
  <div class="summary">
    {stale ? '마지막 확인 상태' : '수집 상태'}: {phases[phase]}
    {#if phase === 'backoff'} ({device.backoff_ms} ms){/if}
    · {internal ? '내부 세션 (네트워크 미사용)' : 'TCP 소켓'}: {connection}
  </div>
  <div class="meta">주기 {device.poll_interval_ms} ms · 요청 #{device.request_id}{device.in_flight ? ' (진행 중)' : ''} · 성공 {device.successes} · 실패 {device.failures}</div>
  <strong>최근 완료 시도</strong>
  <AttemptStages result={device.last} {internal} />
  <div class="values">
    <strong>마지막 성공 값:</strong>
    {#if device.last_success_ms !== null}
      [{device.last_values.join(', ')}] · 성공 시각: <time datetime={new Date(device.last_success_ms).toISOString()}>{clock.format(device.last_success_ms)}</time>
      {#if historic}<span class="historic">이전 값 · 현재 유효성 미확인</span>{/if}
    {:else}
      아직 성공 이력 없음
    {/if}
  </div>
  <details ontoggle={event => showLogs = event.currentTarget.open}>
    <summary>장비 로그 ({device.logs.length}건 · 폐기 {device.logs_dropped}건)</summary>
    {#if showLogs}
      {#if device.logs.length}
        <ul>{#each device.logs as log}
          <li><time datetime={new Date(log.at_ms).toISOString()}>{clock.format(log.at_ms)}</time> · #{log.request_id} · {log.message}</li>
        {/each}</ul>
      {:else}<p>기록된 로그가 없습니다.</p>{/if}
    {/if}
  </details>
</article>

<style>
  article { padding: .9rem; display: grid; gap: .6rem; border: 1px solid #475569; border-radius: 8px; overflow-wrap: anywhere; }
  h3 { margin: 0 0 .25rem; font-size: 1rem; }
  code, .meta, details { color: #cbd5e1; font-size: .85rem; }
  .top { display: flex; align-items: flex-start; justify-content: space-between; gap: .5rem; flex-wrap: wrap; }
  .btn-group { display: flex; gap: .4rem; flex-wrap: wrap; }
  .quality { display: inline-block; margin-left: .4rem; padding: 1px 7px; border-radius: 999px; font-size: .75rem; font-weight: 700; }
  .quality.good { background: #14532d; color: #bbf7d0; }
  .quality.disconnected_stale, .quality.device_error { background: #450a0a; color: #fecaca; }
  .quality.init, .quality.stopped { background: #334155; color: #e2e8f0; }
  .summary { color: #bfdbfe; }
  .values { background: #0f172a; padding: .55rem; border-radius: 4px; }
  .historic { color: #fde68a; }
  summary { cursor: pointer; }
  ul { max-height: 12rem; overflow: auto; padding-left: 1.3rem; }
</style>
