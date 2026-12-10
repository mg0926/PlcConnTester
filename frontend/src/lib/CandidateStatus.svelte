<script lang="ts">
  import type { ProtocolCandidate } from './api';
  let { candidate, supported }: { candidate: ProtocolCandidate; supported: boolean } = $props();
</script>

<div class="evidence">
  <span
    class="tag"
    class:confirmed={candidate.status === '문서 확인'}
    class:conditional={candidate.status === '조건부'}
    class:tool={candidate.status === '도구 연결'}
  >
    {candidate.status}
  </span>
  {#if !supported}
    <span class="tag unsupported">시험 드라이버 없음</span>
  {/if}
  <span class="note">{candidate.note}</span>
</div>

<style>
  .evidence {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: 0.8rem;
    color: var(--text-secondary);
    padding: 6px 8px;
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
  }
  .tag {
    display: inline-flex;
    align-items: center;
    border: 1px solid var(--border-color);
    background: var(--bg-header);
    color: var(--text-secondary);
    border-radius: var(--radius-sm);
    padding: 1px 7px;
    font-size: 0.74rem;
    font-weight: 700;
  }
  .confirmed {
    background: var(--sig-green-bg);
    color: var(--sig-green);
    border-color: rgba(34, 197, 94, 0.45);
  }
  .conditional {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
    border-color: rgba(245, 158, 11, 0.45);
  }
  .tool {
    background: var(--sig-cyan-bg);
    color: var(--sig-cyan);
    border-color: rgba(56, 189, 248, 0.45);
  }
  .unsupported {
    background: var(--sig-red-bg);
    color: var(--sig-red);
    border-color: rgba(239, 68, 68, 0.45);
  }
  .note {
    color: var(--text-secondary);
  }
</style>
