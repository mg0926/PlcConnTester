"""OPS-POLL, COMM-01~03 및 시드 재현성을 공개 REST와 실제 루프백 소켓으로 검증한다."""

import asyncio
import os
import shutil
import socket
import statistics
import subprocess
import time
from contextlib import AsyncExitStack
from functools import wraps

import pytest

from backend_test_support import _find_backend_exe, _http_json, _wait_for_port
from poll_wire_peer import ADDRESS, UNIT, WORDS, WirePeer


MODBUS = "Modbus TCP"
MC = "MC"
SIM = "Seeded simulator"


def async_case(fn):
    """Keep asyncio proxies and their clocks on one event loop, without a pytest plugin."""
    @wraps(fn)
    def run(*args, **kwargs):
        return asyncio.run(fn(*args, **kwargs))
    return run


class PollApi:
    def __init__(self, base, catalog, lease_token: str, client_id: str):
        self.base = base
        self.catalog = catalog
        self.lease_headers = {"X-Lease-Token": lease_token, "X-Client-Id": client_id}

    def config(self, protocol, name, interval, timeout, port=0, seed=1):
        vendor_name = "Mitsubishi Electric" if protocol == MC else "Simulator (내장/가상 PLC)"
        interface = "Internal" if protocol == SIM else "Ethernet"
        vendor = next(v for v in self.catalog if v["vendor"] == vendor_name)
        for series in vendor["series_list"]:
            if protocol == MC and not series["series"].startswith("MELSEC-Q / L / QnA (Ethernet)"):
                continue
            for cpu in series["cpus"]:
                for module in cpu["modules"]:
                    if any(c["interface"] == interface and c["protocol"] == protocol
                           for c in module["candidates"]):
                        return {
                            "schema_version": 2, "name": name, "vendor": vendor_name,
                            "series": series["series"], "cpu": cpu["cpu"], "module": module["module"],
                            "interface": interface, "protocol": protocol, "host": "127.0.0.1",
                            "port": port, "unit_id": UNIT, "address": ADDRESS, "count": WORDS,
                            "read_function": "holding_registers", "poll_interval_ms": interval,
                            "timeout_ms": timeout, "seed": seed,
                        }
        pytest.fail(f"{vendor_name}: missing {interface}/{protocol} catalog candidate")

    async def call(self, method, path, body=None):
        headers = self.lease_headers if method == "POST" else None
        status, result = await asyncio.to_thread(_http_json, method, self.base + path, body, headers)
        assert status == 200, (method, path, status, result)
        return result

    async def start(self, key, cfg):
        snap = await self.call("POST", f"/api/poll/{key}/start", cfg)
        assert (snap["id"], snap["name"], snap["protocol"]) == (key, cfg["name"], cfg["protocol"])
        assert snap["running"] and snap["poll_interval_ms"] == cfg["poll_interval_ms"]
        return snap

    async def stop(self, key):
        snap = await self.call("POST", f"/api/poll/{key}/stop")
        assert snap["id"] == key and snap["phase"] == "stopped" and not snap["running"]
        return snap

    async def all(self):
        snapshots = await self.call("GET", "/api/poll")
        assert isinstance(snapshots, list)
        by_id = {snap["id"]: snap for snap in snapshots}
        assert len(by_id) == len(snapshots)
        return by_id

    async def until(self, key, predicate, timeout=4):
        deadline = time.monotonic() + timeout
        while True:
            snap = (await self.all())[key]
            if predicate(snap):
                return snap
            assert time.monotonic() < deadline, (key, snap)
            await asyncio.sleep(.018)


@pytest.fixture
def api(tmp_path):
    # A dedicated process per test gives independent IDs/counters. Running a copy
    # also leaves the Rust build output unlocked on Windows if another build finishes.
    exe = shutil.copy2(_find_backend_exe(), tmp_path)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [exe], cwd=tmp_path, env={**os.environ, "PLC_TESTER_BIND": f"127.0.0.1:{port}"}
    )
    try:
        _wait_for_port("127.0.0.1", port)
        status, catalog = _http_json("GET", base + "/api/catalog")
        assert status == 200
        status, grant = _http_json(
            "POST",
            base + "/api/lease/acquire",
            {"client_id": "poll-acceptance", "client_name": "pytest", "host_type": "browser", "ttl_ms": 60000},
        )
        assert status == 200 and grant["token"]
        yield PollApi(base, catalog, grant["token"], "poll-acceptance")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def healthy_replies(interval, values):
    async def respond(req):
        # Every fourth response spans a complete poll period. A timer that starts
        # reads without waiting for the outstanding reply will be visible on the wire.
        await asyncio.sleep((interval + 30 if req.number % 4 == 0 else 3) / 1000)
        await req.reply(values)
    return respond


def check_progress(peer, interval_ms, outage_start, recovery, retry_windows):
    stamps = [r.at for r in peer.reads if outage_start <= r.at <= recovery]
    # Include window edges: a stalled PLC cannot pass by resuming just before recovery.
    gaps = [b - a for a, b in zip([outage_start, *stamps], [*stamps, recovery])]
    period = interval_ms / 1000
    assert len(stamps) >= (recovery - outage_start) / (period * 2 + .10)
    assert max(gaps) <= max(.35, period * 2 + .24), (interval_ms, gaps)
    assert all(any(a <= t <= b for t in stamps) for a, b in retry_windows)
    # Check typical cadence separately from tolerated scheduler outliers.
    median = statistics.median(b - a for a, b in zip(stamps, stamps[1:]))
    assert period * .75 <= median <= period * 2 + .085, (interval_ms, median)
    return median


@async_case
async def test_ops_poll_five_loopback_clients(api):
    intervals = [10, 20, 100, 180]
    warm, recovered = [0x1001, 0x2002, 0x3003], [0x4004, 0x5005, 0x6006]
    timeout_ms = 650

    async def fault_script(req):
        if req.number == 2:
            await asyncio.sleep(timeout_ms / 1000 + .12)  # delayed beyond deadline, then disconnect
        if req.number in {2, 3, 4, 6}:
            req.writer.close()
        else:
            await req.reply(warm if req.number == 1 else recovered)

    async with AsyncExitStack() as peers:
        healthy = {}
        values = {}
        for i, interval in enumerate(intervals):
            key = f"healthy-{i}"
            values[key] = [1000 * (i + 1) + j for j in range(WORDS)]
            peer = await peers.enter_async_context(WirePeer(MODBUS, healthy_replies(interval, values[key])))
            healthy[key] = peer
            await api.start(key, api.config(MODBUS, key, interval, 1500, peer.port))
        fault = await peers.enter_async_context(WirePeer(MODBUS, fault_script))
        await api.start("fault", api.config(MODBUS, "fault", 150, timeout_ms, fault.port))
        first = await api.until("fault", lambda s: s["successes"] == 1)
        assert first["last_values"] == warm and isinstance(first["last_success_ms"], int)
        before = await api.all()
        assert set(before) == {*healthy, "fault"}

        for failures, delay in enumerate([500, 1000, 3000], 1):
            snap = await api.until("fault", lambda s: s["phase"] == "backoff" and s["failures"] == failures)
            assert snap["backoff_ms"] == delay and snap["running"]
            assert snap["successes"] == 1 and not snap["last"]["read_succeeded"]
            assert (snap["last_values"], snap["last_success_ms"]) == (warm, first["last_success_ms"])

        fresh = await api.until("fault", lambda s: s["successes"] == 2 and s["phase"] == "polling", 5)
        assert fresh["failures"] == 3 and fresh["backoff_ms"] == 0
        assert fresh["last_values"] == recovered and fresh["last_success_ms"] > first["last_success_ms"]
        after = await api.all()
        # The next disconnect must start at 500 ms, not retain the 3-second penalty.
        reset = await api.until("fault", lambda s: s["phase"] == "backoff" and s["failures"] == 4)
        assert reset["backoff_ms"] == 500 and reset["last_values"] == recovered
        assert reset["last_success_ms"] == fresh["last_success_ms"]
        await api.until("fault", lambda s: s["successes"] >= 3)

        reads = fault.reads
        # Check *actual* retry times, not just the durations reported in JSON.
        for idx, delay in ((1, .5), (2, 1), (3, 3), (5, .5)):
            failed_at = reads[idx].at + (timeout_ms / 1000 if idx == 1 else 0)
            elapsed = reads[idx + 1].at - failed_at
            assert delay - .055 <= elapsed <= delay + .42, (idx, delay, elapsed)
            assert reads[idx + 1].session != reads[idx].session

        windows = [(reads[i].at, reads[i + 1].at) for i in (1, 2, 3)]
        windows.append((reads[1].at, reads[1].at + timeout_ms / 1000))
        medians = []
        for (key, peer), interval in zip(healthy.items(), intervals):
            assert after[key]["successes"] > before[key]["successes"]
            assert after[key]["running"] and after[key]["failures"] == 0
            assert after[key]["last_values"] == values[key]
            medians.append(check_progress(peer, interval, reads[1].at, reads[4].at, windows))
        assert max(medians[:2]) < min(medians[2:])
        assert all(p.peak_in_flight == 1 for p in [fault, *healthy.values()])
        for key in ["fault", *healthy]:
            await api.stop(key)
        stopped = await api.all()
        assert all(not s["running"] and s["phase"] == "stopped" for s in stopped.values())
        for key, peer in healthy.items():
            # One whole block per completed poll, plus at most the read cancelled by stop.
            assert stopped[key]["successes"] <= len(peer.reads) <= stopped[key]["successes"] + 1


@pytest.mark.parametrize("protocol", [MODBUS, MC])
@async_case
async def test_wire_late_reply_isolated_from_reconnected_request(api, protocol):
    """COMM-01~03: A expires; after B arrives, send stale A on A's socket, then valid B."""
    warm, stale, valid = [0x12AB, 0xCD34, 0xFF00], [0xDEAD, 0xDEAD, 0xDEAD], [1, 0xABCD, 0x8001]
    b_arrived, a_sent, release_b = asyncio.Event(), asyncio.Event(), asyncio.Event()

    async def respond(req):
        if req.number == 1:
            await req.reply(warm)
        elif req.number == 2:  # A: still holding the old socket after its deadline
            await b_arrived.wait()
            await req.reply(stale)
            a_sent.set()
        elif req.number == 3:  # B: deliberately remain pending while stale A is sent
            b_arrived.set()
            await release_b.wait()
            await req.reply(valid)
        else:
            await req.reply(valid)

    async with WirePeer(protocol, respond) as peer:
        key = "wire"
        await api.start(key, api.config(protocol, key, 250, 700, peer.port))
        one = await api.until(key, lambda s: s["successes"] == 1 and s["failures"] == 0)
        assert one["last_values"] == warm
        assert bytes.fromhex(one["last"]["raw_tx_hex"]) == peer.reads[0].frame
        assert bytes.fromhex(one["last"]["raw_rx_hex"]) == peer.reads[0].response(warm)
        timeout = await api.until(key, lambda s: s["failures"] == 1 and s["phase"] == "backoff")
        assert timeout["successes"] == 1 and timeout["last_values"] == warm
        assert timeout["last"]["connected"] and not timeout["last"]["protocol_responded"]
        assert not timeout["last"]["read_succeeded"] and timeout["last"]["values"] == []
        assert timeout["last_success_ms"] == one["last_success_ms"]
        await asyncio.wait_for(a_sent.wait(), 3)
        assert len(peer.reads) == 3
        _, a, b = peer.reads
        assert a.session != b.session
        assert b.at - a.at >= .700 + .500 - .055  # A's deadline plus the first retry delay
        between = (await api.all())[key]
        assert (between["successes"], between["failures"], between["last_values"]) == (1, 1, warm)
        assert between["last_success_ms"] == one["last_success_ms"]
        release_b.set()
        good = await api.until(key, lambda s: s["successes"] == 2)
        assert good["failures"] == 1 and good["last_values"] == valid
        assert good["last_success_ms"] > timeout["last_success_ms"]
        assert all(good["last"][k] for k in ("connected", "protocol_responded", "read_succeeded"))
        assert bytes.fromhex(good["last"]["raw_tx_hex"]) == b.frame
        assert bytes.fromhex(good["last"]["raw_rx_hex"]) == b.response(valid)
        stopped = await api.stop(key)
        assert (stopped["successes"], stopped["failures"]) == (2, 1)


@pytest.mark.parametrize("protocol", [MODBUS, MC])
@async_case
async def test_wire_deadline_covers_header_and_body_together(api, protocol):
    """A timely header must not give the late data a new timeout budget."""
    header_len = 7 if protocol == MODBUS else 9
    words = [0xAA55, 0x0080, 0xFFFE]
    sent = asyncio.Event()

    async def fragmented(req):
        frame = req.response(words)
        await asyncio.sleep(.30)
        req.writer.write(frame[:header_len])
        await req.writer.drain()
        await asyncio.sleep(.30)
        req.writer.write(frame[header_len:])
        await req.writer.drain()
        sent.set()

    async with WirePeer(protocol, fragmented) as peer:
        cfg = api.config(protocol, "fragmented", 100, 450, peer.port)
        result = await api.call("POST", "/api/plc/test-read", cfg)
        await asyncio.wait_for(sent.wait(), 2)
        assert len(peer.reads) == 1
        assert result["connected"] and not result["protocol_responded"] and not result["read_succeeded"]
        assert result["values"] == [] and result["error"]
        assert bytes.fromhex(result["raw_rx_hex"]) == peer.reads[0].response(words)[:header_len]


@async_case
async def test_seeded_simulator_replays_after_stop(api):
    key = "seeded"

    async def run(seed):
        await api.start(key, api.config(SIM, key, 250, 1000, seed=seed))
        series = []
        for n in range(1, 5):
            snap = await api.until(key, lambda s: s["successes"] >= n)
            assert snap["successes"] == n and snap["failures"] == 0
            assert snap["last"]["read_succeeded"] and snap["last_values"] == snap["last"]["values"]
            assert len(snap["last_values"]) == WORDS
            series.append((snap["request_id"], snap["last_values"]))
        stopped = await api.stop(key)
        assert stopped["successes"] == 4 and stopped["last_values"] == series[-1][1]
        assert stopped["logs"] and stopped["logs_dropped"] >= 0
        assert all(isinstance(e["at_ms"], int) and isinstance(e["request_id"], int)
                   and isinstance(e["message"], str) for e in stopped["logs"])
        return series

    first = await run(0xFFFFFFFE)
    assert len({tuple(values) for _, values in first}) > 1
    assert await run(0xFFFFFFFE) == first
    assert [v for _, v in await run(3)] != [v for _, v in first]
