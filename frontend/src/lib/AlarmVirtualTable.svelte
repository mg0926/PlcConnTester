<script lang="ts">
  import type { AlarmEvent, AlarmSeverity } from './alarmBuffer';
  import type { AlarmStore } from './alarmStore.svelte';

  let { alarms, locked = false }: { alarms: AlarmStore; locked?: boolean } = $props();

  const ROW_HEIGHT = 34;
  const OVERSCAN = 6;

  let severityFilter = $state<AlarmSeverity | 'all'>('all');
  let deviceFilter = $state<string>('all');
  let searchQuery = $state<string>('');
  let scrollLocked = $state(false);

  let viewportEl = $state<HTMLDivElement | null>(null);
  let viewportHeight = $state(320);
  let scrollTop = $state(0);

  // 이전 삽입 수를 추적해 자동 스크롤 잠금 시 현재 보고 있는 행의 위치를 보정한다.
  let lastTotalInserted = 0;

  let filteredIndices = $derived.by(() => {
    // alarms.version 의존성으로 버퍼 갱신 시에만 재계산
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

  // ResizeObserver로 스크롤 뷰포트 높이를 추적하고 언마운트 시 해제한다 (OPS-VIEW).
  $effect(() => {
    const el = viewportEl;
    if (!el) return;
    viewportHeight = Math.max(120, el.clientHeight || 320);
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(entries => {
      for (const entry of entries) {
        const h = Math.round(entry.contentRect.height);
        if (h > 0) viewportHeight = h;
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  });

  // 신규 알람 유입 시 자동 스크롤 잠금 여부에 따라 스크롤 위치를 유지하거나 최상단(최신)을 추적한다.
  $effect(() => {
    const currentTotal = alarms.totalInserted;
    const delta = currentTotal - lastTotalInserted;
    lastTotalInserted = currentTotal;
    if (delta <= 0 || !viewportEl) return;

    if (scrollLocked) {
      // 필터가 없고 잠금 상태이면 추가된 행만큼 아래로 보정해 현재 시야를 고정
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

<section class="alarm-card" aria-label="실시간 알람 표">
  <div class="header-row">
    <div>
      <h2>가상 스크롤 알람 표</h2>
      <p class="stats">
        버퍼 {alarms.count.toLocaleString()} / {alarms.capacity.toLocaleString()}건
        · 표시 {totalRows.toLocaleString()}건
        · DOM 행 {visibleRows.length}개
        · 피크 {alarms.peakCount.toLocaleString()}
        {#if alarms.droppedCount > 0}
          <strong class="dropped">· 링 폐기 {alarms.droppedCount.toLocaleString()}건</strong>
        {/if}
      </p>
    </div>
    <div class="summary-pills">
      <span class="pill critical">심각 {alarms.criticalCount.toLocaleString()}</span>
      <span class="pill warning">경고 {alarms.warningCount.toLocaleString()}</span>
      <span class="pill recovery">복구 {alarms.recoveryCount.toLocaleString()}</span>
    </div>
  </div>

  <div class="toolbar">
    <label class="filter-field">
      심각도
      <select aria-label="알람 심각도 필터" bind:value={severityFilter}>
        <option value="all">전체</option>
        <option value="critical">심각 (단절/타임아웃)</option>
        <option value="warning">경고 (장비 오류)</option>
        <option value="recovery">복구</option>
        <option value="info">정보</option>
      </select>
    </label>

    <label class="filter-field">
      장비
      <select aria-label="알람 장비 필터" bind:value={deviceFilter}>
        <option value="all">전체 장비</option>
        {#each alarms.deviceIds as devId (devId)}
          <option value={devId}>{devId}</option>
        {/each}
      </select>
    </label>

    <label class="filter-field grow">
      검색
      <input
        type="text"
        aria-label="알람 검색"
        placeholder="코드 또는 메시지 검색..."
        bind:value={searchQuery}
      />
    </label>

    <button
      type="button"
      class:locked={scrollLocked}
      aria-pressed={scrollLocked}
      onclick={() => (scrollLocked = !scrollLocked)}
    >
      {scrollLocked ? '자동 스크롤 잠금됨' : '자동 스크롤 잠금'}
    </button>

    <button type="button" disabled={locked} onclick={() => !locked && alarms.injectBurst(10_000)}>
      +10,000건 부하 주입
    </button>

    <button type="button" onclick={() => !locked && alarms.clear()} disabled={locked || alarms.count === 0}>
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
              <span class="col-time">{formatTime(row.event.timestampMs)}</span>
              <span class="col-sev">
                <span class={`sev-badge ${row.event.severity}`}>
                  {severityLabel[row.event.severity]}
                </span>
              </span>
              <span class="col-dev" title={row.event.deviceName}>{row.event.deviceId}</span>
              <span class="col-code">{row.event.code}</span>
              <span class="col-msg" title={row.event.message}>{row.event.message}</span>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</section>

<style>
  .alarm-card {
    background: #1e293b;
    border: 1px solid #334155;
    border-radius: 10px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .header-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: 1.05rem;
    color: #93c5fd;
  }
  .stats {
    margin: 4px 0 0 0;
    font-size: 0.82rem;
    color: #94a3b8;
  }
  .dropped {
    color: #fde68a;
  }
  .summary-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .pill {
    padding: 3px 9px;
    border-radius: 999px;
    font-size: 0.78rem;
    font-weight: 700;
  }
  .pill.critical {
    background: #450a0a;
    color: #fecaca;
    border: 1px solid #ef4444;
  }
  .pill.warning {
    background: #422006;
    color: #fde68a;
    border: 1px solid #eab308;
  }
  .pill.recovery {
    background: #14532d;
    color: #bbf7d0;
    border: 1px solid #22c55e;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 8px;
  }
  .filter-field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 0.78rem;
    color: #94a3b8;
  }
  .filter-field.grow {
    flex: 1 1 180px;
  }
  .filter-field input,
  .filter-field select {
    padding: 5px 8px;
    font-size: 0.84rem;
  }
  button.locked {
    background: #92400e;
    border-color: #f59e0b;
    color: #fef3c7;
  }
  .table-head,
  .alarm-row {
    display: grid;
    grid-template-columns: 98px 66px 110px 140px minmax(0, 1fr);
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    box-sizing: border-box;
  }
  .table-head {
    background: #0f172a;
    border: 1px solid #334155;
    border-bottom: none;
    border-radius: 8px 8px 0 0;
    height: 32px;
    font-size: 0.78rem;
    font-weight: 700;
    color: #94a3b8;
  }
  .viewport {
    height: 320px;
    overflow-y: auto;
    overflow-x: hidden;
    background: #0b1220;
    border: 1px solid #334155;
    border-radius: 0 0 8px 8px;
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
    border-bottom: 1px solid #1e293b;
    font-size: 0.82rem;
    color: #e2e8f0;
  }
  .alarm-row.sev-critical {
    background: rgba(127, 29, 29, 0.22);
  }
  .alarm-row.sev-warning {
    background: rgba(113, 63, 18, 0.2);
  }
  .alarm-row.sev-recovery {
    background: rgba(20, 83, 45, 0.2);
  }
  .col-time,
  .col-code {
    font-family: Consolas, monospace;
    font-size: 0.78rem;
    color: #cbd5e1;
    white-space: nowrap;
  }
  .col-dev {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .col-msg {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: #e2e8f0;
  }
  .sev-badge {
    display: inline-block;
    padding: 2px 7px;
    border-radius: 999px;
    font-size: 0.72rem;
    font-weight: 700;
  }
  .sev-badge.critical {
    background: #7f1d1d;
    color: #fecaca;
  }
  .sev-badge.warning {
    background: #713f12;
    color: #fde68a;
  }
  .sev-badge.recovery {
    background: #14532d;
    color: #bbf7d0;
  }
  .sev-badge.info {
    background: #1e3a8a;
    color: #bfdbfe;
  }
  .empty {
    padding: 36px 16px;
    text-align: center;
    color: #64748b;
    font-size: 0.88rem;
  }
</style>
