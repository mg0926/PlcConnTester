<script lang="ts">
  import type { TouchLockStore } from './touchLockStore.svelte';

  let { touchLock }: { touchLock: TouchLockStore } = $props();

  let codeInput = $state('');
  let showCodeEditor = $state(false);
  let newCodeInput = $state('');

  let holdPercent = $derived(Math.round(touchLock.holdProgress * 100));
  let holdRemainingSec = $derived((touchLock.holdRemainingMs / 1000).toFixed(1));

  function handleCodeSubmit(e: SubmitEvent) {
    e.preventDefault();
    const res = touchLock.unlockWithCode(codeInput);
    if (res.unlocked) {
      codeInput = '';
    }
  }

  function handleUpdateCode(e: SubmitEvent) {
    e.preventDefault();
    const res = touchLock.setUnlockCode(newCodeInput);
    if (res.ok) {
      newCodeInput = '';
      showCodeEditor = false;
    }
  }

  function handleHoldKeyDown(e: KeyboardEvent) {
    if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) {
      e.preventDefault();
      touchLock.startHold();
    }
  }

  function handleHoldKeyUp(e: KeyboardEvent) {
    if (e.key === ' ' || e.key === 'Enter') {
      e.preventDefault();
      touchLock.cancelHold();
    }
  }
</script>

<section class="lock-module" class:locked={touchLock.locked} aria-label="현장 터치 잠금 제어">
  <div class="inline-row">
    <span class={`led ${touchLock.locked ? 'amber' : 'green'}`} aria-hidden="true"></span>
    <span
      class={`status-tag ${touchLock.locked ? 'is-locked' : 'is-open'}`}
      title="Touch Lock: 현장 터치 패널 오조작 방지를 위해 제어·쓰기·설정 버튼을 잠급니다."
    >
      {touchLock.locked ? '터치 잠금 활성 · 조회 전용' : '운전 제어 허용'}
    </span>

    {#if !touchLock.locked}
      <button type="button" class="strip-btn warn-btn" onclick={() => touchLock.lock()}>
        터치 잠금 활성화
      </button>
      <button type="button" class="strip-btn" onclick={() => (showCodeEditor = !showCodeEditor)}>
        {showCodeEditor ? '코드 설정 닫기' : '해제 코드 설정'}
      </button>
    {/if}
  </div>

  {#if touchLock.locked}
    <div class="overlay-bar" role="group" aria-label="터치 잠금 해제 패널">
      <div class="hold-box">
        <button
          type="button"
          class="hold-btn"
          aria-label="2초 길게 눌러 잠금 해제"
          onpointerdown={() => touchLock.startHold()}
          onpointerup={() => touchLock.cancelHold()}
          onpointerleave={() => touchLock.cancelHold()}
          onpointercancel={() => touchLock.cancelHold()}
          onkeydown={handleHoldKeyDown}
          onkeyup={handleHoldKeyUp}
        >
          <span class="hold-fill" style={`width: ${holdPercent}%;`}></span>
          <span class="hold-label mono">
            {#if touchLock.holding}
              잠금 해제 중... {holdRemainingSec}초 남음 ({holdPercent}%)
            {:else}
              2초 길게 눌러 잠금 해제
            {/if}
          </span>
        </button>
      </div>

      <form class="code-form" onsubmit={handleCodeSubmit}>
        <label class="code-field">
          <span>해제 코드</span>
          <input
            type="password"
            aria-label="잠금 해제 코드"
            autocomplete="off"
            placeholder="코드 입력"
            bind:value={codeInput}
          />
        </label>
        <button type="submit" class="primary unlock-btn">코드로 해제</button>
      </form>

      {#if touchLock.lastError}
        <div class="err" role="alert">{touchLock.lastError}</div>
      {/if}
    </div>
  {:else if showCodeEditor}
    <form class="code-editor" onsubmit={handleUpdateCode}>
      <label class="code-field">
        <span>새 해제 코드 (4~12자, 기본 {touchLock.defaultCodeHint})</span>
        <input
          type="password"
          aria-label="새 해제 코드"
          autocomplete="off"
          placeholder="예: 2470"
          bind:value={newCodeInput}
        />
      </label>
      <button type="submit" class="primary">해제 코드 저장</button>
    </form>
  {/if}

  {#if !touchLock.locked && touchLock.lastError}
    <div class="err" role="alert">{touchLock.lastError}</div>
  {:else if touchLock.lastNotice}
    <div class="notice" role="status">{touchLock.lastNotice}</div>
  {/if}
</section>

<style>
  .lock-module {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
  }
  .inline-row {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: nowrap;
  }
  .led {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .led.green {
    background: var(--sig-green);
  }
  .led.amber {
    background: var(--sig-amber);
  }
  .status-tag {
    font-size: 0.72rem;
    font-weight: 700;
    padding: 2px 5px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-color);
    white-space: nowrap;
  }
  .status-tag.is-open {
    background: var(--sig-green-bg);
    color: var(--sig-green);
    border-color: rgba(34, 197, 94, 0.45);
  }
  .status-tag.is-locked {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
    border-color: var(--sig-amber);
  }
  .strip-btn {
    min-height: 26px;
    padding: 2px 6px;
    font-size: 0.72rem;
    white-space: nowrap;
  }
  .warn-btn {
    background: rgba(245, 158, 11, 0.2);
    border-color: var(--sig-amber);
    color: #fde68a;
  }
  .warn-btn:hover:not(:disabled) {
    background: rgba(245, 158, 11, 0.34);
  }
  .overlay-bar {
    position: fixed;
    top: 52px;
    left: 0;
    right: 0;
    z-index: 40;
    background: #1f1a10;
    border-bottom: 2px solid var(--sig-amber);
    padding: 8px 14px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  .hold-box {
    flex: 1 1 260px;
    max-width: 420px;
  }
  .hold-btn {
    position: relative;
    overflow: hidden;
    width: 100%;
    min-height: var(--touch-min);
    background: var(--bg-input);
    border: 2px solid var(--sig-amber);
    color: #fde68a;
    touch-action: manipulation;
    user-select: none;
  }
  .hold-fill {
    position: absolute;
    top: 0;
    left: 0;
    bottom: 0;
    background: rgba(245, 158, 11, 0.35);
    pointer-events: none;
    transition: width 40ms linear;
  }
  .hold-label {
    position: relative;
    z-index: 1;
  }
  .code-form,
  .code-editor {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .code-field {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }
  .code-field input {
    width: 130px;
    min-height: 36px;
  }
  .unlock-btn {
    min-height: var(--touch-min);
  }
  .err {
    color: var(--sig-red);
    font-size: 0.78rem;
    font-weight: 600;
  }
  .notice {
    color: var(--sig-amber);
    font-size: 0.76rem;
  }
</style>
