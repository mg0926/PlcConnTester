/**
 * OPS-HOST 운영 모드 제한 가드.
 * - Tauri 데스크톱 호스트 또는 터치 잠금 활성화 시 우클릭 메뉴, 브라우저 줌,
 *   일반 텍스트 드래그 선택, 개발자 도구 단축키를 차단한다.
 * - AGV Canvas 2D 뷰포트(`[data-allow-zoom="true"]`)의 휠 줌과
 *   `<input>`/`<textarea>`/`<select>` 편집은 예외로 정상 허용한다.
 */

export interface OpsGuardOptions {
  hostType: 'browser' | 'tauri';
  isLocked: () => boolean;
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
}

function isInsideAllowedZoomArea(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return target.closest('[data-allow-zoom="true"]') !== null;
}

export function installOpsGuard(options: OpsGuardOptions): () => void {
  const isActive = () => options.hostType === 'tauri' || options.isLocked();

  const onContextMenu = (e: MouseEvent) => {
    if (!isActive() || isEditableTarget(e.target)) return;
    e.preventDefault();
  };

  const onWheel = (e: WheelEvent) => {
    if (!isActive()) return;
    if ((e.ctrlKey || e.metaKey) && !isInsideAllowedZoomArea(e.target)) {
      e.preventDefault();
    }
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (!isActive()) return;
    const key = e.key.toLowerCase();
    const ctrlOrMeta = e.ctrlKey || e.metaKey;

    // 브라우저 줌 단축키 차단 (Ctrl/Cmd + +, -, =, 0)
    if (ctrlOrMeta && (key === '+' || key === '-' || key === '=' || key === '0')) {
      e.preventDefault();
      return;
    }

    // 개발자 도구 / 소스 보기 단축키 차단 (F12, Ctrl+Shift+I/J/C, Ctrl+U)
    if (
      e.key === 'F12' ||
      (ctrlOrMeta && e.shiftKey && (key === 'i' || key === 'j' || key === 'c')) ||
      (ctrlOrMeta && key === 'u')
    ) {
      e.preventDefault();
      return;
    }

    // Tauri 운영 호스트에서 강제 새로고침 단축키 차단 (F5, Ctrl+R)
    if (options.hostType === 'tauri' && (e.key === 'F5' || (ctrlOrMeta && key === 'r'))) {
      e.preventDefault();
    }
  };

  window.addEventListener('contextmenu', onContextMenu);
  window.addEventListener('wheel', onWheel, { passive: false });
  window.addEventListener('keydown', onKeyDown);

  return () => {
    window.removeEventListener('contextmenu', onContextMenu);
    window.removeEventListener('wheel', onWheel);
    window.removeEventListener('keydown', onKeyDown);
    document.documentElement.classList.remove('ops-restricted');
  };
}
