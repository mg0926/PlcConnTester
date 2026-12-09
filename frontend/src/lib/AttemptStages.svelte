<script lang="ts">
  import type { PlcReadResult } from './api';

  let { result, internal = false, write = false }: {
    result: PlcReadResult | null; internal?: boolean; write?: boolean;
  } = $props();
</script>

<div class="stages" aria-label="최근 시도 3단계 판정">
  <span class:ok={result?.connected} class:fail={result && !result.connected}>
    1. {internal ? '내부 연결' : 'TCP 연결'}: {result ? result.connected ? '성공' : '실패' : '대기'}
  </span>
  <span class:ok={result?.protocol_responded} class:fail={result && !result.protocol_responded}>
    2. 프로토콜 응답: {result ? result.protocol_responded ? '수신' : '미수신' : '대기'}
  </span>
  <span class:ok={result?.read_succeeded} class:fail={result && !result.read_succeeded}>
    3. 데이터 {write ? '쓰기' : '읽기'}: {result ? result.read_succeeded ? '성공' : '실패' : '대기'}
  </span>
</div>
{#if result}
  <div class="detail"><span>소요 시간: {result.elapsed_ms} ms</span> ·
    <span>오류 코드: {result.exception_code == null ? '없음' : `0x${result.exception_code.toString(16).toUpperCase().padStart(2, '0')}`}</span>
    {#if result.error}<span class="error">{result.error}</span>{/if}
  </div>
{/if}

<style>
  .stages { display: flex; flex-wrap: wrap; gap: .45rem; }
  .stages span { padding: .3rem .6rem; border: 1px solid #64748b; border-radius: 6px; font-size: .86rem; }
  .ok { color: #a7f3d0; background: #064e3b; }
  .fail { color: #fecaca; background: #450a0a; }
  .detail { color: #cbd5e1; font-size: .86rem; }
  .error { display: block; color: #fecaca; overflow-wrap: anywhere; }
</style>
