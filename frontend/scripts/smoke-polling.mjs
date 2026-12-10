import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join } from 'node:path';

// The loopback peer echoes a single Modbus FC06 write or returns a two-word 3E fixture.
// The simulator can keep succeeding while this peer reports a PLC error or stops replying.
async function fixtureStation() {
  let mode = 'values';
  const sockets = new Set();
  const server = createServer(socket => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    socket.on('error', () => socket.destroy());
    let bytes = 0;
    socket.on('data', chunk => {
      if (mode === 'echo-write') { socket.write(chunk); return; }
      bytes += chunk.length;
      while (bytes >= 21) {
        bytes -= 21;
        if (mode === 'values') socket.write(Buffer.from('d00000ffff0300060000003412cdab', 'hex'));
        if (mode === 'error') socket.write(Buffer.from('d00000ffff03000b0051c000ffff030001040000', 'hex'));
      }
    });
  });
  await new Promise((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok));
  return {
    port: server.address().port,
    setMode(next) { mode = next; },
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise(ok => server.close(ok));
    },
  };
}

export async function checkPolling({ page, url, catalog, directory, active, dialog, open, submit, field, select, switchTab, expectedHttpErrors }) {
  const station = await fixtureStation();
  try {
    const streamBar = page.getByRole('region', { name: '실시간 스트림 및 제어권' });
    const panel = page.getByRole('region', { name: '장비 폴링' });
    const id = panel.getByRole('textbox', { name: '장비 ID' });
    const start = panel.getByRole('button', { name: '폴링 시작' });
    const unit = key => panel.getByRole('article', { name: `장비 ${key}`, exact: true });
    const stop = key => unit(key).getByRole('button', { name: '폴링 중지' });
    const resetBtn = key => unit(key).getByRole('button', { name: '세션 리셋' });
    const expertBtn = page.getByRole('button', { name: /^전문가 모드/ });
    const setExpertMode = async enabled => {
      const pressed = (await expertBtn.getAttribute('aria-pressed')) === 'true';
      if (pressed !== enabled) await expertBtn.click();
    };
    const post = async (endpoint, click, status = 200) => {
      const [response] = await Promise.all([
        page.waitForResponse(r => r.url() === `${url}/api/${endpoint}` && r.request().method() === 'POST'),
        click(),
      ]);
      assert.equal(response.status(), status, endpoint);
      if (status >= 400) expectedHttpErrors.push({ url: response.url(), status });
      return response.json();
    };

    // 1. 바이너리 WebSocket 연결 및 주사율(10 / 30 / 60Hz) 협상 확인
    await streamBar.getByText('바이너리 스트림 연결됨', { exact: true }).waitFor();
    await streamBar.getByText(/협상 30Hz/).waitFor();
    await streamBar.getByRole('button', { name: '10Hz', exact: true }).click();
    await streamBar.getByText(/협상 10Hz/).waitFor();
    await streamBar.getByRole('button', { name: '60Hz', exact: true }).click();
    await streamBar.getByText(/협상 60Hz/).waitFor();
    await streamBar.getByRole('button', { name: '30Hz', exact: true }).click();
    await streamBar.getByText(/협상 30Hz/).waitFor();

    // 2. 제어권 미보유 시 쓰기·시작 비활성화 확인 -> 제어권 획득
    await streamBar.getByText('읽기 전용 · 제어권 미할당', { exact: true }).waitFor();
    await switchTab('데이터 확인');
    assert.ok(await start.isDisabled());

    await switchTab('연결 테스트');
    await open();
    await dialog.getByRole('button', { name: '새로 만들기' }).click();
    await field('spinbutton', 'TCP 포트').fill(`${station.port}`);
    await submit('적용', 'validate');
    assert.ok(await active.getByRole('button', { name: /레지스터 쓰기/ }).isDisabled());

    await post('lease/acquire', () => streamBar.getByRole('button', { name: '제어권 획득', exact: true }).click());
    await streamBar.getByText('제어권 보유 중', { exact: true }).waitFor();

    station.setMode('echo-write');
    await active.getByRole('spinbutton', { name: '쓸 값' }).fill('4321');
    const written = await post('plc/test-write', () => active.getByRole('button', { name: /레지스터 쓰기/ }).click());
    assert.ok(written.read_succeeded);
    await page.getByText('3. 데이터 쓰기: 성공', { exact: true }).waitFor();
    station.setMode('values');

    await open();
    const simulator = catalog.find(v => v.vendor.startsWith('Simulator'));
    assert.equal(simulator.series_list[0].series, 'Mock Modbus TCP Server');
    await select('시리즈').selectOption(simulator.series_list[1].series);
    assert.equal(await field('spinbutton', 'TCP 포트').count(), 0);
    await field('spinbutton', '시뮬레이터 시드').fill('0');
    await field('spinbutton', '폴링 주기 (ms)').fill('10');
    await field('spinbutton', '개수').fill('2');
    const seeded = await submit('적용', 'validate');
    assert.equal(seeded.protocol, 'Seeded simulator');
    assert.equal(seeded.seed, 0);
    assert.equal(seeded.poll_interval_ms, 10);
    assert.equal(await active.getByRole('button', { name: /레지스터 쓰기/ }).count(), 0);
    const read = () => post('plc/test-read', () => active.getByRole('button', { name: '1회 읽기 실행' }).click());
    const sample = await read();
    assert.ok(sample.read_succeeded && sample.values.length === 2);
    await page.getByText('1. 내부 연결: 성공', { exact: true }).waitFor();
    await page.getByText(`읽은 값: [${sample.values.join(', ')}]`, { exact: true }).waitFor();
    assert.deepEqual((await read()).values, sample.values);

    await switchTab('데이터 확인');
    for (const invalid of ['', 'a/b', '장비', 'a'.repeat(65)]) {
      await id.fill(invalid);
      assert.ok(await start.isDisabled(), `잘못된 ID: '${invalid}'`);
    }
    await id.fill('sim_A-1');
    const begin = (key, status = 200) => post(`poll/${key}/start`, () => start.click(), status);
    const end = key => post(`poll/${key}/stop`, () => stop(key).click());
    await begin('sim_A-1');
    const sim = unit('sim_A-1');
    await sim.getByText('3. 데이터 읽기: 성공', { exact: true }).waitFor();
    assert.ok(!(await sim.textContent()).includes('TCP'));
    const alreadyRunning = await begin('sim_A-1');
    assert.ok(alreadyRunning.successes > 0);
    assert.equal(await sim.count(), 1);

    await switchTab('연결 테스트');
    await open();
    await select('읽기 영역').selectOption('coils');
    await select('제조사').selectOption('KEYENCE');
    await select('시리즈').selectOption('KV Nano + KV-NC1EP');
    await select('프로토콜').selectOption({ label: 'Ethernet / MC' });
    await dialog.getByText('시험 드라이버 없음', { exact: true }).waitFor();
    await select('제조사').selectOption('Mitsubishi Electric');
    const iqf = catalog.find(v => v.vendor === 'Mitsubishi Electric').series_list.find(s => s.series.startsWith('MELSEC iQ-F'));
    await select('시리즈').selectOption(iqf.series);
    await select('프로토콜').selectOption({ label: 'Ethernet / SLMP' });
    assert.deepEqual(await select('읽기 영역').locator('option').allTextContents(), ['D 워드 (3E 바이너리)']);
    await select('시리즈').selectOption('MELSEC-Q / L / QnA (Ethernet)');
    await field('spinbutton', 'TCP 포트').fill(`${station.port}`);
    await field('spinbutton', '시작 주소').fill('42');
    await field('spinbutton', '타임아웃 (ms)').fill('100');
    await field('spinbutton', '폴링 주기 (ms)').fill('100');
    const mc = await submit('적용', 'validate');
    assert.equal(mc.read_function, 'holding_registers');
    assert.equal(mc.address, 42);
    assert.equal(mc.protocol, 'MC');
    assert.equal(await active.getByRole('button', { name: /레지스터 쓰기/ }).count(), 0);
    assert.deepEqual((await read()).values, [4660, 43981]);

    await switchTab('데이터 확인');
    await id.fill('sim_A-1');
    const conflict = await begin('sim_A-1', 409);
    await panel.getByRole('alert').filter({ hasText: conflict.error }).waitFor();
    await id.fill('mc-B');
    await begin('mc-B');
    const wire = unit('mc-B');
    await wire.getByText('1. TCP 연결: 성공', { exact: true }).waitFor();
    await wire.getByText('2. 프로토콜 응답: 수신', { exact: true }).waitFor();
    await wire.getByText('3. 데이터 읽기: 성공', { exact: true }).waitFor();
    await wire.locator('.values').getByText(/\[4660, 43981\]/).waitFor();
    await wire.getByText(/TCP 소켓: 활성/).waitFor();
    await wire.getByText('정상', { exact: true }).waitFor();

    station.setMode('error');
    await wire.getByText('3. 데이터 읽기: 실패', { exact: true }).waitFor();
    await wire.getByText('2. 프로토콜 응답: 수신', { exact: true }).waitFor();
    assert.match(await wire.locator('.detail').innerText(), /소요 시간:\s*\d+ ms/);
    assert.match(await wire.locator('.detail').innerText(), /오류 코드:\s*0xC051/);
    await wire.locator('.values').getByText(/\[4660, 43981\]/).waitFor();
    const lastSuccess = await wire.locator('.values time').getAttribute('datetime');
    station.setMode('silent');
    await wire.getByText(/TCP 소켓: 비활성 · 재연결 대기/).waitFor();
    await wire.getByText('연결 끊김 · 이전 값 보존', { exact: true }).waitFor();
    await wire.getByText('1. TCP 연결: 성공', { exact: true }).waitFor();
    await wire.getByText('2. 프로토콜 응답: 미수신', { exact: true }).waitFor();
    assert.equal(await wire.locator('.values time').getAttribute('datetime'), lastSuccess);
    await wire.locator('summary').click();
    await wire.locator('li').filter({ hasText: /재접속/ }).first().waitFor();
    const list = await (await fetch(`${url}/api/poll`)).json();
    assert.ok(list.find(item => item.id === 'sim_A-1').successes > alreadyRunning.successes);

    // 전문가 모드 ON 전환 후 FullSnapshot 재동기화 · OPS-VIEW · OPS-TIER 검증
    await setExpertMode(true);
    await streamBar.getByRole('button', { name: 'FullSnapshot 재동기화', exact: true }).click();
    await streamBar.getByText(/FullSnapshot #\d+/).waitFor();

    // 4단계 OPS-VIEW: Canvas 2D 뷰포트, 노드 선택, 가상 스크롤 알람 표(10,000건 이상) 검증
    await switchTab('한눈에 보기');
    const viewport = page.getByRole('region', { name: '설비 및 AGV 상태 뷰포트' });
    const canvasBox = await viewport.locator('canvas').boundingBox();
    assert.ok(canvasBox && canvasBox.width >= 240 && canvasBox.height >= 200, 'Canvas 2D 뷰포트가 정상 크기로 렌더링되어야 합니다.');
    await viewport.getByRole('button', { name: 'mc-B', exact: true }).click();
    const inspector = viewport.getByRole('complementary', { name: '선택 장비 상세 레지스터' });
    await inspector.getByText('4660', { exact: true }).waitFor();

    await switchTab('알람 이력');
    const alarmSection = page.getByRole('region', { name: '실시간 알람 표' });
    await alarmSection.getByText(/0xC051|COMM_TIMEOUT|COMM_DISCONNECTED/).first().waitFor();
    await alarmSection.getByRole('button', { name: '+10,000건 부하 주입', exact: true }).click();
    await alarmSection.getByText(/버퍼 10,000 \/ 10,000건/).waitFor();
    const renderedAlarmRows = await alarmSection.locator('[data-alarm-row="true"]').count();
    assert.ok(renderedAlarmRows > 0 && renderedAlarmRows < 60, `가상 스크롤 DOM 행 수가 제한되어야 합니다: ${renderedAlarmRows}`);
    const lockBtn = alarmSection.getByRole('button', { name: '자동 스크롤 잠금', exact: true });
    await lockBtn.click();
    await alarmSection.getByRole('button', { name: '자동 스크롤 잠금됨', exact: true }).waitFor();
    await alarmSection.getByRole('combobox', { name: '알람 심각도 필터' }).selectOption('critical');
    await alarmSection.getByRole('combobox', { name: '알람 심각도 필터' }).selectOption('all');

    // 4단계 OPS-TIER: 상위 Tier 전환 시 15초 확인 배너 및 즉시 복원 / 변경 유지 검증
    const tierBar = page.getByRole('region', { name: '성능 Tier 설정' });
    await tierBar.getByRole('button', { name: 'Ultra', exact: true }).click();
    const confirmDialog = tierBar.getByRole('alertdialog', { name: '성능 Tier 변경 확인' });
    await confirmDialog.waitFor();
    await streamBar.getByText(/협상 60Hz/).waitFor();
    await confirmDialog.getByRole('button', { name: '즉시 복원', exact: true }).click();
    await confirmDialog.waitFor({ state: 'detached' });
    await streamBar.getByText(/협상 30Hz/).waitFor();

    await tierBar.getByRole('button', { name: 'Lite', exact: true }).click();
    await streamBar.getByText(/협상 10Hz/).waitFor();
    await tierBar.getByRole('button', { name: 'Standard', exact: true }).click();
    await confirmDialog.waitFor();
    await confirmDialog.getByRole('button', { name: /변경 유지/ }).click();
    await confirmDialog.waitFor({ state: 'detached' });
    await streamBar.getByText(/협상 30Hz/).waitFor();

    // 5단계 OPS-HOST: 현장 터치 잠금 활성화 -> 조회/모니터링 허용 + 모든 제어 차단 -> 코드 해제 + 2초 Long-Press 해제
    const lockBar = page.getByRole('region', { name: '현장 터치 잠금 제어' });
    await lockBar.getByRole('button', { name: '터치 잠금 활성화', exact: true }).click();
    await lockBar.getByText('터치 잠금 활성 · 조회 전용', { exact: true }).waitFor();

    // 모든 제어 버튼 차단 확인 (상단 스트립 + 4개 탭 순회 검증)
    assert.ok(await page.getByRole('button', { name: '설정 열기', exact: true }).isDisabled());
    assert.ok(await streamBar.getByRole('button', { name: '제어권 반납', exact: true }).isDisabled());
    assert.ok(await tierBar.getByRole('button', { name: 'Ultra', exact: true }).isDisabled());
    assert.ok(await alarmSection.getByRole('button', { name: '+10,000건 부하 주입', exact: true }).isDisabled());
    // 조회·모니터링 허용 확인 (알람 필터)
    await alarmSection.getByRole('combobox', { name: '알람 심각도 필터' }).selectOption('warning');
    await alarmSection.getByRole('combobox', { name: '알람 심각도 필터' }).selectOption('all');

    await switchTab('연결 테스트');
    assert.ok(await active.getByRole('button', { name: '1회 읽기 실행', exact: true }).isDisabled());

    await switchTab('한눈에 보기');
    // 조회·모니터링 허용 확인 (뷰포트 확대/축소)
    await viewport.getByRole('button', { name: '확대 (+)', exact: true }).click();
    await viewport.getByRole('button', { name: '화면 맞춤', exact: true }).click();

    await switchTab('데이터 확인');
    assert.ok(await start.isDisabled());
    assert.ok(await stop('mc-B').isDisabled());
    assert.ok(await resetBtn('mc-B').isDisabled());

    // 잘못된 코드 거부 -> 올바른 기본 코드(2470) 해제 확인
    await lockBar.getByLabel('잠금 해제 코드').fill('0000');
    await lockBar.getByRole('button', { name: '코드로 해제', exact: true }).click();
    await lockBar.getByRole('alert').filter({ hasText: /일치하지 않습니다/ }).waitFor();
    assert.ok(await start.isDisabled());

    await lockBar.getByLabel('잠금 해제 코드').fill('2470');
    await lockBar.getByRole('button', { name: '코드로 해제', exact: true }).click();
    await lockBar.getByText('운전 제어 허용', { exact: true }).waitFor();
    assert.ok(await start.isEnabled());

    // 2초 길게 누르기(Long-Press) 해제 확인: 0.35초 취소 시 잠금 유지, 2.2초 유지 시 해제
    await lockBar.getByRole('button', { name: '터치 잠금 활성화', exact: true }).click();
    const holdBtn = lockBar.getByRole('button', { name: '2초 길게 눌러 잠금 해제', exact: true });
    await holdBtn.dispatchEvent('pointerdown');
    await page.waitForTimeout(350);
    await holdBtn.dispatchEvent('pointerup');
    await lockBar.getByText('터치 잠금 활성 · 조회 전용', { exact: true }).waitFor();

    await holdBtn.dispatchEvent('pointerdown');
    await page.waitForTimeout(2200);
    await lockBar.getByText('운전 제어 허용', { exact: true }).waitFor();
    assert.ok(await start.isEnabled());

    await setExpertMode(false);

    station.setMode('values');
    await wire.getByText('3. 데이터 읽기: 성공', { exact: true }).waitFor();
    const resetSnap = await post('poll/mc-B/reset', () => resetBtn('mc-B').click());
    assert.equal(resetSnap.running, true);
    await wire.getByText('3. 데이터 읽기: 성공', { exact: true }).waitFor();

    const stopped = await end('mc-B');
    assert.equal(stopped.running, false);
    await wire.getByText(/TCP 소켓: 중지됨/).waitFor();
    await wire.getByText('이전 값 · 현재 유효성 미확인').waitFor();
    assert.ok(await stop('mc-B').isDisabled());
    await end('sim_A-1');
    await id.fill('sim_A-1');
    await begin('sim_A-1'); // Now re-use the stopped ID with the active MC configuration.
    await sim.getByText('1. TCP 연결: 성공', { exact: true }).waitFor();
    await end('sim_A-1');

    // Stage-one profiles allowed coils for MC catalog entries without a driver.
    const old = { ...mc, read_function: 'coils' };
    delete old.seed;
    delete old.poll_interval_ms;
    const oldFile = join(directory, 'mc-stage-one.json');
    await writeFile(oldFile, JSON.stringify(old));
    await switchTab('연결 테스트');
    await open();
    await field('textbox', '백엔드 파일 경로 (JSON / TOML)').fill(oldFile);
    const imported = (await submit('파일 열기', 'load')).config;
    assert.equal(imported.poll_interval_ms, 100);
    assert.equal(imported.seed, 1);
    assert.equal(imported.read_function, 'coils');
    await submit('적용', 'validate');
    await active.getByText(/MC 읽기를 사용하려면/).waitFor();
    await switchTab('데이터 확인');
    assert.ok(await start.isDisabled());
    await open();
    await select('읽기 영역').selectOption('holding_registers');
    await submit('적용', 'validate');
    assert.ok(await start.isEnabled());

    // 3. 제어권 반납 -> 타 세션 획득 -> 관리자 강제 인계 -> 반납 검증
    await post('lease/release', () => streamBar.getByRole('button', { name: '제어권 반납', exact: true }).click());
    await streamBar.getByText('읽기 전용 · 제어권 미할당', { exact: true }).waitFor();
    assert.ok(await start.isDisabled());

    const otherRes = await fetch(`${url}/api/lease/acquire`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ client_id: 'other-op', client_name: '외부 운영자', host_type: 'tauri' }),
    });
    assert.equal(otherRes.status, 200);
    await streamBar.getByText('읽기 전용 · 타 세션 제어 중', { exact: true }).waitFor();
    await post('lease/takeover', () => streamBar.getByRole('button', { name: '관리자 강제 인계', exact: true }).click());
    await streamBar.getByText('제어권 보유 중', { exact: true }).waitFor();
    await post('lease/release', () => streamBar.getByRole('button', { name: '제어권 반납', exact: true }).click());

    // Both rows survive a page reload via binary FullSnapshot; opening a new UI must never start devices.
    await page.reload();
    await streamBar.getByText('바이너리 스트림 연결됨', { exact: true }).waitFor();
    await switchTab('데이터 확인');
    await sim.getByText(/TCP 소켓: 중지됨/).waitFor();
    await wire.getByText(/TCP 소켓: 중지됨/).waitFor();
  } finally {
    await station.close();
  }
}
