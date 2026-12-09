<script lang="ts">
  import type { TelemetryStreamStore } from './streamStore.svelte';
  import type { TierStore } from './tierStore.svelte';
  import {
    computeFitCamera,
    hitTestNode,
    renderDynamicScene,
    renderStaticBackground,
    screenToWorld,
    type AgvMotionState,
    type CameraTransform,
    type NodeLayout,
  } from './viewportRenderer';

  let { stream, tier }: { stream: TelemetryStreamStore; tier: TierStore } = $props();

  let containerEl = $state<HTMLDivElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let selectedDeviceId = $state<string | null>(null);
  let zoomPercent = $state(100);

  let selectedDevice = $derived(
    selectedDeviceId ? stream.devices.find(d => d.id === selectedDeviceId) ?? null : null,
  );

  // 렌더링 내부 상태 (RAF 루프에서 직접 사용, 불필요한 반응성 트리거 회피)
  let width = 800;
  let height = 340;
  let dpr = 1;
  let camera: CameraTransform = computeFitCamera(width, height);
  let bgCanvas: HTMLCanvasElement | null = null;
  let bgDirty = true;
  let layouts: NodeLayout[] = [];
  const motionMap = new Map<string, AgvMotionState>();

  let dragging = false;
  let dragMoved = false;
  let dragStartX = 0;
  let dragStartY = 0;
  let dragOriginPanX = 0;
  let dragOriginPanY = 0;

  function syncZoomPercent() {
    zoomPercent = Math.round(camera.scale * 100);
  }

  function resetView() {
    camera = computeFitCamera(width, height);
    bgDirty = true;
    syncZoomPercent();
  }

  function adjustZoom(factor: number, cx = width / 2, cy = height / 2) {
    const nextScale = Math.max(0.5, Math.min(3.0, camera.scale * factor));
    const ratio = nextScale / camera.scale;
    camera = {
      scale: nextScale,
      panX: cx - (cx - camera.panX) * ratio,
      panY: cy - (cy - camera.panY) * ratio,
    };
    bgDirty = true;
    syncZoomPercent();
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const cx = e.clientX - rect.left;
    const cy = e.clientY - rect.top;
    adjustZoom(e.deltaY < 0 ? 1.12 : 0.89, cx, cy);
  }

  function handlePointerDown(e: PointerEvent) {
    if (!canvasEl) return;
    dragging = true;
    dragMoved = false;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    dragOriginPanX = camera.panX;
    dragOriginPanY = camera.panY;
    canvasEl.setPointerCapture(e.pointerId);
  }

  function handlePointerMove(e: PointerEvent) {
    if (!dragging) return;
    const dx = e.clientX - dragStartX;
    const dy = e.clientY - dragStartY;
    if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
      dragMoved = true;
    }
    camera = {
      ...camera,
      panX: dragOriginPanX + dx,
      panY: dragOriginPanY + dy,
    };
    bgDirty = true;
  }

  function handlePointerUp(e: PointerEvent) {
    if (!canvasEl) return;
    if (dragging && canvasEl.hasPointerCapture(e.pointerId)) {
      canvasEl.releasePointerCapture(e.pointerId);
    }
    const wasClick = dragging && !dragMoved;
    dragging = false;

    if (wasClick) {
      const rect = canvasEl.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const world = screenToWorld(sx, sy, camera);
      const hit = hitTestNode(layouts, world.x, world.y);
      selectedDeviceId = hit;
    }
  }

  // ResizeObserver + 60fps Canvas 2D 렌더링 루프 (언마운트 시 완벽 정리, OPS-VIEW)
  $effect(() => {
    const container = containerEl;
    const canvas = canvasEl;
    if (!container || !canvas) return;

    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    bgCanvas = document.createElement('canvas');
    let bgCtx = bgCanvas.getContext('2d');
    let rafId = 0;
    let lastRenderMs = 0;
    let lastEffects = tier.profile.canvasEffects;

    const resize = (nextW: number, nextH: number) => {
      const w = Math.max(240, Math.floor(nextW));
      const h = Math.max(220, Math.floor(nextH));
      const nextDpr = Math.min(window.devicePixelRatio || 1, 2);
      const changed = w !== width || h !== height || nextDpr !== dpr;
      width = w;
      height = h;
      dpr = nextDpr;
      if (changed || canvas.width !== Math.floor(w * dpr)) {
        canvas.width = Math.floor(w * dpr);
        canvas.height = Math.floor(h * dpr);
        if (bgCanvas) {
          bgCanvas.width = canvas.width;
          bgCanvas.height = canvas.height;
          bgCtx = bgCanvas.getContext('2d');
        }
        camera = computeFitCamera(width, height);
        syncZoomPercent();
        bgDirty = true;
      }
    };

    resize(container.clientWidth || 800, container.clientHeight || 340);

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(entries => {
        for (const entry of entries) {
          resize(entry.contentRect.width, entry.contentRect.height);
        }
      });
      observer.observe(container);
    }

    const frame = (nowMs: number) => {
      rafId = requestAnimationFrame(frame);

      const profile = tier.profile;
      const minInterval = 1000 / profile.targetFps;
      if (lastRenderMs > 0 && nowMs - lastRenderMs < minInterval * 0.92) {
        return;
      }

      const dtSec = lastRenderMs > 0 ? (nowMs - lastRenderMs) / 1000 : 0.016;
      lastRenderMs = nowMs;

      if (profile.canvasEffects !== lastEffects) {
        lastEffects = profile.canvasEffects;
        bgDirty = true;
      }

      if (bgDirty && bgCtx) {
        renderStaticBackground(bgCtx, width, height, dpr, camera, profile.canvasEffects);
        bgDirty = false;
      }

      layouts = renderDynamicScene(
        ctx,
        bgCanvas,
        width,
        height,
        dpr,
        camera,
        stream.devices,
        motionMap,
        selectedDeviceId,
        nowMs,
        dtSec,
        profile.canvasEffects,
      );

      tier.reportFrame(nowMs);
    };

    rafId = requestAnimationFrame(frame);

    return () => {
      cancelAnimationFrame(rafId);
      observer?.disconnect();
      if (bgCanvas) {
        bgCanvas.width = 0;
        bgCanvas.height = 0;
        bgCanvas = null;
      }
    };
  });
</script>

<section class="viewport-card" aria-label="설비 및 AGV 상태 뷰포트">
  <div class="header-row">
    <div>
      <h2>Canvas 2D 설비 · AGV 상태 뷰포트</h2>
      <p class="subtitle">
        목표 {tier.profile.targetFps}fps · 실측 {tier.measuredFps}fps · 효과 {tier.profile.canvasEffects ? '활성' : '절전'}
        · 장비 {stream.devices.length}대 · 배율 {zoomPercent}%
      </p>
    </div>
    <div class="controls" role="group" aria-label="뷰포트 확대 축소 제어">
      <button type="button" onclick={() => adjustZoom(1.2)}>확대 (+)</button>
      <button type="button" onclick={() => adjustZoom(0.83)}>축소 (-)</button>
      <button type="button" onclick={resetView}>화면 맞춤</button>
    </div>
  </div>

  <div class="viewport-grid">
    <div class="canvas-wrap" data-allow-zoom="true" bind:this={containerEl}>
      <canvas
        bind:this={canvasEl}
        aria-label="AGV 설비 상태 캔버스"
        onwheel={handleWheel}
        onpointerdown={handlePointerDown}
        onpointermove={handlePointerMove}
        onpointerup={handlePointerUp}
        onpointercancel={handlePointerUp}
      ></canvas>
    </div>

    <aside class="inspector" aria-label="선택 장비 상세 레지스터">
      <h3>선택 노드 상세</h3>
      {#if selectedDevice}
        <div class="kv"><span>장비 ID</span><strong>{selectedDevice.id}</strong></div>
        <div class="kv"><span>프로토콜</span><span>{selectedDevice.protocol}</span></div>
        <div class="kv"><span>품질</span><strong>{selectedDevice.quality ?? 'init'}</strong></div>
        <div class="kv"><span>성공 / 실패</span><span>{selectedDevice.successes} / {selectedDevice.failures}</span></div>
        <div class="kv"><span>최근 지연</span><span>{selectedDevice.last?.elapsed_ms ?? 0} ms</span></div>
        <div class="kv">
          <span>마지막 성공</span>
          <span>
            {selectedDevice.last_success_ms
              ? new Date(selectedDevice.last_success_ms).toLocaleTimeString('ko-KR')
              : '-'}
          </span>
        </div>

        <div class="reg-header">실시간 레지스터 값 ({selectedDevice.last_values.length}개)</div>
        {#if selectedDevice.last_values.length > 0}
          <div class="reg-list">
            {#each Array.from(selectedDevice.last_values) as val, idx}
              <div class="reg-item">
                <span class="reg-idx">R{idx}</span>
                <span class="reg-dec">{val}</span>
                <span class="reg-hex">0x{val.toString(16).toUpperCase().padStart(4, '0')}</span>
              </div>
            {/each}
          </div>
        {:else}
          <p class="muted">수신된 레지스터 값이 없습니다.</p>
        {/if}
      {:else}
        <p class="muted">캔버스에서 설비 노드나 AGV 차량을 클릭하면 상세 레지스터 값을 표시합니다.</p>
        {#if stream.devices.length > 0}
          <div class="quick-select">
            <span class="muted">빠른 선택:</span>
            {#each stream.devices as dev (dev.id)}
              <button type="button" class="chip" onclick={() => (selectedDeviceId = dev.id)}>
                {dev.id}
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    </aside>
  </div>
</section>

<style>
  .viewport-card {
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
  h3 {
    margin: 0 0 8px 0;
    font-size: 0.92rem;
    color: #93c5fd;
  }
  .subtitle {
    margin: 4px 0 0 0;
    font-size: 0.82rem;
    color: #94a3b8;
  }
  .controls {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .viewport-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 260px;
    gap: 12px;
  }
  @media (max-width: 860px) {
    .viewport-grid {
      grid-template-columns: 1fr;
    }
  }
  .canvas-wrap {
    height: 340px;
    min-height: 240px;
    background: #090f1d;
    border: 1px solid #334155;
    border-radius: 8px;
    overflow: hidden;
    position: relative;
  }
  canvas {
    width: 100%;
    height: 100%;
    display: block;
    cursor: grab;
    touch-action: none;
  }
  canvas:active {
    cursor: grabbing;
  }
  .inspector {
    background: #0f172a;
    border: 1px solid #334155;
    border-radius: 8px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 0.82rem;
    max-height: 340px;
    overflow-y: auto;
  }
  .kv {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    border-bottom: 1px solid #1e293b;
    padding-bottom: 4px;
    color: #cbd5e1;
  }
  .kv span:first-child {
    color: #94a3b8;
  }
  .reg-header {
    margin-top: 6px;
    font-weight: 700;
    color: #93c5fd;
    font-size: 0.8rem;
  }
  .reg-list {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-family: Consolas, monospace;
    font-size: 0.78rem;
  }
  .reg-item {
    display: grid;
    grid-template-columns: 44px 1fr auto;
    gap: 6px;
    padding: 3px 6px;
    background: #1e293b;
    border-radius: 4px;
  }
  .reg-idx {
    color: #94a3b8;
  }
  .reg-dec {
    color: #f8fafc;
    font-weight: 600;
  }
  .reg-hex {
    color: #38bdf8;
  }
  .muted {
    color: #94a3b8;
    margin: 0;
    line-height: 1.45;
  }
  .quick-select {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 8px;
    align-items: center;
  }
  .chip {
    padding: 4px 8px;
    font-size: 0.76rem;
  }
</style>
