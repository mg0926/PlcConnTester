// Windows integration test. Exercise the unmodified release WebView without enabling DevTools.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { access, copyFile, mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer as httpServer } from 'node:http';
import { connect as tcpConnect, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import { checkPolling } from './smoke-polling.mjs';

const root = fileURLToPath(new URL('../..', import.meta.url));
const browserOnly = process.argv.includes('--browser-only');
const exe = process.argv[2] && !browserOnly ? resolve(process.argv[2]) :
  fileURLToPath(new URL('../../src-tauri/target/release/plc-conn-tester-desktop.exe', import.meta.url));
const backend = join(process.env.CARGO_TARGET_DIR || join(root, 'backend/target'),
  process.env.CARGO_BUILD_TARGET || '', 'debug/plc-conn-tester-backend.exe');
if (!browserOnly) await access(exe);
await access(backend);

async function checkBrowser(page, url, catalog, directory) {
  const problems = [];
  const expectedHttpErrors = [];
  page.on('pageerror', e => problems.push(e.message));
  page.on('console', msg => {
    if (['error', 'warning'].includes(msg.type())) {
      problems.push({ url: msg.location().url, text: msg.text() });
    }
  });
  await page.goto(url);
  await page.getByText(`PLC 카탈로그 ${catalog.length}개 항목 로드 완료 (호스트: browser)`).waitFor();

  // OPS-HOST: 정적 SPA 및 REST API 응답에 구버전 캐시 차단 헤더 확인
  for (const endpoint of ['/', '/api/health', '/api/catalog', '/api/poll']) {
    const res = await fetch(`${url}${endpoint}`, { cache: 'no-store' });
    assert.equal(res.status, 200, `${endpoint} status`);
    assert.equal(
      res.headers.get('cache-control'),
      'no-store, no-cache, must-revalidate',
      `${endpoint} Cache-Control`,
    );
    assert.equal(res.headers.get('pragma'), 'no-cache', `${endpoint} Pragma`);
    assert.equal(res.headers.get('expires'), '0', `${endpoint} Expires`);
  }

  const nav = page.getByRole('navigation', { name: '주요 화면 탭' });
  const switchTab = async label => {
    await nav.getByRole('button', { name: new RegExp(label) }).click();
  };
  await switchTab('연결 테스트');

  const active = page.locator('section[aria-label="활성 설정"]');
  const original = await active.textContent();
  const dialog = page.getByRole('dialog', { name: 'PLC 연결 설정' });
  const button = name => dialog.getByRole('button', { name, exact: true });
  const field = (role, name) => dialog.getByRole(role, { name, exact: true });
  const select = name => field('combobox', name);
  const name = field('textbox', '프로필 이름');
  const path = field('textbox', '백엔드 파일 경로 (JSON / TOML)');
  const port = field('spinbutton', 'TCP 포트');
  const open = async (expandAdvanced = true) => {
    await page.getByRole('button', { name: '설정 열기' }).click();
    await dialog.waitFor();
    if (expandAdvanced) {
      const advanced = dialog.locator('details.advanced-section');
      if (!(await advanced.evaluate(el => el.open))) {
        await advanced.locator('summary').click();
      }
    }
  };
  const closed = () => page.locator('dialog').waitFor({ state: 'detached' });
  async function submit(action, endpoint, success = true) {
    const [response] = await Promise.all([
      page.waitForResponse(r => r.url() === `${url}/api/config/${endpoint}` && r.request().method() === 'POST'),
      button(action).click(),
    ]);
    assert.equal(response.ok(), success, `${action}: ${response.status()}`);
    const body = await response.json();
    if (!success) {
      assert.ok(response.status() >= 400 && response.status() < 500 && body.error);
      expectedHttpErrors.push({ url: response.url(), status: response.status() });
      await dialog.getByText(body.error, { exact: true }).waitFor();
    } else if (action === '적용') {
      await closed();
    } else {
      await dialog.getByRole('status').waitFor();
    }
    return body;
  }

  await open();
  await name.fill('폐기할 초안');
  await button('새로 만들기').click();
  const initial = await submit('검증', 'validate');
  assert.equal(initial.schema_version, 2);
  assert.equal(initial.poll_interval_ms, 100);
  assert.equal(initial.seed, 1);
  assert.ok(!('cpu_or_module' in initial));
  assert.ok(initial.vendor.startsWith('Simulator'));
  const simulator = catalog.find(v => v.vendor === initial.vendor).series_list.find(s => s.series === initial.series)
    .cpus.find(c => c.cpu === initial.cpu).modules.find(m => m.module === initial.module);
  assert.equal(initial.port, simulator.candidates.find(c => c.protocol === 'Modbus TCP').default_port);

  // Both formats are written and reopened by the Rust process, not the browser.
  for (const [ext, count] of [['json', 3], ['toml', 4]]) {
    const file = join(directory, `roundtrip.${ext}`);
    await name.fill(`${ext} 왕복 프로필`);
    await field('spinbutton', '개수').fill(String(count));
    await field('spinbutton', '폴링 주기 (ms)').fill(ext === 'json' ? '10' : '60000');
    await field('spinbutton', '시뮬레이터 시드').fill(ext === 'json' ? '0' : '4294967295');
    await path.fill(file);
    const wanted = await submit('검증', 'validate');
    assert.equal(wanted.count, count);
    assert.equal(wanted.poll_interval_ms, ext === 'json' ? 10 : 60000);
    assert.equal(wanted.seed, ext === 'json' ? 0 : 4294967295);
    await submit('저장', 'save');
    const bytes = await readFile(file, 'utf8');
    if (ext === 'json') assert.deepEqual(JSON.parse(bytes), wanted);
    else assert.match(bytes, /schema_version\s*=\s*2/);
    await name.fill('저장되지 않은 변경');
    assert.deepEqual((await submit('파일 열기', 'load')).config, wanted);
    assert.equal(await name.inputValue(), wanted.name);
    assert.equal(await field('spinbutton', '시뮬레이터 시드').inputValue(), String(wanted.seed));
    assert.equal(await field('spinbutton', '폴링 주기 (ms)').inputValue(), String(wanted.poll_interval_ms));
    assert.equal(await active.textContent(), original, '저장·검증·열기가 활성 설정을 바꾸면 안 됩니다.');
  }

  // Copy the original on-disk v1 shape; saving it through v2 first would not test migration on load.
  const legacy = join(directory, 'legacy.json');
  await copyFile(new URL('./fixtures/simulator-v1.json', import.meta.url), legacy);
  await path.fill(legacy);
  const migrated = (await submit('파일 열기', 'load')).config;
  assert.equal(migrated.schema_version, 2);
  assert.equal(migrated.poll_interval_ms, 100);
  assert.equal(migrated.seed, 1);
  assert.equal(migrated.cpu, initial.cpu);
  assert.equal(migrated.module, initial.module);
  assert.equal(await name.inputValue(), '이전 시뮬레이터 프로필');
  assert.equal(await field('spinbutton', '시작 주소').inputValue(), '2');
  assert.deepEqual(await submit('적용', 'validate'), migrated);
  assert.ok((await active.textContent()).includes(migrated.name));

  await open();
  const beforeInvalid = await active.textContent();
  await name.fill('적용되면 안 되는 프로필');
  await port.fill('65536');
  await submit('적용', 'validate', false); // native integer overflow, not a local browser validation message
  assert.equal(await port.inputValue(), '65536');
  assert.equal(await active.textContent(), beforeInvalid);
  await button('취소').click();
  await closed();
  await open();
  assert.equal(await name.inputValue(), migrated.name);
  assert.equal(await port.inputValue(), String(migrated.port));
  await field('spinbutton', '폴링 주기 (ms)').fill('9');
  await submit('적용', 'validate', false);
  await field('spinbutton', '폴링 주기 (ms)').fill('100');
  await field('spinbutton', '시뮬레이터 시드').fill('4294967296');
  await submit('적용', 'validate', false);
  await field('spinbutton', '시뮬레이터 시드').fill('1');

  const vendors = select('제조사'), series = select('시리즈'), cpu = select('CPU');
  const module = select('모듈 / 포트'), protocols = select('프로토콜');
  assert.equal(await vendors.locator('option').count(), catalog.length);
  await vendors.selectOption('LS ELECTRIC');
  await series.selectOption('XGB + FEnet');
  assert.equal(await cpu.inputValue(), 'XGB');
  assert.equal(await module.inputValue(), 'FEnet');
  await protocols.selectOption({ label: 'Ethernet / Modbus TCP' });
  assert.equal(await port.inputValue(), '502');
  await dialog.getByText('조건부', { exact: true }).waitFor();
  await dialog.getByText('장착 모듈 서비스 설정 확인', { exact: true }).waitFor();
  await protocols.selectOption({ label: 'Ethernet / XGT 전용 TCP' });
  assert.equal(await port.inputValue(), '', '기본값이 없는 후보에 이전 포트가 남으면 안 됩니다.');
  await series.selectOption('XGB + Cnet');
  assert.equal(await module.inputValue(), 'Cnet');
  assert.ok(!(await protocols.locator('option').allTextContents()).some(t => t.includes('Modbus TCP')));

  // A CPU with both Ethernet and serial modules: switching only the module must narrow the candidates.
  await vendors.selectOption('Siemens');
  const siemens = catalog.find(v => v.vendor === 'Siemens').series_list.find(s => s.cpus.some(c => c.cpu === 'S7-1500'));
  await series.selectOption(siemens.series);
  await cpu.selectOption('S7-1500');
  const serial = siemens.cpus.find(c => c.cpu === 'S7-1500').modules.find(m => m.candidates.some(c => c.protocol === 'Modbus RTU'));
  await module.selectOption(serial.module);
  assert.deepEqual(await protocols.locator('option').allTextContents(), serial.candidates.map(c => `${c.interface} / ${c.protocol}`));
  await protocols.selectOption({ label: 'Serial / Modbus RTU' });
  assert.equal(await port.count(), 0);
  assert.equal(await field('textbox', '호스트 IP').count(), 0);
  assert.equal(await field('textbox', '시리얼 포트').inputValue(), 'COM1');
  assert.equal(await field('spinbutton', 'Baudrate').inputValue(), '9600');
  await field('textbox', '시리얼 포트').fill('com7');
  await field('spinbutton', 'Baudrate').fill('19200');
  const normalized = await submit('적용', 'validate');
  assert.equal(normalized.serial_port, 'COM7');
  assert.equal(normalized.baudrate, 19200);
  await active.getByText('시험 드라이버 없음', { exact: true }).waitFor();
  assert.ok((await active.textContent()).includes('COM7 / 19200'));
  assert.equal(await active.getByRole('button', { name: '1회 읽기 실행' }).count(), 0);
  assert.equal(await active.getByRole('button', { name: /레지스터 쓰기/ }).count(), 0);
  await checkPolling({ page, url, catalog, directory, active, dialog, open, submit, field, select, switchTab, expectedHttpErrors });
  // Chromium may log deliberately failed HTTP responses. Match each tested URL/status only;
  // runtime errors, warnings, and other failed resources still fail the test.
  for (const { url: failed, status } of expectedHttpErrors) {
    const i = problems.findIndex(p => p.url === failed && p.text?.includes(`Failed to load resource: the server responded with a status of ${status}`));
    if (i !== -1) problems.splice(i, 1);
  }
  assert.deepEqual(problems, []);
}

const listener = createServer();
await new Promise((ok, fail) => listener.once('error', fail).listen(0, '127.0.0.1', ok));
const backendPort = listener.address().port;
const bind = `127.0.0.1:${backendPort}`;
const api = `http://${bind}`;
await new Promise(ok => listener.close(ok));
const profile = await mkdtemp(join(tmpdir(), 'plc-webview2-'));
let edge, desktop, core;
// Relay the release window's read-only startup requests and binary WebSocket stream to the real Rust API.
// This also verifies that the installed WebView did not use the browser's relative URL.
let desktopCatalog, desktopPoll, desktopLease, desktopWsConnected = false;
const relaySockets = new Set();
const relay = httpServer(async (req, res) => {
  const isHealth = req.method === 'GET' && req.url === '/api/health';
  const isTauriApi =
    req.method === 'GET' &&
    ['/api/catalog', '/api/poll', '/api/lease'].includes(req.url) &&
    req.headers.origin === 'http://tauri.localhost';
  if (!isHealth && !isTauriApi) {
    res.writeHead(404).end();
    return;
  }
  try {
    const upstream = await fetch(`${api}${req.url}`, {
      headers: req.headers.origin ? { Origin: req.headers.origin } : {},
    });
    const body = await upstream.text();
    const origin = upstream.headers.get('access-control-allow-origin');
    const cacheControl = upstream.headers.get('cache-control') ?? 'no-store, no-cache, must-revalidate';
    res.writeHead(upstream.status, {
      'Content-Type': 'application/json',
      'Cache-Control': cacheControl,
      'Access-Control-Allow-Origin': origin ?? '*',
    }).end(body, () => {
      if (isTauriApi && upstream.ok && (origin === '*' || origin === req.headers.origin)) {
        if (req.url === '/api/catalog') desktopCatalog = JSON.parse(body);
        else if (req.url === '/api/poll') desktopPoll = JSON.parse(body);
        else if (req.url === '/api/lease') desktopLease = JSON.parse(body);
      }
    });
  } catch {
    res.writeHead(502).end();
  }
});
relay.on('upgrade', (req, clientSocket, head) => {
  if (!req.url?.startsWith('/api/ws/stream') || req.headers.origin !== 'http://tauri.localhost') {
    clientSocket.destroy();
    return;
  }
  relaySockets.add(clientSocket);
  const upstream = tcpConnect(backendPort, '127.0.0.1', () => {
    desktopWsConnected = true;
    const rawHeaders = Object.entries(req.headers).map(([k, v]) => `${k}: ${v}`).join('\r\n');
    upstream.write(`${req.method} ${req.url} HTTP/1.1\r\n${rawHeaders}\r\n\r\n`);
    if (head?.length) upstream.write(head);
    upstream.pipe(clientSocket);
    clientSocket.pipe(upstream);
  });
  relaySockets.add(upstream);
  const cleanup = () => {
    relaySockets.delete(clientSocket);
    relaySockets.delete(upstream);
    clientSocket.destroy();
    upstream.destroy();
  };
  upstream.on('error', cleanup);
  clientSocket.on('error', cleanup);
  upstream.on('close', cleanup);
  clientSocket.on('close', cleanup);
});

try {
  if (!browserOnly) await new Promise((ok, fail) => relay.once('error', fail).listen(3001, '127.0.0.1', ok));
  const testBackend = join(profile, 'plc-conn-tester-backend.exe');
  await copyFile(backend, testBackend); // Do not hold Cargo's executable locked during the Windows test.
  core = spawn(testBackend, [], { cwd: root, env: { ...process.env, PLC_TESTER_BIND: bind }, stdio: 'inherit' });
  let catalog;
  for (let i = 0; i < 100 && !catalog && core.exitCode === null; i++) {
    catalog = await fetch(`${api}/api/catalog`).then(r => r.json()).catch(() => undefined);
    if (!catalog) await delay(100);
  }
  assert.ok(catalog, 'Rust 백엔드 기동 실패');
  edge = await chromium.launch({ channel: 'msedge' });
  await checkBrowser(await edge.newPage(), api, catalog, await mkdtemp(join(profile, 'settings-')));
  if (!browserOnly) {
    desktop = spawn(exe, [], { env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile }, stdio: 'inherit' });
    const deadline = Date.now() + 30000;
    while ((!desktopCatalog || !desktopPoll || !desktopLease || !desktopWsConnected) && Date.now() < deadline && desktop.exitCode === null) {
      await delay(200);
    }
    assert.ok(desktopCatalog, '릴리스 WebView2의 내장 SPA에서 REST 카탈로그 요청이 오지 않았습니다.');
    assert.deepEqual(desktopCatalog, catalog);
    assert.ok(desktopLease, '릴리스 WebView2에서 제어권(Lease) 상태 조회 요청이 오지 않았습니다.');
    assert.ok(desktopWsConnected, '릴리스 WebView2에서 바이너리 WebSocket 스트림 연결이 오지 않았습니다.');
    assert.ok(desktopPoll?.some(device => device.id === 'mc-B' && device.phase === 'stopped'),
      '릴리스 WebView2가 브라우저에서 제어한 장비의 중앙 상태를 수신해야 합니다.');
    assert.deepEqual(desktopPoll, await (await fetch(`${api}/api/poll`)).json());

    // 1단계: 외부 서비스/릴레이 종료 후 포트 3001 해제 -> 사이드카 자동 기동·상태 확인·정상 종료 검증
    desktop.kill();
    await delay(400);
    for (const s of relaySockets) s.destroy();
    relaySockets.clear();
    await new Promise(ok => relay.close(ok));

    const sidecarDir = await mkdtemp(join(profile, 'msi-layout-'));
    const stagedDesktop = join(sidecarDir, 'plc-conn-tester-desktop.exe');
    const stagedSidecar = join(sidecarDir, 'plc-conn-tester-backend.exe');
    await copyFile(exe, stagedDesktop);
    await copyFile(backend, stagedSidecar);

    const sidecarProfile = await mkdtemp(join(profile, 'webview2-sidecar-'));
    desktop = spawn(stagedDesktop, [], {
      cwd: sidecarDir,
      env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: sidecarProfile },
      stdio: 'inherit',
    });

    let sidecarHealth;
    const sidecarDeadline = Date.now() + 15000;
    while (!sidecarHealth && Date.now() < sidecarDeadline && desktop.exitCode === null) {
      const res = await fetch('http://127.0.0.1:3001/api/health', { cache: 'no-store' }).catch(() => null);
      if (res && res.ok) {
        assert.equal(res.headers.get('cache-control'), 'no-store, no-cache, must-revalidate');
        sidecarHealth = await res.json();
      } else {
        await delay(150);
      }
    }
    assert.equal(sidecarHealth?.service, 'plc-conn-tester-backend', 'Tauri 앱이 번들된 백엔드 사이드카를 자동 기동해야 합니다.');

    // 메인 창을 정상 닫아(WM_CLOSE) RunEvent::Exit -> 사이드카 자동 종료까지 확인
    try {
      execFileSync('powershell', [
        '-NoProfile',
        '-Command',
        `$p = Get-Process -Id ${desktop.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
      ]);
    } catch { /* fallback to kill in finally */ }

    const stopDeadline = Date.now() + 10000;
    let sidecarStopped = false;
    while (Date.now() < stopDeadline) {
      const alive = await fetch('http://127.0.0.1:3001/api/health', { cache: 'no-store' })
        .then(r => r.ok)
        .catch(() => false);
      if (!alive && desktop.exitCode !== null) {
        sidecarStopped = true;
        break;
      }
      await delay(200);
    }
    assert.ok(sidecarStopped, 'Tauri 데스크톱 창 종료 시 자체 기동한 백엔드 사이드카도 함께 종료되어야 합니다.');
  }
  console.log(`Edge 설정·스트림·제어권·터치잠금·캐시차단 통합 정상${browserOnly ? '' : ` / 릴리스 Tauri 외부감지·사이드카 자동기동/종료 및 카탈로그 ${catalog.length}개 확인`}`);
} finally {
  desktop?.kill();
  core?.kill();
  for (const s of relaySockets) s.destroy();
  if (relay.listening) relay.close();
  await edge?.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 15, retryDelay: 200 });
}
