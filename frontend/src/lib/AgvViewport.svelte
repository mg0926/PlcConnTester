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
    selectedDeviceId ? stream.devices.find((d) => d.id === selectedDeviceId) ?? null : null,
  );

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
      const h = Math.max(180, Math.floor(nextH));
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
      observer = new ResizeObserver((entries) => {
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

<section class="viewport-panel" aria-label="설비 및 AGV 상태 뷰포트">
  <div class="panel-header">
    <div class="title-wrap">
      <h2>설비 · AGV 실시간 뷰포트</h2>
      <span class="subtitle mono">
        {tier.profile.targetFps}fps / 실측 {tier.measuredFps}fps · 장비 {stream.devices.length}대 · {zoomPercent}%
      </span>
    </div>
    <div class="controls" role="group" aria-label="뷰포트 확대 축소 제어">
      <button type="button" class="tool-btn" onclick={() => adjustZoom(1.2)}>확대 (+)</button>
      <button type="button" class="tool-btn" onclick={() => adjustZoom(0.83)}>축소 (-)</button>
      <button type="button" class="tool-btn" onclick={resetView}>화면 맞춤</button>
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
      <div class="inspector-head">
        <h3>선택 노드 상세</h3>
        {#if selectedDevice}
          <button type="button" class="clear-btn" onclick={() => (selectedDeviceId = null)}>해제</button>
        {/if}
      </div>

      {#if selectedDevice}
        <div class="kv"><span>장비 ID</span><strong class="mono">{selectedDevice.id}</strong></div>
        <div class="kv"><span>프로토콜</span><span>{selectedDevice.protocol}</span></div>
        <div class="kv"><span>품질</span><strong class={`q-text ${selectedDevice.quality ?? 'init'}`}>{selectedDevice.quality ?? 'init'}</strong></div>
        <div class="kv"><span>성공 / 실패</span><span class="mono">{selectedDevice.successes} / {selectedDevice.failures}</span></div>
        <div class="kv"><span>최근 지연</span><span class="mono">{selectedDevice.last?.elapsed_ms ?? 0} ms</span></div>
        <div class="kv">
          <span>마지막 성공</span>
          <span class="mono">
            {selectedDevice.last_success_ms
              ? new Date(selectedDevice.last_success_ms).toLocaleTimeString('ko-KR')
              : '-'}
          </span>
        </div>

        <div class="reg-header mono">실시간 레지스터 ({selectedDevice.last_values.length})</div>
        {#if selectedDevice.last_values.length > 0}
          <div class="reg-list mono">
            {#each Array.from(selectedDevice.last_values) as val, idx (idx)}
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
        <p class="muted">캔버스에서 설비 노드 또는 AGV를 클릭해 상세 레지스터를 확인하세요.</p>
        {#if stream.devices.length > 0}
          <div class="quick-select">
            <span class="muted">장비 바로 선택</span>
            <div class="chip-grid">
              {#each stream.devices as dev (dev.id)}
                <button type="button" class="chip mono" onclick={() => (selectedDeviceId = dev.id)}>
                  {dev.id}
                </button>
              {/each}
            </div>
          </div>
        {/if}
      {/if}
    </aside>
  </div>
</section>

<style>
  .viewport-panel {
    flex: 1;
    min-height: 0;
    background: var(--bg-panel);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .panel-header {
    flex-shrink: 0;
    background: var(--bg-header);
    border-bottom: 1px solid var(--border-color);
    padding: 6px 10px;
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .title-wrap {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 0.9rem;
    color: var(--text-primary);
  }
  .subtitle {
    font-size: 0.76rem;
    color: var(--text-secondary);
  }
  .controls {
    display: flex;
    gap: 4px;
  }
  .tool-btn {
    min-height: 28px;
    padding: 3px 9px;
    font-size: 0.76rem;
  }
  .viewport-grid {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 280px;
    overflow: hidden;
  }
  .canvas-wrap {
    min-width: 0;
    min-height: 0;
    height: 100%;
    background: var(--bg-chassis);
    position: relative;
    overflow: hidden;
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
    min-height: 0;
    background: var(--bg-subtle);
    border-left: 1px solid var(--border-color);
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 0.8rem;
    overflow-y: auto;
  }
  .inspector-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--border-color);
  }
  h3 {
    margin: 0;
    font-size: 0.84rem;
    color: var(--sig-cyan);
  }
  .clear-btn {
    min-height: 24px;
    padding: 2px 7px;
    font-size: 0.72rem;
  }
  .kv {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    border-bottom: 1px solid rgba(52, 64, 84, 0.5);
    padding-bottom: 4px;
    color: var(--text-primary);
  }
  .kv span:first-child {
    color: var(--text-secondary);
  }
  .q-text.good {
    color: var(--sig-green);
  }
  .q-text.disconnected_stale {
    color: var(--sig-amber);
  }
  .q-text.device_error {
    color: var(--sig-red);
  }
  .reg-header {
    margin-top: 4px;
    font-weight: 700;
    color: var(--sig-cyan);
    font-size: 0.76rem;
  }
  .reg-list {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 0.76rem;
  }
  .reg-item {
    display: grid;
    grid-template-columns: 42px 1fr auto;
    gap: 6px;
    padding: 4px 6px;
    background: var(--bg-input);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
  }
  .reg-idx {
    color: var(--text-muted);
  }
  .reg-dec {
    color: var(--text-primary);
    font-weight: 700;
  }
  .reg-hex {
    color: var(--sig-cyan);
  }
  .muted {
    color: var(--text-secondary);
    margin: 0;
    font-size: 0.78rem;
    line-height: 1.4;
  }
  .quick-select {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 6px;
  }
  .chip-grid {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .chip {
    min-height: 28px;
    padding: 3px 8px;
    font-size: 0.76rem;
  }
</style>
