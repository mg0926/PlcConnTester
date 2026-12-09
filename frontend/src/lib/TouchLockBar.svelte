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

<section class="lock-bar" class:locked={touchLock.locked} aria-label="현장 터치 잠금 제어">
  <div class="top-row">
    <div class="status-group">
      <span class={`badge ${touchLock.locked ? 'is-locked' : 'is-open'}`}>
        {touchLock.locked ? '터치 잠금 활성 · 조회 전용' : '운전 제어 허용'}
      </span>
      <span class="desc">
        {#if touchLock.locked}
          뷰포트 줌/팬·알람 스크롤 조회만 허용되며 모든 제어·쓰기·설정 버튼이 차단되었습니다.
        {:else}
          현장 터치 패널 오조작 방지를 위해 잠금 모드를 켤 수 있습니다. (해제: 2초 길게 누르기 또는 해제 코드)
        {/if}
      </span>
    </div>

    <div class="actions">
      {#if !touchLock.locked}
        <button type="button" class="warn-btn" onclick={() => touchLock.lock()}>
          터치 잠금 활성화
        </button>
        <button type="button" onclick={() => (showCodeEditor = !showCodeEditor)}>
          {showCodeEditor ? '코드 설정 닫기' : '해제 코드 설정'}
        </button>
      {/if}
    </div>
  </div>

  {#if touchLock.locked}
    <div class="unlock-panel">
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
          <span class="hold-label">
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
        <button type="submit" class="primary">코드로 해제</button>
      </form>
    </div>
  {:else if showCodeEditor}
    <form class="code-editor" onsubmit={handleUpdateCode}>
      <label class="code-field">
        <span>새 해제 코드 (4~12자 영문/숫자, 기본 {touchLock.defaultCodeHint})</span>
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

  {#if touchLock.lastError}
    <div class="err" role="alert">{touchLock.lastError}</div>
  {:else if touchLock.lastNotice}
    <div class="notice" role="status">{touchLock.lastNotice}</div>
  {/if}
</section>

<style>
  .lock-bar {
    background: #1e293b;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .lock-bar.locked {
    border-color: #f59e0b;
    background: #1f1b16;
  }
  .top-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .status-group {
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
  }
  .badge.is-open {
    background: #14532d;
    color: #bbf7d0;
    border: 1px solid #22c55e;
  }
  .badge.is-locked {
    background: #78350f;
    color: #fef3c7;
    border: 1px solid #f59e0b;
  }
  .desc {
    color: #cbd5e1;
    font-size: 0.82rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .warn-btn {
    background: #b45309;
    border-color: #f59e0b;
    color: #fffbeb;
  }
  .unlock-panel {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px;
    padding-top: 4px;
    border-top: 1px solid #451a03;
  }
  .hold-box {
    flex: 1 1 260px;
  }
  .hold-btn {
    position: relative;
    overflow: hidden;
    width: 100%;
    min-height: 44px;
    background: #292524;
    border: 1px solid #f59e0b;
    color: #fef3c7;
    touch-action: manipulation;
    user-select: none;
  }
  .hold-fill {
    position: absolute;
    top: 0;
    left: 0;
    bottom: 0;
    background: rgba(245, 158, 11, 0.45);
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
    align-items: flex-end;
    gap: 8px;
  }
  .code-field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 0.78rem;
    color: #cbd5e1;
  }
  .code-field input {
    width: 150px;
  }
  .err {
    color: #fecaca;
    font-size: 0.82rem;
  }
  .notice {
    color: #fde68a;
    font-size: 0.82rem;
  }
</style>
