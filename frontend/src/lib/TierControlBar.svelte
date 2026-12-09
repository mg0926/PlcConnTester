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

<section class="tier-bar" aria-label="성능 Tier 설정">
  <div class="top-row">
    <div class="title-group">
      <span class="badge">Tier: {tier.mode.toUpperCase()}</span>
      <span class="meta">
        유효 프로필 <strong>{tier.profile.label}</strong>
        · 스트림 {tier.profile.streamHz}Hz
        · 목표 {tier.profile.targetFps}fps (실측 {tier.measuredFps}fps)
        · 알람 상한 {tier.profile.alarmBufferCapacity.toLocaleString()}건
        {#if tier.autoDowngradeCount > 0}
          · 자동 하향 {tier.autoDowngradeCount}회
        {/if}
      </span>
    </div>

    <div class="mode-buttons" role="group" aria-label="성능 Tier 선택">
      {#each modes as m (m.id)}
        <button
          type="button"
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
          화면이 정상적으로 반응하면 <strong>{remainingSec}초</strong> 이내에 변경을 유지하세요.
          미확인 시 직전 안전 설정({tier.pendingUpgrade.fromMode.toUpperCase()})으로 자동 롤백됩니다.
        </span>
      </div>
      <div class="confirm-actions">
        <button type="button" class="primary" disabled={locked} onclick={() => !locked && tier.confirmUpgrade()}>
          변경 유지 ({remainingSec}s)
        </button>
        <button type="button" class="danger" disabled={locked} onclick={() => !locked && tier.revertUpgrade()}>
          즉시 복원
        </button>
      </div>
    </div>
  {:else if tier.lastNotice}
    <div class="notice" role="status">{tier.lastNotice}</div>
  {/if}
</section>

<style>
  .tier-bar {
    background: #1e293b;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .top-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .title-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .badge {
    display: inline-block;
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 0.78rem;
    font-weight: 700;
    background: #1e3a8a;
    color: #bfdbfe;
    border: 1px solid #3b82f6;
  }
  .meta {
    color: #cbd5e1;
    font-size: 0.82rem;
  }
  .mode-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  button.active {
    background: #2563eb;
    border-color: #60a5fa;
  }
  .confirm-banner {
    background: #422006;
    border: 1px solid #f59e0b;
    border-radius: 8px;
    padding: 10px 14px;
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .confirm-text {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 0.84rem;
    color: #fef3c7;
  }
  .confirm-actions {
    display: flex;
    gap: 8px;
  }
  button.danger {
    background: #991b1b;
    border-color: #ef4444;
  }
  .notice {
    font-size: 0.82rem;
    color: #93c5fd;
  }
</style>
