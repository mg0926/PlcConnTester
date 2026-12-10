import type { PollSnapshot } from './api';
import type { DeviceQuality } from './binaryProtocol';

export const WORLD_WIDTH = 960;
export const WORLD_HEIGHT = 420;

export interface CameraTransform {
  scale: number;
  panX: number;
  panY: number;
}

export interface NodeLayout {
  deviceId: string;
  x: number;
  y: number;
  radius: number;
  agvX: number;
  agvY: number;
  agvAngle: number;
}

export interface AgvMotionState {
  progress: number; // 0..1 along closed-loop track
  targetProgress: number;
  speed: number;
}

const QUALITY_COLORS: Record<DeviceQuality, { fill: string; stroke: string; label: string }> = {
  good: { fill: '#14532d', stroke: '#22c55e', label: '정상' },
  disconnected_stale: { fill: '#451a03', stroke: '#f59e0b', label: '단절·이전값' },
  device_error: { fill: '#450a0a', stroke: '#ef4444', label: '장비오류' },
  stopped: { fill: '#1e293b', stroke: '#64748b', label: '중지' },
  init: { fill: '#0c4a6e', stroke: '#38bdf8', label: '초기화' },
};

// Track geometry in world coordinates
const TRACK_LEFT = 150;
const TRACK_RIGHT = 810;
const TRACK_TOP = 115;
const TRACK_BOTTOM = 305;
const TRACK_W = TRACK_RIGHT - TRACK_LEFT;
const TRACK_H = TRACK_BOTTOM - TRACK_TOP;
const TRACK_PERIMETER = 2 * (TRACK_W + TRACK_H);

export function computeFitCamera(canvasW: number, canvasH: number): CameraTransform {
  const pad = 20;
  const availW = Math.max(100, canvasW - pad * 2);
  const availH = Math.max(100, canvasH - pad * 2);
  const scale = Math.min(availW / WORLD_WIDTH, availH / WORLD_HEIGHT);
  const panX = (canvasW - WORLD_WIDTH * scale) * 0.5;
  const panY = (canvasH - WORLD_HEIGHT * scale) * 0.5;
  return { scale, panX, panY };
}

export function screenToWorld(sx: number, sy: number, cam: CameraTransform): { x: number; y: number } {
  return {
    x: (sx - cam.panX) / cam.scale,
    y: (sy - cam.panY) / cam.scale,
  };
}

/**
 * 폐루프 AGV 트랙 위 진행률 t ∈ [0, 1)의 월드 좌표 및 진행 각도 계산.
 */
export function sampleTrackPoint(t: number): { x: number; y: number; angle: number } {
  const norm = ((t % 1) + 1) % 1;
  let dist = norm * TRACK_PERIMETER;

  if (dist < TRACK_W) {
    return { x: TRACK_LEFT + dist, y: TRACK_TOP, angle: 0 };
  }
  dist -= TRACK_W;
  if (dist < TRACK_H) {
    return { x: TRACK_RIGHT, y: TRACK_TOP + dist, angle: Math.PI / 2 };
  }
  dist -= TRACK_H;
  if (dist < TRACK_W) {
    return { x: TRACK_RIGHT - dist, y: TRACK_BOTTOM, angle: Math.PI };
  }
  dist -= TRACK_W;
  return { x: TRACK_LEFT, y: TRACK_BOTTOM - dist, angle: -Math.PI / 2 };
}

/**
 * 정적 배경 레이어를 오프스크린 캔버스에 1회 캐싱한다 (`OPS-VIEW`).
 * 줌/팬 또는 캔버스 크기 변경 시에만 호출된다.
 */
export function renderStaticBackground(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  dpr: number,
  cam: CameraTransform,
  showGrid: boolean,
): void {
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = '#12161c';
  ctx.fillRect(0, 0, width, height);

  ctx.translate(cam.panX, cam.panY);
  ctx.scale(cam.scale, cam.scale);

  // 공장 플로어 영역
  ctx.fillStyle = '#1b212b';
  ctx.strokeStyle = '#344054';
  ctx.lineWidth = 2;
  ctx.fillRect(16, 16, WORLD_WIDTH - 32, WORLD_HEIGHT - 32);
  ctx.strokeRect(16, 16, WORLD_WIDTH - 32, WORLD_HEIGHT - 32);

  // 그리드
  if (showGrid) {
    ctx.strokeStyle = 'rgba(52, 64, 84, 0.45)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let x = 40; x < WORLD_WIDTH - 20; x += 40) {
      ctx.moveTo(x, 16);
      ctx.lineTo(x, WORLD_HEIGHT - 16);
    }
    for (let y = 40; y < WORLD_HEIGHT - 20; y += 40) {
      ctx.moveTo(16, y);
      ctx.lineTo(WORLD_WIDTH - 16, y);
    }
    ctx.stroke();
  }

  // 중앙 제어 존 표식
  ctx.fillStyle = 'rgba(34, 42, 54, 0.72)';
  ctx.strokeStyle = '#344054';
  ctx.lineWidth = 1.5;
  ctx.fillRect(280, 165, 400, 90);
  ctx.strokeRect(280, 165, 400, 90);

  ctx.fillStyle = '#98a2b3';
  ctx.font = '600 13px "Segoe UI", sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText('AGV 폐루프 주행 라인 · 실시간 PLC 상태 매핑 뷰포트', WORLD_WIDTH / 2, 202);
  ctx.font = '11px Consolas, monospace';
  ctx.fillStyle = '#667085';
  ctx.fillText('드래그: 이동 · 휠: 확대/축소 · 노드 클릭: 레지스터 상세', WORLD_WIDTH / 2, 224);

  // AGV 주행 레일(외선/내선)
  ctx.strokeStyle = '#344054';
  ctx.lineWidth = 18;
  ctx.lineJoin = 'round';
  ctx.strokeRect(TRACK_LEFT, TRACK_TOP, TRACK_W, TRACK_H);

  ctx.strokeStyle = '#222a36';
  ctx.lineWidth = 12;
  ctx.strokeRect(TRACK_LEFT, TRACK_TOP, TRACK_W, TRACK_H);

  ctx.strokeStyle = '#38bdf8';
  ctx.globalAlpha = 0.35;
  ctx.lineWidth = 2;
  ctx.setLineDash([10, 10]);
  ctx.strokeRect(TRACK_LEFT, TRACK_TOP, TRACK_W, TRACK_H);
  ctx.setLineDash([]);
  ctx.globalAlpha = 1;

  // 방향 화살표 마커
  const arrows = [0.12, 0.37, 0.62, 0.87];
  ctx.fillStyle = '#475569';
  for (const t of arrows) {
    const pt = sampleTrackPoint(t);
    ctx.save();
    ctx.translate(pt.x, pt.y);
    ctx.rotate(pt.angle);
    ctx.beginPath();
    ctx.moveTo(8, 0);
    ctx.lineTo(-5, -5);
    ctx.lineTo(-5, 5);
    ctx.closePath();
    ctx.fill();
    ctx.restore();
  }

  ctx.restore();
}

/**
 * 장비 목록으로부터 스테이션 배치 좌표를 계산한다.
 */
function stationPosition(index: number, total: number): { x: number; y: number } {
  const slots = Math.max(total, 1);
  // 상단 절반, 하단 절반으로 균등 배치
  const topCount = Math.ceil(slots / 2);
  if (index < topCount) {
    const spacing = (TRACK_RIGHT - TRACK_LEFT) / (topCount + 1);
    return { x: TRACK_LEFT + spacing * (index + 1), y: 54 };
  }
  const bottomIdx = index - topCount;
  const bottomCount = Math.max(1, slots - topCount);
  const spacing = (TRACK_RIGHT - TRACK_LEFT) / (bottomCount + 1);
  return { x: TRACK_LEFT + spacing * (bottomIdx + 1), y: WORLD_HEIGHT - 54 };
}

/**
 * 동적 객체 레이어(설비 노드, AGV 차량, 상태 펄스)를 렌더링하고 히트 테스트용 레이아웃을 반환한다.
 */
export function renderDynamicScene(
  ctx: CanvasRenderingContext2D,
  bgCanvas: HTMLCanvasElement | null,
  width: number,
  height: number,
  dpr: number,
  cam: CameraTransform,
  devices: ReadonlyArray<PollSnapshot>,
  motionMap: Map<string, AgvMotionState>,
  selectedDeviceId: string | null,
  nowMs: number,
  dtSec: number,
  effectsEnabled: boolean,
): NodeLayout[] {
  ctx.save();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

  if (bgCanvas && bgCanvas.width > 0 && bgCanvas.height > 0) {
    ctx.drawImage(bgCanvas, 0, 0, width, height);
  } else {
    ctx.fillStyle = '#090f1d';
    ctx.fillRect(0, 0, width, height);
  }

  ctx.translate(cam.panX, cam.panY);
  ctx.scale(cam.scale, cam.scale);

  const layouts: NodeLayout[] = [];
  const pulse = 0.5 + 0.5 * Math.sin(nowMs * 0.006);

  if (devices.length === 0) {
    // 폴링 중인 장비가 없을 때 대기 스테이션 안내
    ctx.fillStyle = '#64748b';
    ctx.font = '13px "Segoe UI", sans-serif';
    ctx.textAlign = 'center';
    ctx.fillText(
      '폴링 장비를 시작하면 실시간 PLC 설비 노드와 AGV가 트랙에 매핑됩니다.',
      WORLD_WIDTH / 2,
      62,
    );
    ctx.restore();
    return layouts;
  }

  for (let i = 0; i < devices.length; i++) {
    const dev = devices[i];
    const quality: DeviceQuality = dev.quality ?? (dev.running ? 'init' : 'stopped');
    const style = QUALITY_COLORS[quality];
    const pos = stationPosition(i, devices.length);
    const isSelected = dev.id === selectedDeviceId;

    // AGV 트랙 진행률 업데이트 (레지스터 값 + 성공 횟수로 결정론적 매핑, 부드러운 보간)
    let motion = motionMap.get(dev.id);
    const baseOffset = (i / Math.max(1, devices.length)) % 1;
    if (!motion) {
      motion = { progress: baseOffset, targetProgress: baseOffset, speed: 0.06 };
      motionMap.set(dev.id, motion);
    }

    const reg0 = dev.last_values.length > 0 ? dev.last_values[0] : 0;
    if (quality === 'good' && dev.running) {
      // 레지스터 값 변화량 또는 주기적 주행으로 트랙 이동
      const regFactor = ((reg0 % 1000) / 1000) * 0.25;
      const cycleSpeed = 0.045 + ((dev.successes % 5) * 0.008);
      motion.progress = (motion.progress + cycleSpeed * Math.min(dtSec, 0.1) + regFactor * 0.001) % 1;
    } else if (quality === 'init' && dev.running) {
      motion.progress = (motion.progress + 0.015 * Math.min(dtSec, 0.1)) % 1;
    }

    const agvPt = sampleTrackPoint(motion.progress);

    // 스테이션 ↔ AGV 연결선
    ctx.save();
    ctx.strokeStyle = style.stroke;
    ctx.globalAlpha = isSelected ? 0.65 : 0.22;
    ctx.lineWidth = isSelected ? 2 : 1;
    if (quality === 'disconnected_stale' || quality === 'device_error') {
      ctx.setLineDash([4, 4]);
    }
    ctx.beginPath();
    ctx.moveTo(pos.x, pos.y);
    ctx.lineTo(agvPt.x, agvPt.y);
    ctx.stroke();
    ctx.restore();

    // 스테이션 노드 그리기
    const nodeW = 128;
    const nodeH = 44;
    const nx = pos.x - nodeW / 2;
    const ny = pos.y - nodeH / 2;

    if (effectsEnabled && (quality === 'device_error' || isSelected)) {
      ctx.save();
      ctx.strokeStyle = isSelected ? '#60a5fa' : style.stroke;
      ctx.globalAlpha = 0.25 + pulse * 0.45;
      ctx.lineWidth = 4;
      ctx.strokeRect(nx - 3, ny - 3, nodeW + 6, nodeH + 6);
      ctx.restore();
    }

    ctx.fillStyle = style.fill;
    ctx.strokeStyle = isSelected ? '#93c5fd' : style.stroke;
    ctx.lineWidth = isSelected ? 2.5 : 1.5;
    ctx.fillRect(nx, ny, nodeW, nodeH);
    ctx.strokeRect(nx, ny, nodeW, nodeH);

    // 노드 텍스트
    ctx.fillStyle = '#f8fafc';
    ctx.font = '700 12px "Segoe UI", sans-serif';
    ctx.textAlign = 'left';
    ctx.textBaseline = 'top';
    ctx.fillText(dev.id.slice(0, 14), nx + 8, ny + 6);

    ctx.fillStyle = style.stroke;
    ctx.font = '700 10px "Segoe UI", sans-serif';
    ctx.textAlign = 'right';
    ctx.fillText(style.label, nx + nodeW - 8, ny + 7);

    const r0Text = dev.last_values.length > 0 ? `R0=${dev.last_values[0]}` : '값 없음';
    ctx.fillStyle = '#cbd5e1';
    ctx.font = '11px Consolas, monospace';
    ctx.textAlign = 'left';
    ctx.fillText(`${r0Text} · ${dev.last?.elapsed_ms ?? 0}ms`, nx + 8, ny + 24);

    // AGV 차량 그리기
    ctx.save();
    ctx.translate(agvPt.x, agvPt.y);
    ctx.rotate(agvPt.angle);

    if (effectsEnabled && quality === 'good') {
      ctx.fillStyle = 'rgba(34, 197, 94, 0.2)';
      ctx.beginPath();
      ctx.arc(0, 0, 16 + pulse * 4, 0, Math.PI * 2);
      ctx.fill();
    }

    ctx.fillStyle = style.fill;
    ctx.strokeStyle = isSelected ? '#ffffff' : style.stroke;
    ctx.lineWidth = isSelected ? 2.5 : 2;
    ctx.fillRect(-16, -10, 32, 20);
    ctx.strokeRect(-16, -10, 32, 20);

    // 전방 헤드라이트 표시
    ctx.fillStyle = quality === 'good' ? '#4ade80' : style.stroke;
    ctx.fillRect(11, -6, 4, 12);

    ctx.restore();

    // AGV 라벨
    ctx.fillStyle = '#e2e8f0';
    ctx.font = '700 10px Consolas, monospace';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'bottom';
    ctx.fillText(`AGV-${i + 1}`, agvPt.x, agvPt.y - 14);

    layouts.push({
      deviceId: dev.id,
      x: pos.x,
      y: pos.y,
      radius: 36,
      agvX: agvPt.x,
      agvY: agvPt.y,
      agvAngle: agvPt.angle,
    });
  }

  ctx.restore();
  return layouts;
}

/**
 * 월드 좌표 (wx, wy)에서 가장 가까운 설비 노드 또는 AGV 차량을 찾는다.
 */
export function hitTestNode(
  layouts: ReadonlyArray<NodeLayout>,
  wx: number,
  wy: number,
): string | null {
  for (let i = layouts.length - 1; i >= 0; i--) {
    const n = layouts[i];
    // 스테이션 사각형 히트 테스트 (128x44)
    if (Math.abs(wx - n.x) <= 64 && Math.abs(wy - n.y) <= 22) {
      return n.deviceId;
    }
    // AGV 차량 원형 히트 테스트
    const dx = wx - n.agvX;
    const dy = wy - n.agvY;
    if (dx * dx + dy * dy <= 22 * 22) {
      return n.deviceId;
    }
  }
  return null;
}
