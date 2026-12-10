<script lang="ts">
  import type { TierMode } from './tierMachine';
  import type { TierStore } from './tierStore.svelte';

  let { tier, locked = false }: { tier: TierStore; locked?: boolean } = $props();

  const modes: ReadonlyArray<{ id: TierMode; label: string; desc: string }> = [
    { id: 'auto', label: 'Auto', desc: 'FPS 저하 시 자동 하향' },
    { id: 'lite', label: 'Lite', desc: '10Hz · 15fps · 2,000건' },
    { id: 'standard', label: 'Standard', desc: '30Hz · 30fps · 10,000건' },
    { id: 'ultra', label: 'Ultra', desc: '60Hz · 60fps · 50,000건' },
  ];

  let remainingSec = $derived(Math.ceil(tier.remainingMs / 1000));
</script>

<section class="tier-module" aria-label="성능 Tier 설정">
  <div class="inline-row">
    <span class="badge mono" title={`목표 ${tier.profile.targetFps}fps · 실측 ${tier.measuredFps}fps · 알람 상한 ${tier.profile.alarmBufferCapacity.toLocaleString()}건`}>
      TIER {tier.mode.toUpperCase()} ({tier.measuredFps}fps)
    </span>

    <div class="mode-buttons" role="group" aria-label="성능 Tier 선택">
      {#each modes as m (m.id)}
        <button
          type="button"
          class="strip-btn"
          class:active={tier.mode === m.id}
          aria-pressed={tier.mode === m.id}
          title={m.desc}
          disabled={locked}
          onclick={() => !locked && tier.requestMode(m.id)}
        >
          {m.label}
        </button>
      {/each}
    </div>
  </div>

  {#if tier.pendingUpgrade}
    <div class="confirm-banner" role="alertdialog" aria-label="성능 Tier 변경 확인">
      <div class="confirm-text">
        <strong>상위 Tier({tier.pendingUpgrade.toMode.toUpperCase()}) 적용 확인 중</strong>
        <span>
          <strong class="mono">{remainingSec}초</strong> 이내에 변경을 유지하세요. 미확인 시 직전 안전 설정({tier.pendingUpgrade.fromMode.toUpperCase()})으로 자동 롤백됩니다.
        </span>
      </div>
      <div class="confirm-actions">
        <button type="button" class="primary mono" disabled={locked} onclick={() => !locked && tier.confirmUpgrade()}>
          변경 유지 ({remainingSec}s)
        </button>
        <button type="button" class="danger" disabled={locked} onclick={() => !locked && tier.revertUpgrade()}>
          즉시 복원
        </button>
      </div>
    </div>
  {:else if tier.lastNotice}
    <span class="notice" role="status">{tier.lastNotice}</span>
  {/if}
</section>

<style>
  .tier-module {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .inline-row {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .badge {
    font-size: 0.75rem;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: var(--radius-sm);
    background: var(--sig-cyan-bg);
    color: var(--sig-cyan);
    border: 1px solid rgba(56, 189, 248, 0.45);
    white-space: nowrap;
  }
  .mode-buttons {
    display: flex;
    gap: 4px;
  }
  .strip-btn {
    min-height: 26px;
    padding: 2px 7px;
    font-size: 0.74rem;
    white-space: nowrap;
  }
  button.active {
    background: var(--sig-cyan-bg);
    border-color: var(--sig-cyan);
    color: var(--sig-cyan);
  }
  .confirm-banner {
    position: fixed;
    top: 52px;
    left: 0;
    right: 0;
    z-index: 45;
    background: #1f1a10;
    border-bottom: 2px solid var(--sig-amber);
    padding: 10px 16px;
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .confirm-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 0.84rem;
    color: #fef3c7;
  }
  .confirm-actions {
    display: flex;
    gap: 8px;
  }
  .confirm-actions button {
    min-height: 36px;
  }
  button.danger {
    background: rgba(239, 68, 68, 0.25);
    border-color: var(--sig-red);
    color: #fecaca;
  }
  .notice {
    font-size: 0.75rem;
    color: var(--sig-cyan);
  }
</style>
