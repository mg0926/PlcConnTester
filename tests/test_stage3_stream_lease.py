"""MVP 3단계 인수 테스트: OPS-STREAM, OPS-DATA, OPS-QUEUE, OPS-LEASE."""

from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import os
import secrets
import shutil
import socket
import struct
import subprocess
import time
from functools import wraps
from typing import Any

import pytest

from backend_test_support import _find_backend_exe, _http_json, _wait_for_port
from poll_wire_peer import ADDRESS, UNIT, WORDS, WirePeer

WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
MODBUS = "Modbus TCP"
SIM = "Seeded simulator"

HEADER_SIZE = 48
RECORD_HEADER_SIZE = 104
PHASE_NAMES = {0: "starting", 1: "polling", 2: "backoff", 3: "stopped"}
QUALITY_NAMES = {
    0: "init",
    1: "good",
    2: "disconnected_stale",
    3: "device_error",
    4: "stopped",
}
RECORD_OPS = {1: "upsert", 2: "remove"}


def async_case(fn):
    @wraps(fn)
    def run(*args, **kwargs):
        return asyncio.run(fn(*args, **kwargs))

    return run


def decode_plcs_frame(data: bytes) -> dict[str, Any]:
    """backend/src/engine/wire.rs와 바이트 단위로 동일한 고정 레이아웃 디코더."""
    assert len(data) >= HEADER_SIZE, f"truncated header: {len(data)}"
    assert data[:4] == b"PLCS", f"bad magic: {data[:4]!r}"
    version, frame_type_code, endian, flags = struct.unpack_from("<BBBB", data, 4)
    assert version == 1, f"unsupported version: {version}"
    assert endian == 1, f"unsupported endian: {endian}"
    payload_len, negotiated_hz, record_count = struct.unpack_from("<IHH", data, 8)
    assert negotiated_hz in (10, 30, 60), f"invalid hz: {negotiated_hz}"
    assert len(data) == HEADER_SIZE + payload_len, (len(data), HEADER_SIZE + payload_len)
    seq, server_ts_ms, queue_capacity, queue_peak, queue_dropped = struct.unpack_from("<QQIIQ", data, 16)
    frame_type = {1: "full_snapshot", 2: "delta"}[frame_type_code]

    records: list[dict[str, Any]] = []
    offset = HEADER_SIZE
    for _ in range(record_count):
        assert offset % 8 == 0, f"record not 8-byte aligned: {offset}"
        assert offset + RECORD_HEADER_SIZE <= len(data)
        (
            revision,
            request_id,
            successes,
            failures,
            last_success_ms,
            last_elapsed_ms,
            logs_dropped,
            recent_log_at_ms,
            recent_log_req_id,
            poll_interval_ms,
            backoff_ms,
            record_op_code,
            phase_code,
            quality_code,
            status_flags,
            exception_code,
            id_len,
            name_len,
            protocol_len,
            error_len,
            last_values_count,
            cur_values_count,
            recent_log_len,
            tx_hex_len,
            rx_hex_len,
        ) = struct.unpack_from("<QQQQQQQQQIIBBBBHHHHHHHHHH", data, offset)
        offset += RECORD_HEADER_SIZE

        last_values = list(struct.unpack_from(f"<{last_values_count}H", data, offset))
        offset += last_values_count * 2
        cur_values = list(struct.unpack_from(f"<{cur_values_count}H", data, offset))
        offset += cur_values_count * 2

        def read_str(n: int) -> str:
            nonlocal offset
            raw = data[offset : offset + n]
            offset += n
            return raw.decode("utf-8")

        rec_id = read_str(id_len)
        name = read_str(name_len)
        protocol = read_str(protocol_len)
        error = read_str(error_len)
        recent_log = read_str(recent_log_len)
        tx_hex = read_str(tx_hex_len)
        rx_hex = read_str(rx_hex_len)

        pad = (8 - (offset % 8)) % 8
        assert data[offset : offset + pad] == b"\x00" * pad
        offset += pad

        records.append(
            {
                "id": rec_id,
                "name": name,
                "protocol": protocol,
                "record_op": RECORD_OPS[record_op_code],
                "revision": revision,
                "request_id": request_id,
                "successes": successes,
                "failures": failures,
                "last_success_ms": last_success_ms if (status_flags & (1 << 7)) else None,
                "last_elapsed_ms": last_elapsed_ms,
                "logs_dropped": logs_dropped,
                "poll_interval_ms": poll_interval_ms,
                "backoff_ms": backoff_ms,
                "phase": PHASE_NAMES[phase_code],
                "quality": QUALITY_NAMES[quality_code],
                "running": bool(status_flags & (1 << 0)),
                "in_flight": bool(status_flags & (1 << 1)),
                "has_last": bool(status_flags & (1 << 2)),
                "connected": bool(status_flags & (1 << 3)),
                "protocol_responded": bool(status_flags & (1 << 4)),
                "read_succeeded": bool(status_flags & (1 << 5)),
                "exception_code": exception_code if (status_flags & (1 << 6)) else None,
                "last_values": last_values,
                "cur_values": cur_values,
                "error": error or None,
                "recent_log": recent_log or None,
                "recent_log_at_ms": recent_log_at_ms,
                "recent_log_req_id": recent_log_req_id,
                "tx_hex": tx_hex,
                "rx_hex": rx_hex,
            }
        )

    assert offset == len(data), f"trailing bytes: {offset} vs {len(data)}"
    return {
        "frame_type": frame_type,
        "lease_active": bool(flags & 1),
        "queue_dropped_flag": bool(flags & 2),
        "negotiated_hz": negotiated_hz,
        "seq": seq,
        "server_ts_ms": server_ts_ms,
        "queue_capacity": queue_capacity,
        "queue_peak": queue_peak,
        "queue_dropped": queue_dropped,
        "records": records,
    }


class AsyncWsClient:
    """외부 의존성 없는 경량 RFC 6455 바이너리/텍스트 WebSocket 클라이언트."""

    def __init__(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter):
        self.reader = reader
        self.writer = writer

    @classmethod
    async def connect(
        cls,
        host: str,
        port: int,
        path: str,
        rcvbuf: int | None = None,
    ) -> "AsyncWsClient":
        reader, writer = await asyncio.open_connection(host, port)
        if rcvbuf is not None:
            sock = writer.get_extra_info("socket")
            if sock is not None:
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, rcvbuf)
        key = base64.b64encode(secrets.token_bytes(16)).decode("ascii")
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        )
        writer.write(req.encode("ascii"))
        await writer.drain()
        header = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), timeout=5.0)
        status_line = header.split(b"\r\n", 1)[0].decode("ascii", errors="replace")
        if "101" not in status_line:
            writer.close()
            await writer.wait_closed()
            raise RuntimeError(f"WebSocket handshake failed: {status_line}")
        expected_accept = base64.b64encode(
            hashlib.sha1((key + WS_GUID).encode("ascii")).digest()
        ).decode("ascii")
        assert expected_accept.encode("ascii") in header
        return cls(reader, writer)

    async def send_text(self, text: str) -> None:
        await self._send_frame(0x1, text.encode("utf-8"))

    async def _send_frame(self, opcode: int, payload: bytes) -> None:
        mask = secrets.token_bytes(4)
        length = len(payload)
        header = bytearray([0x80 | opcode])
        if length < 126:
            header.append(0x80 | length)
        elif length < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack("!H", length))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack("!Q", length))
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.writer.write(bytes(header) + mask + masked)
        await self.writer.drain()

    async def recv_binary(self, timeout: float = 5.0) -> bytes:
        deadline = time.monotonic() + timeout
        while True:
            remaining = max(0.05, deadline - time.monotonic())
            first2 = await asyncio.wait_for(self.reader.readexactly(2), timeout=remaining)
            b0, b1 = first2[0], first2[1]
            opcode = b0 & 0x0F
            masked = bool(b1 & 0x80)
            length = b1 & 0x7F
            if length == 126:
                (length,) = struct.unpack("!H", await self.reader.readexactly(2))
            elif length == 127:
                (length,) = struct.unpack("!Q", await self.reader.readexactly(8))
            mask_key = await self.reader.readexactly(4) if masked else b""
            payload = await self.reader.readexactly(length)
            if masked:
                payload = bytes(b ^ mask_key[i % 4] for i, b in enumerate(payload))
            if opcode == 0x2:
                return payload
            if opcode == 0x9:  # ping -> pong
                await self._send_frame(0xA, payload)
                continue
            if opcode == 0xA:  # pong
                continue
            if opcode == 0x8:  # close
                raise EOFError("WebSocket closed by server")

    async def close(self) -> None:
        try:
            await self._send_frame(0x8, b"")
        except OSError:
            pass
        self.writer.close()
        try:
            await self.writer.wait_closed()
        except OSError:
            pass


class Stage3Env:
    def __init__(self, port: int, catalog: list[dict[str, Any]]):
        self.port = port
        self.base = f"http://127.0.0.1:{port}"
        self.catalog = catalog

    def make_config(
        self,
        protocol: str,
        name: str,
        interval_ms: int = 20,
        timeout_ms: int = 1000,
        port: int = 0,
        count: int = WORDS,
        seed: int = 1,
    ) -> dict[str, Any]:
        interface = "Internal" if protocol == SIM else "Ethernet"
        vendor = next(v for v in self.catalog if v["vendor"] == "Simulator (내장/가상 PLC)")
        for series in vendor["series_list"]:
            for cpu in series["cpus"]:
                for module in cpu["modules"]:
                    if any(
                        c["interface"] == interface and c["protocol"] == protocol
                        for c in module["candidates"]
                    ):
                        return {
                            "schema_version": 2,
                            "name": name,
                            "vendor": vendor["vendor"],
                            "series": series["series"],
                            "cpu": cpu["cpu"],
                            "module": module["module"],
                            "interface": interface,
                            "protocol": protocol,
                            "host": "127.0.0.1",
                            "port": port,
                            "unit_id": UNIT,
                            "address": ADDRESS,
                            "count": count,
                            "read_function": "holding_registers",
                            "poll_interval_ms": interval_ms,
                            "timeout_ms": timeout_ms,
                            "seed": seed,
                        }
        pytest.fail(f"missing candidate for {protocol}")

    async def http(
        self,
        method: str,
        path: str,
        payload: dict[str, Any] | None = None,
        headers: dict[str, str] | None = None,
    ) -> tuple[int, Any]:
        return await asyncio.to_thread(_http_json, method, self.base + path, payload, headers)

    async def acquire_lease(
        self,
        client_id: str = "stage3-owner",
        client_name: str = "Stage3 Tester",
        host_type: str = "browser",
        ttl_ms: int = 15000,
    ) -> tuple[int, Any]:
        return await self.http(
            "POST",
            "/api/lease/acquire",
            {
                "client_id": client_id,
                "client_name": client_name,
                "host_type": host_type,
                "ttl_ms": ttl_ms,
            },
        )


@pytest.fixture
def env(tmp_path):
    exe = shutil.copy2(_find_backend_exe(), tmp_path)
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
        yield Stage3Env(port, catalog)
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


@async_case
async def test_ops_stream_hz_negotiation_and_reconnect_snapshot(env: Stage3Env):
    """OPS-STREAM: 10/30/60Hz 동시 협상, 최초/재접속 FullSnapshot 우선 송신, 런타임 Hz 전환."""
    status, grant = await env.acquire_lease("stream-owner", ttl_ms=30000)
    assert status == 200
    headers = {"X-Lease-Token": grant["token"], "X-Client-Id": "stream-owner"}

    # 잘못된 Hz는 WebSocket 업그레이드 시 400으로 거절해야 한다.
    with pytest.raises(RuntimeError, match="400"):
        await AsyncWsClient.connect("127.0.0.1", env.port, "/api/ws/stream?hz=15")

    # 빠른 시뮬레이터(10ms)를 실행해 60Hz 송신 루프에서 지속적으로 증분이 발생하도록 한다.
    status, _ = await env.http(
        "POST",
        "/api/poll/sim-fast/start",
        env.make_config(SIM, "sim-fast", interval_ms=10, count=8),
        headers=headers,
    )
    assert status == 200

    clients: dict[int, AsyncWsClient] = {}
    try:
        for hz in (10, 30, 60):
            clients[hz] = await AsyncWsClient.connect(
                "127.0.0.1", env.port, f"/api/ws/stream?hz={hz}&client_id=c-{hz}"
            )

        # 최초 프레임은 반드시 FullSnapshot(seq=1)이어야 한다.
        for hz, ws in clients.items():
            first = decode_plcs_frame(await ws.recv_binary())
            assert first["frame_type"] == "full_snapshot"
            assert first["seq"] == 1
            assert first["negotiated_hz"] == hz
            assert first["lease_active"] is True
            assert any(r["id"] == "sim-fast" for r in first["records"])

        # 0.9초 동안 3개 클라이언트의 실제 수신 프레임 수 비교 (독립 주사율 확인).
        async def collect(ws: AsyncWsClient, duration: float) -> list[dict[str, Any]]:
            frames = []
            deadline = time.monotonic() + duration
            while time.monotonic() < deadline:
                remaining = deadline - time.monotonic()
                if remaining <= 0.02:
                    break
                try:
                    raw = await ws.recv_binary(timeout=remaining)
                except asyncio.TimeoutError:
                    break
                frames.append(decode_plcs_frame(raw))
            return frames

        c10, c30, c60 = await asyncio.gather(
            collect(clients[10], 0.9),
            collect(clients[30], 0.9),
            collect(clients[60], 0.9),
        )
        # 시퀀스는 각 클라이언트별로 연속 증가하고 후속 프레임은 Delta여야 한다.
        for hz, batch in ((10, c10), (30, c30), (60, c60)):
            assert len(batch) >= 5, (hz, len(batch))
            seqs = [f["seq"] for f in batch]
            assert seqs == list(range(2, 2 + len(batch))), (hz, seqs[:5])
            assert all(f["negotiated_hz"] == hz for f in batch)
            assert any(f["frame_type"] == "delta" for f in batch)

        assert len(c10) < len(c30) < len(c60), (len(c10), len(c30), len(c60))

        # 런타임 Hz 전환(10 -> 60) + 명시적 FullSnapshot 재동기화 요청
        await clients[10].send_text(json.dumps({"type": "set_hz", "hz": 60}))
        await clients[10].send_text(json.dumps({"type": "request_snapshot"}))
        got_resync = False
        for _ in range(30):
            frame = decode_plcs_frame(await clients[10].recv_binary(timeout=2.0))
            if frame["frame_type"] == "full_snapshot" and frame["negotiated_hz"] == 60:
                got_resync = True
                break
        assert got_resync, "set_hz + request_snapshot 이후 FullSnapshot(60Hz)을 수신하지 못했습니다."

        # 연결 끊김 후 재접속 시 다시 FullSnapshot(seq=1) 최우선 송신 검증
        await clients[30].close()
        reconnected = await AsyncWsClient.connect(
            "127.0.0.1", env.port, "/api/ws/stream?hz=30&client_id=c-30-re"
        )
        clients[30] = reconnected
        first_re = decode_plcs_frame(await reconnected.recv_binary())
        assert first_re["frame_type"] == "full_snapshot"
        assert first_re["seq"] == 1
        assert first_re["negotiated_hz"] == 30
        assert any(r["id"] == "sim-fast" for r in first_re["records"])
    finally:
        for ws in clients.values():
            await ws.close()
        await env.http("POST", "/api/poll/sim-fast/stop", headers=headers)


@async_case
async def test_ops_data_stale_preservation_and_late_reply_isolation_over_binary_ws(env: Stage3Env):
    """OPS-DATA: 단절 시 이전 유효 값·시각 보존, 지연 응답 격리, 새 세션 유효 응답 후 정상 복귀."""
    status, grant = await env.acquire_lease("data-owner", ttl_ms=30000)
    assert status == 200
    headers = {"X-Lease-Token": grant["token"], "X-Client-Id": "data-owner"}

    warm = [0x1111, 0x2222, 0x3333]
    stale_late = [0xDEAD, 0xDEAD, 0xDEAD]
    recovered = [0x4444, 0x5555, 0x6666]
    b_arrived, a_sent, release_b = asyncio.Event(), asyncio.Event(), asyncio.Event()

    async def script(req):
        if req.number == 1:
            await req.reply(warm)
        elif req.number == 2:
            await b_arrived.wait()
            await req.reply(stale_late)
            a_sent.set()
        elif req.number == 3:
            b_arrived.set()
            await release_b.wait()
            await req.reply(recovered)
        else:
            await req.reply(recovered)

    ws = await AsyncWsClient.connect("127.0.0.1", env.port, "/api/ws/stream?hz=60&client_id=data-ws")
    try:
        first_frame = decode_plcs_frame(await ws.recv_binary())
        assert first_frame["frame_type"] == "full_snapshot"

        async with WirePeer(MODBUS, script) as peer:
            status, _ = await env.http(
                "POST",
                "/api/poll/plc-data/start",
                env.make_config(MODBUS, "plc-data", interval_ms=120, timeout_ms=450, port=peer.port),
                headers=headers,
            )
            assert status == 200

            latest: dict[str, Any] = {}

            async def wait_record(predicate, timeout: float = 5.0) -> dict[str, Any]:
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    frame = decode_plcs_frame(await ws.recv_binary(timeout=max(0.1, deadline - time.monotonic())))
                    for rec in frame["records"]:
                        if rec["id"] == "plc-data":
                            latest.update(rec)
                    if latest and predicate(latest):
                        return dict(latest)
                pytest.fail(f"condition not met on binary stream; latest={latest}")

            good1 = await wait_record(lambda r: r["successes"] == 1 and r["quality"] == "good")
            assert good1["last_values"] == warm
            assert good1["last_success_ms"] is not None

            # 타임아웃 및 단절 발생 -> quality=disconnected_stale, 마지막 유효 값·시각 보존
            stale_rec = await wait_record(
                lambda r: r["failures"] >= 1 and r["quality"] == "disconnected_stale"
            )
            assert stale_rec["last_values"] == warm
            assert stale_rec["last_success_ms"] == good1["last_success_ms"]

            # 이전 세션 지연 응답(0xDEAD)이 도착해도 바이너리 상태가 오염되면 안 된다.
            await asyncio.wait_for(a_sent.wait(), timeout=3.0)
            await asyncio.sleep(0.15)
            # 최신 프레임 몇 개를 소비해 지연 응답이 반영되지 않았음을 확인
            for _ in range(5):
                f = decode_plcs_frame(await ws.recv_binary(timeout=1.0))
                for rec in f["records"]:
                    if rec["id"] == "plc-data":
                        latest.update(rec)
            assert latest["last_values"] == warm
            assert latest["last_success_ms"] == good1["last_success_ms"]
            assert latest["quality"] == "disconnected_stale"

            # 새 세션 유효 응답 허용 -> quality=good 복귀 및 새 값/시각 반영
            release_b.set()
            good2 = await wait_record(
                lambda r: r["successes"] >= 2 and r["quality"] == "good" and r["last_values"] == recovered
            )
            assert good2["last_success_ms"] > good1["last_success_ms"]
            await env.http("POST", "/api/poll/plc-data/stop", headers=headers)
    finally:
        await ws.close()


@async_case
async def test_ops_queue_slow_consumer_bounded_without_affecting_fast_clients_or_polling(env: Stage3Env):
    """OPS-QUEUE: 느린 소비자는 큐 상한(cap=4) 내에서 오래된 프레임을 폐기하고 정상 소비자·폴링에 무영향."""
    status, grant = await env.acquire_lease("queue-owner", ttl_ms=30000)
    assert status == 200
    headers = {"X-Lease-Token": grant["token"], "X-Client-Id": "queue-owner"}

    # 대용량 페이로드(4대 * 120워드 = 프레임당 ~2.4KB)를 생성해 느린 TCP 수신자가 즉시 백프레셔를 겪도록 구성
    sim_ids = [f"sim-bulk-{i}" for i in range(4)]
    for i, sid in enumerate(sim_ids):
        st, _ = await env.http(
            "POST",
            f"/api/poll/{sid}/start",
            env.make_config(SIM, sid, interval_ms=10, count=120, seed=i + 1),
            headers=headers,
        )
        assert st == 200

    async def fast_modbus(req):
        await req.reply([10, 20, 30])

    async with WirePeer(MODBUS, fast_modbus) as peer:
        st, _ = await env.http(
            "POST",
            "/api/poll/modbus-steady/start",
            env.make_config(MODBUS, "modbus-steady", interval_ms=25, timeout_ms=1000, port=peer.port),
            headers=headers,
        )
        assert st == 200

        slow_ws = await AsyncWsClient.connect(
            "127.0.0.1", env.port, "/api/ws/stream?hz=60&queue_cap=4&client_id=slow-consumer", rcvbuf=4096
        )
        fast_ws = await AsyncWsClient.connect(
            "127.0.0.1", env.port, "/api/ws/stream?hz=30&queue_cap=16&client_id=fast-consumer"
        )
        try:
            # 최초 FullSnapshot만 수신 후 slow_ws는 소켓 읽기를 완전히 중단한다.
            slow_first = decode_plcs_frame(await slow_ws.recv_binary())
            fast_first = decode_plcs_frame(await fast_ws.recv_binary())
            assert slow_first["frame_type"] == "full_snapshot"
            assert fast_first["frame_type"] == "full_snapshot"

            # 1.8초 동안 fast_ws만 정상 소비 + Modbus PLC 폴링 지속
            fast_frames = 0
            reads_before = len(peer.reads)
            deadline = time.monotonic() + 1.8
            while time.monotonic() < deadline:
                f = decode_plcs_frame(await fast_ws.recv_binary(timeout=1.0))
                fast_frames += 1
                assert f["queue_dropped"] == 0

            reads_during = len(peer.reads) - reads_before
            assert fast_frames >= 30, f"fast consumer stalled: {fast_frames}"
            assert reads_during >= 30, f"PLC polling stalled during slow consumer: {reads_during}"

            st, stats = await env.http("GET", "/api/stream/stats")
            assert st == 200
            by_cid = {s["client_id"]: s for s in stats["clients"]}
            slow_q = by_cid["slow-consumer"]["queue"]
            fast_q = by_cid["fast-consumer"]["queue"]
            assert slow_q["capacity"] == 4
            assert slow_q["peak"] <= 4
            assert slow_q["depth"] <= 4
            assert slow_q["dropped"] > 0, f"expected bounded drops on slow consumer: {slow_q}"
            assert fast_q["dropped"] == 0

            # 느린 소비자가 다시 읽기 시작하면 폐기 지표가 반영된 최신 FullSnapshot으로 복구되어야 한다.
            saw_recovered_snapshot = False
            recover_deadline = time.monotonic() + 3.0
            while time.monotonic() < recover_deadline:
                f = decode_plcs_frame(await slow_ws.recv_binary(timeout=1.0))
                if f["frame_type"] == "full_snapshot" and f["queue_dropped"] > 0:
                    saw_recovered_snapshot = True
                    assert f["queue_peak"] <= 4
                    break
            assert saw_recovered_snapshot, "느린 소비자 재개 후 FullSnapshot 복구 프레임을 받지 못했습니다."
        finally:
            await slow_ws.close()
            await fast_ws.close()
            await env.http("POST", "/api/poll/modbus-steady/stop", headers=headers)
            for sid in sim_ids:
                await env.http("POST", f"/api/poll/{sid}/stop", headers=headers)


@async_case
async def test_ops_lease_exclusivity_block_before_wire_ttl_and_takeover(env: Stage3Env):
    """OPS-LEASE: 동시 경합 1명 승인, 비소유 TCP 송신 전 차단, TTL 만료 재획득, 관리자 강제 인계."""
    # 1. Lease 미보유 상태에서 제어 요청은 403으로 송신 전 차단된다.
    async def guarded_peer(req):
        await req.reply([101, 202, 303])

    async with WirePeer(MODBUS, guarded_peer) as peer:
        cfg = env.make_config(MODBUS, "guarded", interval_ms=50, timeout_ms=500, port=peer.port)
        st, body = await env.http("POST", "/api/poll/guarded/start", cfg)
        assert st == 403 and body["code"] == "lease_required"
        st, body = await env.http(
            "POST",
            "/api/plc/test-write",
            {"host": "127.0.0.1", "port": peer.port, "unit_id": UNIT, "timeout_ms": 500, "address": 0, "value": 1},
        )
        assert st == 403 and body["code"] == "lease_required"
        assert len(peer.reads) == 0, "비보유 제어 요청이 PLC 소켓까지 도달했습니다."

        # 2. 웹/앱 6개 클라이언트 동시 Lease 획득 경합 -> 정확히 1명만 200, 나머지 5명은 423 Locked
        contenders = [
            ("web-1", "browser"),
            ("web-2", "browser"),
            ("tauri-1", "tauri"),
            ("tauri-2", "tauri"),
            ("web-3", "browser"),
            ("tauri-3", "tauri"),
        ]
        results = await asyncio.gather(
            *(env.acquire_lease(cid, f"Op-{cid}", htype, ttl_ms=10000) for cid, htype in contenders)
        )
        winners = [(cid, res) for (cid, _), (code, res) in zip(contenders, results) if code == 200]
        losers = [(cid, code, res) for (cid, _), (code, res) in zip(contenders, results) if code != 200]
        assert len(winners) == 1
        assert len(losers) == 5
        winner_id, winner_grant = winners[0]
        for _, code, body in losers:
            assert code == 423 and body["code"] == "lease_locked"
            assert body["holder"]["holder_id"] == winner_id

        # 3. 타 클라이언트(잘못된 토큰) 제어 시도 -> 423 Locked, PLC 소켓 송신 0건
        bad_headers = {"X-Lease-Token": "invalid-token", "X-Client-Id": "intruder"}
        for path, payload in (
            ("/api/poll/guarded/start", cfg),
            ("/api/poll/guarded/stop", None),
            ("/api/poll/guarded/reset", None),
            (
                "/api/plc/test-write",
                {"host": "127.0.0.1", "port": peer.port, "unit_id": UNIT, "timeout_ms": 500, "address": 0, "value": 7},
            ),
        ):
            st, body = await env.http("POST", path, payload, headers=bad_headers)
            assert st == 423 and body["holder"]["holder_id"] == winner_id
        assert len(peer.reads) == 0, "비소유자 요청이 PLC TCP 계층에 도달했습니다."

        # 4. 소유자 토큰으로 시작 -> 리셋 -> 중지 정상 동작
        owner_headers = {"X-Lease-Token": winner_grant["token"], "X-Client-Id": winner_id}
        st, snap = await env.http("POST", "/api/poll/guarded/start", cfg, headers=owner_headers)
        assert st == 200 and snap["running"] is True
        await asyncio.sleep(0.12)
        st, reset_snap = await env.http("POST", "/api/poll/guarded/reset", headers=owner_headers)
        assert st == 200 and reset_snap["running"] is True
        st, stop_snap = await env.http("POST", "/api/poll/guarded/stop", headers=owner_headers)
        assert st == 200 and stop_snap["running"] is False

        # 5. 관리자 강제 인계(Takeover): force=False는 403 거절, force=True는 epoch 증가 및 이전 토큰 즉시 무효화
        st, _ = await env.http(
            "POST",
            "/api/lease/takeover",
            {"client_id": "admin-desk", "client_name": "관리자", "host_type": "tauri", "force": False},
        )
        assert st == 403

        st, tk = await env.http(
            "POST",
            "/api/lease/takeover",
            {
                "client_id": "admin-desk",
                "client_name": "관리자",
                "host_type": "tauri",
                "reason": "긴급 설비 점검",
                "force": True,
                "ttl_ms": 600,
            },
        )
        assert st == 200
        assert tk["previous_holder"] == winner_id
        assert tk["status"]["holder_id"] == "admin-desk"
        assert tk["status"]["epoch"] == winner_grant["status"]["epoch"] + 1

        # 이전 소유자의 토큰은 즉시 423으로 차단되어야 한다.
        st, body = await env.http("POST", "/api/poll/guarded/start", cfg, headers=owner_headers)
        assert st == 423 and body["holder"]["holder_id"] == "admin-desk"

        # 6. TTL(600ms) 만료 후 관리자 토큰 무효화 및 새 클라이언트 정상 획득
        await asyncio.sleep(0.75)
        admin_headers = {"X-Lease-Token": tk["token"], "X-Client-Id": "admin-desk"}
        st, body = await env.http("POST", "/api/poll/guarded/start", cfg, headers=admin_headers)
        assert st == 403 and body["code"] == "lease_expired"

        st, fresh = await env.acquire_lease("successor", "후임 운영자", "browser", ttl_ms=5000)
        assert st == 200 and fresh["status"]["holder_id"] == "successor"

        # 감사 로그에 acquired / acquire_rejected / control_rejected / takeover / expired 이력이 남아 있어야 한다.
        st, status_view = await env.http("GET", "/api/lease")
        assert st == 200
        kinds = {ev["kind"] for ev in status_view["recent_events"]}
        assert {"acquired", "acquire_rejected", "control_rejected", "takeover", "expired"}.issubset(kinds), kinds
