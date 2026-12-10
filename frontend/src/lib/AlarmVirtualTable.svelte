<script lang="ts">
  import type { AlarmEvent, AlarmSeverity } from './alarmBuffer';
  import type { AlarmStore } from './alarmStore.svelte';

  let { alarms, locked = false, expertMode = false }: {
    alarms: AlarmStore;
    locked?: boolean;
    expertMode?: boolean;
  } = $props();

  const ROW_HEIGHT = 36;
  const OVERSCAN = 6;

  let severityFilter = $state<AlarmSeverity | 'all'>('all');
  let deviceFilter = $state<string>('all');
  let searchQuery = $state<string>('');
  let scrollLocked = $state(false);

  let viewportEl = $state<HTMLDivElement | null>(null);
  let viewportHeight = $state(420);
  let scrollTop = $state(0);

  let lastTotalInserted = 0;

  let filteredIndices = $derived.by(() => {
    void alarms.version;
    return alarms.buildFilteredIndices({
      severity: severityFilter,
      deviceId: deviceFilter,
      query: searchQuery,
    });
  });

  let totalRows = $derived.by(() => {
    void alarms.version;
    return filteredIndices ? filteredIndices.length : alarms.count;
  });

  let totalHeight = $derived(totalRows * ROW_HEIGHT);

  let startIndex = $derived(Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN));
  let endIndex = $derived(
    Math.min(totalRows, Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN),
  );

  interface VisibleRow {
    rowIndex: number;
    event: AlarmEvent;
  }

  let visibleRows = $derived.by((): VisibleRow[] => {
    void alarms.version;
    const rows: VisibleRow[] = [];
    for (let i = startIndex; i < endIndex; i++) {
      const newestIdx = filteredIndices ? filteredIndices[i] : i;
      const ev = alarms.getNewestAt(newestIdx);
      if (ev) {
        rows.push({ rowIndex: i, event: ev });
      }
    }
    return rows;
  });

  let offsetY = $derived(startIndex * ROW_HEIGHT);

  $effect(() => {
    const el = viewportEl;
    if (!el) return;
    viewportHeight = Math.max(120, el.clientHeight || 420);
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const h = Math.round(entry.contentRect.height);
        if (h > 0) viewportHeight = h;
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  });

  $effect(() => {
    const currentTotal = alarms.totalInserted;
    const delta = currentTotal - lastTotalInserted;
    lastTotalInserted = currentTotal;
    if (delta <= 0 || !viewportEl) return;

    if (scrollLocked) {
      if (!filteredIndices && viewportEl.scrollTop > 0) {
        const nextTop = Math.min(
          Math.max(0, totalRows * ROW_HEIGHT - viewportHeight),
          viewportEl.scrollTop + delta * ROW_HEIGHT,
        );
        viewportEl.scrollTop = nextTop;
        scrollTop = nextTop;
      }
    } else if (viewportEl.scrollTop !== 0) {
      viewportEl.scrollTop = 0;
      scrollTop = 0;
    }
  });

  function handleScroll(e: Event) {
    const target = e.currentTarget as HTMLDivElement;
    scrollTop = target.scrollTop;
  }

  function formatTime(ms: number): string {
    const d = new Date(ms);
    const pad2 = (n: number) => String(n).padStart(2, '0');
    const pad3 = (n: number) => String(n).padStart(3, '0');
    return `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}.${pad3(d.getMilliseconds())}`;
  }

  const severityLabel: Record<AlarmSeverity, string> = {
    critical: '심각',
    warning: '경고',
    recovery: '복구',
    info: '정보',
  };
</script>

<section class="alarm-panel" aria-label="실시간 알람 표">
  <header class="header-row">
    <div class="title-block">
      <h2>실시간 알람 이력</h2>
      <span class="stats mono">
        버퍼 {alarms.count.toLocaleString()} / {alarms.capacity.toLocaleString()}건
        · 표시 {totalRows.toLocaleString()}건
        · DOM {visibleRows.length}
        {#if alarms.droppedCount > 0}
          <strong class="dropped">· 폐기 {alarms.droppedCount.toLocaleString()}건</strong>
        {/if}
      </span>
    </div>
    <div class="summary-pills mono">
      <span class="pill critical">심각 {alarms.criticalCount.toLocaleString()}</span>
      <span class="pill warning">경고 {alarms.warningCount.toLocaleString()}</span>
      <span class="pill recovery">복구 {alarms.recoveryCount.toLocaleString()}</span>
    </div>
  </header>

  <div class="toolbar">
    <label class="filter-field">
      <span>심각도</span>
      <select aria-label="알람 심각도 필터" bind:value={severityFilter}>
        <option value="all">전체</option>
        <option value="critical">심각 (단절/타임아웃)</option>
        <option value="warning">경고 (장비 오류)</option>
        <option value="recovery">복구</option>
        <option value="info">정보</option>
      </select>
    </label>

    <label class="filter-field">
      <span>장비</span>
      <select aria-label="알람 장비 필터" bind:value={deviceFilter}>
        <option value="all">전체 장비</option>
        {#each alarms.deviceIds as devId (devId)}
          <option value={devId}>{devId}</option>
        {/each}
      </select>
    </label>

    <label class="filter-field grow">
      <span>검색</span>
      <input
        type="text"
        aria-label="알람 검색"
        placeholder="코드 또는 메시지 검색..."
        bind:value={searchQuery}
      />
    </label>

    <button
      type="button"
      class="tool-btn"
      class:locked={scrollLocked}
      aria-pressed={scrollLocked}
      onclick={() => (scrollLocked = !scrollLocked)}
    >
      {scrollLocked ? '자동 스크롤 잠금됨' : '자동 스크롤 잠금'}
    </button>

    {#if expertMode}
      <button type="button" class="tool-btn" disabled={locked} onclick={() => !locked && alarms.injectBurst(10_000)}>
        +10,000건 부하 주입
      </button>
    {/if}

    <button type="button" class="tool-btn" onclick={() => !locked && alarms.clear()} disabled={locked || alarms.count === 0}>
      비우기
    </button>
  </div>

  <div class="table-head" role="row">
    <span class="col-time">시각</span>
    <span class="col-sev">심각도</span>
    <span class="col-dev">장비 ID</span>
    <span class="col-code">코드</span>
    <span class="col-msg">내용</span>
  </div>

  <div
    class="viewport"
    role="region"
    aria-label="알람 목록 스크롤 영역"
    bind:this={viewportEl}
    onscroll={handleScroll}
  >
    {#if totalRows === 0}
      <div class="empty">수신된 알람 이벤트가 없습니다.</div>
    {:else}
      <div class="spacer" style={`height: ${totalHeight}px;`}>
        <div class="rows-layer" style={`transform: translateY(${offsetY}px);`}>
          {#each visibleRows as row (row.event.id)}
            <div
              class={`alarm-row sev-${row.event.severity}`}
              data-alarm-row="true"
              style={`height: ${ROW_HEIGHT}px;`}
            >
              <span class="col-time mono">{formatTime(row.event.timestampMs)}</span>
              <span class="col-sev">
                <span class={`sev-badge ${row.event.severity}`}>
                  {severityLabel[row.event.severity]}
                </span>
              </span>
              <span class="col-dev mono" title={row.event.deviceName}>{row.event.deviceId}</span>
              <span class="col-code mono">{row.event.code}</span>
              <span class="col-msg" title={row.event.message}>{row.event.message}</span>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</section>

<style>
  .alarm-panel {
    flex: 1;
    min-height: 0;
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .header-row {
    flex-shrink: 0;
    background: var(--bg-header);
    border-bottom: 1px solid var(--border-color);
    padding: 8px 12px;
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .title-block {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 0.92rem;
    color: var(--text-primary);
  }
  .stats {
    font-size: 0.76rem;
    color: var(--text-secondary);
  }
  .dropped {
    color: var(--sig-amber);
  }
  .summary-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .pill {
    padding: 2px 8px;
    border-radius: var(--radius-sm);
    font-size: 0.75rem;
    font-weight: 700;
    border: 1px solid var(--border-color);
  }
  .pill.critical {
    background: var(--sig-red-bg);
    color: var(--sig-red);
    border-color: rgba(239, 68, 68, 0.45);
  }
  .pill.warning {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
    border-color: rgba(245, 158, 11, 0.45);
  }
  .pill.recovery {
    background: var(--sig-green-bg);
    color: var(--sig-green);
    border-color: rgba(34, 197, 94, 0.45);
  }
  .toolbar {
    flex-shrink: 0;
    padding: 8px 12px;
    background: var(--bg-subtle);
    border-bottom: 1px solid var(--border-color);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .filter-field {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 0.78rem;
    color: var(--text-secondary);
    font-weight: 600;
  }
  .filter-field span {
    white-space: nowrap;
    flex-shrink: 0;
  }
  .filter-field.grow {
    flex: 1 1 180px;
  }
  .filter-field.grow input {
    width: 100%;
  }
  .tool-btn {
    min-height: 34px;
    padding: 4px 10px;
    font-size: 0.78rem;
  }
  button.locked {
    background: var(--sig-amber-bg);
    border-color: var(--sig-amber);
    color: #fde68a;
  }
  .table-head,
  .alarm-row {
    display: grid;
    grid-template-columns: 106px 68px 116px 144px minmax(0, 1fr);
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    box-sizing: border-box;
  }
  .table-head {
    flex-shrink: 0;
    background: var(--bg-chassis);
    border-bottom: 1px solid var(--border-color);
    height: 30px;
    font-size: 0.75rem;
    font-weight: 700;
    color: var(--text-muted);
  }
  .viewport {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    background: var(--bg-input);
    position: relative;
    will-change: scroll-position;
  }
  .spacer {
    position: relative;
    width: 100%;
  }
  .rows-layer {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
  }
  .alarm-row {
    border-bottom: 1px solid rgba(52, 64, 84, 0.55);
    border-left: 4px solid transparent;
    font-size: 0.8rem;
    color: var(--text-primary);
  }
  .alarm-row.sev-critical {
    border-left-color: var(--sig-red);
    background: rgba(239, 68, 68, 0.08);
  }
  .alarm-row.sev-warning {
    border-left-color: var(--sig-amber);
    background: rgba(245, 158, 11, 0.08);
  }
  .alarm-row.sev-recovery {
    border-left-color: var(--sig-green);
    background: rgba(34, 197, 94, 0.07);
  }
  .alarm-row.sev-info {
    border-left-color: var(--sig-cyan);
    background: rgba(56, 189, 248, 0.06);
  }
  .col-time,
  .col-code {
    font-size: 0.76rem;
    color: var(--text-secondary);
    white-space: nowrap;
  }
  .col-dev {
    font-weight: 600;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .col-msg {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
  }
  .sev-badge {
    display: inline-block;
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    font-size: 0.72rem;
    font-weight: 700;
  }
  .sev-badge.critical {
    background: var(--sig-red-bg);
    color: var(--sig-red);
  }
  .sev-badge.warning {
    background: var(--sig-amber-bg);
    color: var(--sig-amber);
  }
  .sev-badge.recovery {
    background: var(--sig-green-bg);
    color: var(--sig-green);
  }
  .sev-badge.info {
    background: var(--sig-cyan-bg);
    color: var(--sig-cyan);
  }
  .empty {
    padding: 40px 16px;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.85rem;
  }
</style>
