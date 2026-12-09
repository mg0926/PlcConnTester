import { isTauri } from '@tauri-apps/api/core';

/**
 * 호스트 기능 격리 경계 (IHostBridge).
 * 일반 UI 컴포넌트는 Tauri API를 직접 import 하지 않고 반드시 이 브리지를 경유한다.
 */
export interface IHostBridge {
  readonly hostType: 'browser' | 'tauri';
  getApiBaseUrl(): string;
  getWsBaseUrl(): string;
  getDefaultConfigPath(): string;
}

// 설정 파일은 WebView나 브라우저가 아닌 공용 백엔드가 읽고 쓴다.
const backendConfigPath = () => 'configs/default_plc.json';

const browser: IHostBridge = {
  hostType: 'browser',
  getApiBaseUrl: () => '',
  getWsBaseUrl: () => {
    const proto = globalThis.location?.protocol === 'https:' ? 'wss:' : 'ws:';
    const host = globalThis.location?.host ?? '127.0.0.1:3001';
    return `${proto}//${host}`;
  },
  getDefaultConfigPath: backendConfigPath,
};

const desktop: IHostBridge = {
  hostType: 'tauri',
  getApiBaseUrl: () => 'http://127.0.0.1:3001',
  getWsBaseUrl: () => 'ws://127.0.0.1:3001',
  getDefaultConfigPath: backendConfigPath,
};

export const hostBridge = isTauri() ? desktop : browser;
