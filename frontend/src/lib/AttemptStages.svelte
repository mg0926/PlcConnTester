<script lang="ts">
  import type { PlcReadResult } from './api';

  let { result, internal = false, write = false }: {
    result: PlcReadResult | null;
    internal?: boolean;
    write?: boolean;
  } = $props();

  let stage1State = $derived(
    !result ? 'idle' : result.connected ? 'ok' : 'fail',
  );
  let stage2State = $derived(
    !result ? 'idle' : result.protocol_responded ? 'ok' : 'fail',
  );
  let stage3State = $derived(
    !result ? 'idle' : result.read_succeeded ? 'ok' : 'fail',
  );

  let failureGuide = $derived.by(() => {
    if (!result || result.read_succeeded) return null;
    if (!result.connected) {
      return internal
        ? '내부 시뮬레이터 연결 상태를 확인하고 백엔드 프로세스 상태를 점검해 주세요.'
        : 'IP 주소, 포트 번호, 네트워크 케이블 및 PLC 전원 상태를 확인해 주세요.';
    }
    if (!result.protocol_responded) {
      return '포트·프로토콜 설정(Unit ID, 프로토콜 종류)과 PLC 통신 허용 설정을 확인해 주세요.';
    }
    return '읽기/쓰기 영역, 시작 주소, 레지스터 개수 범위 및 제어권 보유 상태를 확인해 주세요.';
  });
</script>

<div class="stepper" aria-label="최근 시도 3단계 판정">
  <div class={`step ${stage1State}`}>
    <span class="step-led" aria-hidden="true"></span>
    <span class="step-text">
      1. {internal ? '내부 연결' : 'TCP 연결'}: {result ? (result.connected ? '성공' : '실패') : '대기'}
    </span>
  </div>
  <span class="connector" aria-hidden="true">▸</span>
  <div class={`step ${stage2State}`}>
    <span class="step-led" aria-hidden="true"></span>
    <span class="step-text">
      2. 프로토콜 응답: {result ? (result.protocol_responded ? '수신' : '미수신') : '대기'}
    </span>
  </div>
  <span class="connector" aria-hidden="true">▸</span>
  <div class={`step ${stage3State}`}>
    <span class="step-led" aria-hidden="true"></span>
    <span class="step-text">
      3. 데이터 {write ? '쓰기' : '읽기'}: {result ? (result.read_succeeded ? '성공' : '실패') : '대기'}
    </span>
  </div>
</div>

{#if failureGuide}
  <div class="guide" role="status">
    <strong>조치 안내:</strong> {failureGuide}
  </div>
{/if}

{#if result}
  <div class="detail mono">
    <span>소요 시간: {result.elapsed_ms} ms</span> ·
    <span>오류 코드: {result.exception_code == null ? '없음' : `0x${result.exception_code.toString(16).toUpperCase().padStart(2, '0')}`}</span>
    {#if result.error}
      <span class="error">{result.error}</span>
    {/if}
  </div>
{/if}

<style>
  .stepper {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .step {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-color);
    background: var(--bg-input);
    color: var(--text-secondary);
    font-size: 0.8rem;
    font-weight: 600;
  }
  .step-led {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-muted);
    flex-shrink: 0;
  }
  .step.ok {
    background: var(--sig-green-bg);
    border-color: rgba(34, 197, 94, 0.5);
    color: #bbf7d0;
  }
  .step.ok .step-led {
    background: var(--sig-green);
  }
  .step.fail {
    background: var(--sig-red-bg);
    border-color: rgba(239, 68, 68, 0.55);
    color: #fecaca;
  }
  .step.fail .step-led {
    background: var(--sig-red);
  }
  .connector {
    color: var(--text-muted);
    font-size: 0.78rem;
  }
  .guide {
    margin-top: 6px;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    background: var(--sig-amber-bg);
    border: 1px solid rgba(245, 158, 11, 0.5);
    color: #fde68a;
    font-size: 0.8rem;
  }
  .detail {
    margin-top: 4px;
    color: var(--text-secondary);
    font-size: 0.78rem;
  }
  .error {
    display: block;
    margin-top: 3px;
    color: #fecaca;
    font-family: 'Segoe UI', system-ui, sans-serif;
    overflow-wrap: anywhere;
  }
</style>
