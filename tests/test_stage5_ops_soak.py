"""MVP 5단계 인수 테스트: OPS-HOST(캐시 차단) 및 OPS-SOAK(고빈도 60Hz·알람 폭주·단절/재연결 반복 누수 검증)."""

from __future__ import annotations

import asyncio
import ctypes
import os
import shutil
import socket
import struct
import subprocess
import time
import urllib.error
import urllib.request
from functools import wraps
from pathlib import Path
from typing import Any

import pytest

from backend_test_support import ROOT_DIR, _find_backend_exe, _http_json, _wait_for_port
from poll_wire_peer import UNIT, WirePeer
from test_stage3_stream_lease import AsyncWsClient, MODBUS, SIM, Stage3Env, decode_plcs_frame


def async_case(fn):
    @wraps(fn)
    def run(*args, **kwargs):
        return asyncio.run(fn(*args, **kwargs))

    return run


def _http_raw(url: str) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(url, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            headers = {k.lower(): v for k, v in resp.headers.items()}
            return resp.status, headers, resp.read()
    except urllib.error.HTTPError as err:
        with err:
            headers = {k.lower(): v for k, v in err.headers.items()}
            return err.code, headers, err.read()


class _ProcessMemoryCountersEx(ctypes.Structure):
    _fields_ = [
        ("cb", ctypes.c_uint32),
        ("PageFaultCount", ctypes.c_uint32),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
        ("PrivateUsage", ctypes.c_size_t),
    ]


def _sample_process_metrics(pid: int) -> tuple[int, int]:
    """Windows OS API로 대상 프로세스의 (PrivateUsage bytes, HandleCount)를 측정한다."""
    if os.name != "nt":
        return 0, 0
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    psapi = ctypes.WinDLL("psapi", use_last_error=True)

    PROCESS_QUERY_INFORMATION = 0x0400
    PROCESS_VM_READ = 0x0010
    handle = kernel32.OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, False, pid)
    if not handle:
        raise OSError(f"OpenProcess 실패 (pid={pid}, err={ctypes.get_last_error()})")
    try:
        counters = _ProcessMemoryCountersEx()
        counters.cb = ctypes.sizeof(_ProcessMemoryCountersEx)
        ok_mem = psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        if not ok_mem:
            raise OSError(f"GetProcessMemoryInfo 실패 (err={ctypes.get_last_error()})")

        handle_count = ctypes.c_uint32(0)
        ok_handles = kernel32.GetProcessHandleCount(handle, ctypes.byref(handle_count))
        if not ok_handles:
            raise OSError(f"GetProcessHandleCount 실패 (err={ctypes.get_last_error()})")

        return int(counters.PrivateUsage), int(handle_count.value)
    finally:
        kernel32.CloseHandle(handle)


@pytest.fixture
def soak_env(tmp_path):
    """정적 SPA(존재 시)와 함께 백엔드를 기동하고 프로세스 핸들을 제공한다."""
    exe = shutil.copy2(_find_backend_exe(), tmp_path)
    dist_src = ROOT_DIR / "frontend" / "dist"
    if dist_src.is_dir():
        shutil.copytree(dist_src, tmp_path / "frontend" / "dist")

    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]

    proc = subprocess.Popen(
        [exe],
        cwd=tmp_path,
        env={**os.environ, "PLC_TESTER_BIND": f"127.0.0.1:{port}"},
    )
    try:
        _wait_for_port("127.0.0.1", port)
        status, catalog = _http_json("GET", f"http://127.0.0.1:{port}/api/catalog")
        assert status == 200
        yield Stage3Env(port, catalog), proc
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def test_ops_host_cache_control_headers_on_api_and_static(soak_env):
    """OPS-HOST: 모든 REST API, 오류 응답, 정적 SPA 응답에 캐시 차단 헤더가 적용된다."""
    env, _ = soak_env
    endpoints = ["/api/health", "/api/catalog", "/api/poll", "/api/lease", "/api/stream/stats"]
    if (ROOT_DIR / "frontend" / "dist" / "index.html").is_file():
        endpoints.append("/")

    for path in endpoints:
        status, headers, _ = _http_raw(env.base + path)
        assert status == 200, (path, status)
        assert headers.get("cache-control") == "no-store, no-cache, must-revalidate", (path, headers)
        assert headers.get("pragma") == "no-cache", (path, headers)
        assert headers.get("expires") == "0", (path, headers)

    # 존재하지 않는 경로(404)에도 캐시 차단 헤더가 누락되지 않아야 한다.
    status, headers, _ = _http_raw(env.base + "/api/nonexistent-endpoint")
    assert status == 404
    assert headers.get("cache-control") == "no-store, no-cache, must-revalidate"
    assert headers.get("pragma") == "no-cache"
    assert headers.get("expires") == "0"


@async_case
async def test_ops_soak_high_freq_streaming_alarm_storm_and_reconnect_cycles(soak_env):
    """OPS-SOAK: 60Hz 고빈도 스트리밍, 연속 알람 폭주, 강제 단절/재연결 반복에서 메모리·큐·핸들 누수 검증."""
    env, proc = soak_env
    # 기본 자동화 회귀 시간은 6초(5사이클). 장기 현장 검증 시 SOAK_DURATION_SEC 환경변수로 확장 가능.
    soak_duration = float(os.environ.get("SOAK_DURATION_SEC", "6.0"))

    st, grant = await env.acquire_lease("soak-owner", "Soak Tester", "tauri", ttl_ms=60_000)
    assert st == 200
    headers = {"X-Lease-Token": grant["token"], "X-Client-Id": "soak-owner"}

    # 1. 빠른 내장 시뮬레이터 3대(10ms) 기동: 장애 주입 중에도 격리되어 지속 폴링 유지 확인
    sim_ids = ["soak-sim-1", "soak-sim-2", "soak-sim-3"]
    for idx, sid in enumerate(sim_ids):
        st, _ = await env.http(
            "POST",
            f"/api/poll/{sid}/start",
            env.make_config(SIM, sid, interval_ms=10, count=32, seed=idx + 10),
            headers=headers,
        )
        assert st == 200

    # 2. 실제 TCP WirePeer 2대: 1대는 연속 알람 폭주(정상->예외->단절->복구 반복), 1대는 정상 유지
    peer_mode = {"fault": "ok"}

    async def fault_peer_handler(req):
        mode = peer_mode["fault"]
        if mode == "ok":
            await req.reply([1000 + (req.number % 500), 2000, 3000])
        elif mode == "exception":
            # Modbus FC03 예외 응답(0x83, code=0x04) -> 연속 device_error 알람 폭주 유발
            pdu = bytes([0x83, 0x04])
            frame = req.frame[:4] + struct.pack(">HB", len(pdu) + 1, UNIT) + pdu
            req.writer.write(frame)
            await req.writer.drain()
        elif mode == "drop":
            # 소켓 강제 단절 -> 즉시 통신 오류 및 백오프 진입
            req.writer.close()

    async def steady_peer_handler(req):
        await req.reply([777, 888, 999])

    async with WirePeer(MODBUS, fault_peer_handler) as fault_peer, WirePeer(
        MODBUS, steady_peer_handler
    ) as steady_peer:
        st, _ = await env.http(
            "POST",
            "/api/poll/soak-fault/start",
            env.make_config(MODBUS, "soak-fault", interval_ms=15, timeout_ms=250, port=fault_peer.port),
            headers=headers,
        )
        assert st == 200
        st, _ = await env.http(
            "POST",
            "/api/poll/soak-steady/start",
            env.make_config(MODBUS, "soak-steady", interval_ms=20, timeout_ms=500, port=steady_peer.port),
            headers=headers,
        )
        assert st == 200

        # 안정화(웜업) 구간 후 기준 메모리/핸들 측정
        steady_ws = await AsyncWsClient.connect(
            "127.0.0.1", env.port, "/api/ws/stream?hz=60&queue_cap=16&client_id=soak-steady-60hz"
        )
        low_ws = await AsyncWsClient.connect(
            "127.0.0.1", env.port, "/api/ws/stream?hz=10&queue_cap=16&client_id=soak-low-10hz"
        )
        first60 = decode_plcs_frame(await steady_ws.recv_binary())
        first10 = decode_plcs_frame(await low_ws.recv_binary())
        assert first60["frame_type"] == "full_snapshot" and first60["seq"] == 1
        assert first10["frame_type"] == "full_snapshot" and first10["seq"] == 1

        await asyncio.sleep(0.6)
        base_mem, base_handles = _sample_process_metrics(proc.pid)

        steady_frames = 0
        steady_last_seq = 1
        reconnect_count = 0
        alarm_transitions = 0
        last_fault_quality: str | None = None
        stop_event = asyncio.Event()

        async def consume_steady_60hz():
            nonlocal steady_frames, steady_last_seq, alarm_transitions, last_fault_quality
            while not stop_event.is_set():
                try:
                    raw = await steady_ws.recv_binary(timeout=0.5)
                except asyncio.TimeoutError:
                    continue
                frame = decode_plcs_frame(raw)
                assert frame["seq"] == steady_last_seq + 1, (frame["seq"], steady_last_seq)
                assert frame["queue_peak"] <= frame["queue_capacity"]
                steady_last_seq = frame["seq"]
                steady_frames += 1
                for rec in frame["records"]:
                    if rec["id"] == "soak-fault":
                        q = rec["quality"]
                        if q != last_fault_quality:
                            alarm_transitions += 1
                            last_fault_quality = q

        async def consume_low_10hz():
            last_seq = 1
            while not stop_event.is_set():
                try:
                    raw = await low_ws.recv_binary(timeout=0.5)
                except asyncio.TimeoutError:
                    continue
                frame = decode_plcs_frame(raw)
                assert frame["seq"] == last_seq + 1
                last_seq = frame["seq"]

        async def churn_ws_reconnects():
            nonlocal reconnect_count
            while not stop_event.is_set():
                client = await AsyncWsClient.connect(
                    "127.0.0.1",
                    env.port,
                    f"/api/ws/stream?hz=60&queue_cap=8&client_id=soak-churn-{reconnect_count}",
                )
                first = decode_plcs_frame(await client.recv_binary(timeout=2.0))
                assert first["frame_type"] == "full_snapshot" and first["seq"] == 1
                for _ in range(3):
                    decode_plcs_frame(await client.recv_binary(timeout=1.0))
                # 비정상 네트워크 단절 시뮬레이션 (Close 핸드셰이크 없이 소켓 즉시 종료)
                client.writer.close()
                try:
                    await client.writer.wait_closed()
                except OSError:
                    pass
                reconnect_count += 1
                await asyncio.sleep(0.15)

        t60 = asyncio.create_task(consume_steady_60hz())
        t10 = asyncio.create_task(consume_low_10hz())
        tchurn = asyncio.create_task(churn_ws_reconnects())

        max_health_latency_ms = 0.0
        try:
            start_ts = time.monotonic()
            phase_seq = ["exception", "drop", "ok"]
            step_idx = 0
            while time.monotonic() - start_ts < soak_duration:
                peer_mode["fault"] = phase_seq[step_idx % len(phase_seq)]
                step_idx += 1

                # 매 사이클 헬스 체크 응답 지연 측정 (백엔드 이벤트 루프 정체 없음 확인)
                h0 = time.monotonic()
                hs, hbody = await env.http("GET", "/api/health")
                h_ms = (time.monotonic() - h0) * 1000.0
                assert hs == 200 and hbody["status"] == "ok"
                max_health_latency_ms = max(max_health_latency_ms, h_ms)

                # Lease 갱신으로 24/7 장시간 제어권 유지
                rs, _ = await env.http(
                    "POST",
                    "/api/lease/renew",
                    {"client_id": "soak-owner", "token": grant["token"], "ttl_ms": 60_000},
                )
                assert rs == 200
                await asyncio.sleep(0.35)

            # 복구 구간: 정상 응답으로 되돌리고 soak-fault가 good 상태로 자동 복귀하는지 확인
            peer_mode["fault"] = "ok"
            recover_deadline = time.monotonic() + 5.0
            recovered = False
            while time.monotonic() < recover_deadline:
                st, snaps = await env.http("GET", "/api/poll")
                assert st == 200
                fault_snap = next(s for s in snaps if s["id"] == "soak-fault")
                if fault_snap["quality"] == "good":
                    recovered = True
                    break
                await asyncio.sleep(0.1)
            assert recovered, "반복 장애 주입 종료 후 soak-fault PLC가 good 상태로 자동 복귀하지 못했습니다."
        finally:
            stop_event.set()
            await asyncio.gather(t60, t10, tchurn)
            await steady_ws.close()
            await low_ws.close()

        # 모든 WS 연결이 종료된 직후 StreamHub의 활성 클라이언트 수가 0으로 정리되어야 한다(세션/타이머 누수 0).
        cleanup_deadline = time.monotonic() + 3.0
        active_clients = -1
        while time.monotonic() < cleanup_deadline:
            st, stats = await env.http("GET", "/api/stream/stats")
            assert st == 200
            active_clients = stats["active_clients"]
            if active_clients == 0:
                break
            await asyncio.sleep(0.1)
        assert active_clients == 0, f"종료된 WS 세션이 정리되지 않았습니다: active_clients={active_clients}"

        # 장비별 격리 및 고정 로그 상한(<= 64) 검증
        st, snaps = await env.http("GET", "/api/poll")
        assert st == 200
        by_id = {s["id"]: s for s in snaps}
        for sid in sim_ids:
            assert by_id[sid]["quality"] == "good"
            assert by_id[sid]["failures"] == 0
            assert by_id[sid]["successes"] >= 100
            assert len(by_id[sid]["logs"]) <= 64
        assert by_id["soak-steady"]["quality"] == "good"
        assert by_id["soak-steady"]["failures"] == 0
        assert by_id["soak-steady"]["successes"] >= 50
        assert len(by_id["soak-fault"]["logs"]) <= 64
        assert by_id["soak-fault"]["logs_dropped"] > 0, "연속 알람 폭주 시 유한 링 버퍼 폐기가 동작해야 합니다."

        # 모든 폴링 중지 후 최종 메모리 및 OS 핸들 누수 판정
        for did in [*sim_ids, "soak-fault", "soak-steady"]:
            st, _ = await env.http("POST", f"/api/poll/{did}/stop", headers=headers)
            assert st == 200
        await asyncio.sleep(0.3)

        end_mem, end_handles = _sample_process_metrics(proc.pid)
        mem_delta_mb = (end_mem - base_mem) / (1024 * 1024)
        handle_delta = end_handles - base_handles

        assert steady_frames >= 120, f"60Hz 스트림 처리량이 부족합니다: {steady_frames} frames"
        assert reconnect_count >= 5, f"강제 단절/재연결 사이클이 부족합니다: {reconnect_count}"
        assert alarm_transitions >= 3, f"알람 상태 전이가 충분히 발생하지 않았습니다: {alarm_transitions}"
        assert max_health_latency_ms < 250.0, f"API 응답 지연 초과: {max_health_latency_ms:.1f}ms"
        assert mem_delta_mb < 15.0, f"메모리 누수 의심: delta={mem_delta_mb:.2f}MB (base={base_mem}, end={end_mem})"
        assert handle_delta <= 30, f"OS 핸들 누수 의심: delta={handle_delta} (base={base_handles}, end={end_handles})"
