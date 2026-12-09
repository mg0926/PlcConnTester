// Windows integration test. Exercise the unmodified release WebView without enabling DevTools.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { access, mkdtemp, rm } from 'node:fs/promises';
import { createServer as httpServer } from 'node:http';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';

const root = fileURLToPath(new URL('../..', import.meta.url));
const exe = process.argv[2] ? resolve(process.argv[2]) :
  fileURLToPath(new URL('../../src-tauri/target/release/plc-conn-tester-desktop.exe', import.meta.url));
const backend = join(process.env.CARGO_TARGET_DIR || join(root, 'backend/target'),
  process.env.CARGO_BUILD_TARGET || '', 'debug/plc-conn-tester-backend.exe');
await access(exe);
await access(backend);

async function checkBrowser(page, url, catalog) {
  const problems = [];
  page.on('pageerror', e => problems.push(e.message));
  page.on('console', msg => {
    if (['error', 'warning'].includes(msg.type())) problems.push(msg.text());
  });
  await page.goto(url);
  await page.getByText(`PLC 카탈로그 ${catalog.length}개 항목 로드 완료 (호스트: browser)`).waitFor();
  const vendors = page.getByRole('combobox', { name: '제조사', exact: true });
  assert.equal(await vendors.locator('option').count(), catalog.length);
  await vendors.selectOption('LS ELECTRIC');
  const series = page.getByRole('combobox', { name: '시리즈', exact: true });
  const protocols = page.getByRole('combobox', { name: '인터페이스 / 프로토콜' });
  await series.selectOption('XGB + FEnet');
  await protocols.selectOption({ label: 'Ethernet / Modbus TCP (조건부)' });
  assert.equal(await page.getByRole('spinbutton', { name: '포트', exact: true }).inputValue(), '502');
  await series.selectOption('XGB + Cnet');
  assert.equal(await page.getByRole('button', { name: '1회 읽기 실행' }).isDisabled(), true);
  assert.equal(await protocols.getByText('Modbus TCP', { exact: false }).count(), 0);
  assert.deepEqual(problems, []);
}

const listener = createServer();
await new Promise((ok, fail) => listener.once('error', fail).listen(0, '127.0.0.1', ok));
const bind = `127.0.0.1:${listener.address().port}`;
const api = `http://${bind}`;
await new Promise(ok => listener.close(ok));
const profile = await mkdtemp(join(tmpdir(), 'plc-webview2-'));
let edge, desktop, core;
// Observe only the catalog GET from our release window; relay it to the real Rust API.
// This also verifies that the installed WebView did not use the browser's relative URL.
let desktopCatalog;
const relay = httpServer(async (req, res) => {
  if (req.method !== 'GET' || req.url !== '/api/catalog' ||
      req.headers.origin !== 'http://tauri.localhost') {
    res.writeHead(404).end();
    return;
  }
  try {
    const upstream = await fetch(`${api}/api/catalog`, { headers: { Origin: req.headers.origin } });
    const body = await upstream.text();
    const origin = upstream.headers.get('access-control-allow-origin');
    res.writeHead(upstream.status, {
      'Content-Type': 'application/json',
      'Access-Control-Allow-Origin': origin ?? '',
    }).end(body, () => {
      if (upstream.ok && (origin === '*' || origin === req.headers.origin)) desktopCatalog = JSON.parse(body);
    });
  } catch {
    res.writeHead(502).end();
  }
});
try {
  await new Promise((ok, fail) => relay.once('error', fail).listen(3001, '127.0.0.1', ok));
  core = spawn(backend, [], { cwd: root, env: { ...process.env, PLC_TESTER_BIND: bind }, stdio: 'inherit' });
  let catalog;
  for (let i = 0; i < 100 && !catalog && core.exitCode === null; i++) {
    catalog = await fetch(`${api}/api/catalog`).then(r => r.json()).catch(() => undefined);
    if (!catalog) await delay(100);
  }
  assert.ok(catalog, 'Rust 백엔드 기동 실패');
  edge = await chromium.launch({ channel: 'msedge' });
  await checkBrowser(await edge.newPage(), api, catalog);
  desktop = spawn(exe, [], { env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile }, stdio: 'inherit' });
  const deadline = Date.now() + 30000;
  while (!desktopCatalog && Date.now() < deadline && desktop.exitCode === null) {
    await delay(200);
  }
  assert.ok(desktopCatalog, '릴리스 WebView2의 내장 SPA에서 REST 카탈로그 요청이 오지 않았습니다.');
  assert.deepEqual(desktopCatalog, catalog);
  console.log(`Edge 렌더링·콘솔 정상 / 릴리스 Tauri 출처에서 동일한 Rust 카탈로그 ${catalog.length}개 항목 수신`);
} finally {
  desktop?.kill();
  core?.kill();
  relay.close();
  await edge?.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 15, retryDelay: 200 });
}
