<script lang="ts">
  import type { ProtocolCandidate } from './api';
  import { hasDriver } from './catalog';
  let { candidate }: { candidate: ProtocolCandidate } = $props();
</script>

<div class="evidence">
  <span class="tag" class:confirmed={candidate.status === '문서 확인'}
    class:conditional={candidate.status === '조건부'}
    class:tool={candidate.status === '도구 연결'}>{candidate.status}</span>
  {#if !hasDriver(candidate)}<span class="tag">시험 드라이버 없음</span>{/if}
  <span>{candidate.note}</span>
</div>

<style>
  .evidence { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; font-size: .85rem; color: #cbd5e1; }
  .tag { border: 1px solid #64748b; border-radius: 999px; padding: .2rem .6rem; }
  .confirmed { color: #6ee7b7; border-color: #059669; }
  .conditional { color: #fde68a; border-color: #a16207; }
  .tool { color: #c4b5fd; border-color: #7c3aed; }
</style>
