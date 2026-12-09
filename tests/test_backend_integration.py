"""Rust 백엔드 + 가상 Modbus TCP PLC 시뮬레이터 End-to-End 통합 테스트."""

from __future__ import annotations

import json
import os
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

ROOT_DIR = Path(__file__).resolve().parents[1]
MOCK_SERVER_SCRIPT = ROOT_DIR / "scripts" / "mock_plc_server.py"
BACKEND_DIR = ROOT_DIR / "backend"


def _wait_for_port(host: str, port: int, timeout: float = 10.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((host, port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.1)
    raise TimeoutError(f"{host}:{port}가 {timeout}초 내에 열리지 않았습니다.")


def _http_json(method: str, url: str, payload: dict[str, Any] | None = None) -> tuple[int, Any]:
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    headers = {"Content-Type": "application/json"} if data is not None else {}
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        return err.code, json.loads(err.read().decode("utf-8"))


def _find_backend_exe() -> Path:
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or BACKEND_DIR / "target")
    target = os.environ.get("CARGO_BUILD_TARGET", "")
    filename = "plc-conn-tester-backend" + (".exe" if os.name == "nt" else "")
    exe = target_dir / target / "debug" / filename
    if not exe.is_file():
        raise FileNotFoundError(f"먼저 backend를 cargo build로 빌드하세요: {exe}")
    return exe.resolve()


def test_backend_end_to_end_with_mock_plc(tmp_path: Path) -> None:
    """카탈로그 조회, 설정 저장/복구, 가상 PLC 읽기/쓰기/타임아웃 3단계 판정을 검증한다."""
    plc_port = 15030
    delay_plc_port = 15031
    api_port = 13001
    api_base = f"http://127.0.0.1:{api_port}"

    backend_exe = _find_backend_exe()
    mock_ok = subprocess.Popen(
        [sys.executable, str(MOCK_SERVER_SCRIPT), "--host", "127.0.0.1", "--port", str(plc_port)],
    )
    mock_delay = subprocess.Popen(
        [
            sys.executable,
            str(MOCK_SERVER_SCRIPT),
            "--host",
            "127.0.0.1",
            "--port",
            str(delay_plc_port),
            "--delay",
            "1.2",
        ],
    )

    env = os.environ.copy()
    env["PLC_TESTER_BIND"] = f"127.0.0.1:{api_port}"
    backend_proc = subprocess.Popen(
        [str(backend_exe)],
        cwd=str(ROOT_DIR),
        env=env,
    )

    try:
        _wait_for_port("127.0.0.1", plc_port)
        _wait_for_port("127.0.0.1", delay_plc_port)
        _wait_for_port("127.0.0.1", api_port)

        # 1. 카탈로그 조회
        status, catalog = _http_json("GET", f"{api_base}/api/catalog")
        assert status == 200
        assert len(catalog) == 23
        simulator = catalog[0]
        series = simulator["series_list"][0]
        cpu = series["cpus"][0]
        module = cpu["modules"][0]
        candidate = module["candidates"][0]
        selection = {
            "vendor": simulator["vendor"], "series": series["series"], "cpu": cpu["cpu"],
            "module": module["module"], "interface": candidate["interface"],
            "protocol": candidate["protocol"],
        }
        status, result = _http_json("POST", f"{api_base}/api/catalog/validate", selection)
        assert status == 200 and result == candidate
        status, result = _http_json(
            "POST", f"{api_base}/api/catalog/validate", {**selection, "module": "Cnet"}
        )
        assert status == 400 and result["error"]

        # 2. 설정 원자적 저장 + 불러오기 + 손상 시 .bak 자동 복구
        cfg_file = tmp_path / "plc_test.json"
        cfg_a = {
            "schema_version": 1,
            "name": "설정 A",
            "vendor": "Simulator (내장/가상 PLC)",
            "series": "Mock Modbus TCP Server",
            "cpu_or_module": "mock_plc_server.py",
            "interface": "Ethernet",
            "protocol": "Modbus TCP",
            "host": "127.0.0.1",
            "port": plc_port,
            "unit_id": 1,
            "timeout_ms": 2000,
            "read_function": "holding_registers",
            "address": 0,
            "count": 5,
        }
        status, _ = _http_json(
            "POST", f"{api_base}/api/config/save", {"path": str(cfg_file), "config": cfg_a}
        )
        assert status == 200

        cfg_b = {**cfg_a, "name": "설정 B"}
        status, normalized = _http_json("POST", f"{api_base}/api/config/validate", cfg_a)
        assert status == 200 and normalized["schema_version"] == 2
        assert all(normalized[key] == value for key, value in selection.items())
        original_bytes = cfg_file.read_bytes()
        for invalid in [{"host": "127.1.2.999"}, {"port": 0}, {"port": 65536},
                        {"address": 65535, "count": 2}, {"cpu": "다른 CPU"}]:
            status, failed = _http_json("POST", f"{api_base}/api/config/save", {
                "path": str(cfg_file), "config": {**normalized, **invalid}
            })
            assert 400 <= status < 500 and failed["error"]
            assert cfg_file.read_bytes() == original_bytes
        status, _ = _http_json(
            "POST", f"{api_base}/api/config/save", {"path": str(cfg_file), "config": cfg_b}
        )
        assert status == 200

        # 본문 손상 후 불러오기 → .bak(설정 A) 자동 복구 확인
        cfg_file.write_text("{ broken json", encoding="utf-8")
        status, loaded = _http_json("POST", f"{api_base}/api/config/load", {"path": str(cfg_file)})
        assert status == 200
        assert loaded["recovered_from_backup"] is True
        assert loaded["recovery_reason"]
        assert loaded["config"] == normalized
        assert cfg_file.read_bytes() == original_bytes
        status, reopened = _http_json("POST", f"{api_base}/api/config/load", {"path": str(cfg_file)})
        assert status == 200 and not reopened["recovered_from_backup"]

        # Windows 편집기가 쓴 UTF-8 BOM도 허용하되 파일 열기로 v1 원본을 변경하지 않는다.
        legacy = tmp_path / "legacy.json"
        legacy.write_text(json.dumps(cfg_a), encoding="utf-8-sig")
        status, imported = _http_json("POST", f"{api_base}/api/config/load", {"path": str(legacy)})
        assert status == 200 and imported["config"] == normalized
        assert json.loads(legacy.read_text(encoding="utf-8-sig")) == cfg_a

        # 더 최신 버전의 유효 파일을 손상으로 오판해 구형 백업으로 덮어쓰면 안 된다.
        future = tmp_path / "future.toml"
        future.write_bytes(b"schema_version = 3\n[device]\nid = 1\n")
        previous = tmp_path / "future.toml.bak"
        status, _ = _http_json("POST", f"{api_base}/api/config/save", {
            "path": str(tmp_path / "old.toml"), "config": normalized
        })
        assert status == 200
        previous.write_bytes((tmp_path / "old.toml").read_bytes())
        before = (future.read_bytes(), previous.read_bytes())
        for action, args in [("load", {}), ("save", {"config": normalized})]:
            status, failed = _http_json("POST", f"{api_base}/api/config/{action}",
                                        {"path": str(future), **args})
            assert status == 400 and "스키마 버전" in failed["error"]
            assert (future.read_bytes(), previous.read_bytes()) == before

        # 3. 정상 읽기 (3단계 모두 True)
        status, read_res = _http_json("POST", f"{api_base}/api/plc/test-read", reopened["config"])
        assert status == 200
        assert read_res["connected"] is True
        assert read_res["protocol_responded"] is True
        assert read_res["read_succeeded"] is True
        assert read_res["values"] == [100, 200, 300, 400, 500]

        # 카탈로그 후보라고 해서 다른 프로토콜에 Modbus 프레임을 보내면 안 된다.
        serial_cfg = {**cfg_a, "vendor": "LS ELECTRIC", "series": "XGB + Cnet",
                      "cpu_or_module": "Cnet", "interface": "Serial", "protocol": "Modbus RTU"}
        status, unsupported = _http_json("POST", f"{api_base}/api/plc/test-read", serial_cfg)
        assert status == 400
        assert "Modbus TCP" in unsupported["error"]

        # 4. 쓰기 후 재읽기
        status, write_res = _http_json(
            "POST",
            f"{api_base}/api/plc/test-write",
            {
                "host": "127.0.0.1",
                "port": plc_port,
                "unit_id": 1,
                "timeout_ms": 2000,
                "address": 0,
                "value": 888,
            },
        )
        assert status == 200
        assert write_res["read_succeeded"] is True

        status, read_after = _http_json("POST", f"{api_base}/api/plc/test-read", {**cfg_a, "count": 1})
        assert status == 200
        assert read_after["values"] == [888]

        # 5. 타임아웃 3단계 분리 판정 (연결=True, 프로토콜 응답=False, 읽기=False)
        cfg_timeout = {**cfg_a, "port": delay_plc_port, "timeout_ms": 300}
        status, timeout_res = _http_json("POST", f"{api_base}/api/plc/test-read", cfg_timeout)
        assert status == 200
        assert timeout_res["connected"] is True
        assert timeout_res["protocol_responded"] is False
        assert timeout_res["read_succeeded"] is False
    finally:
        for p in (backend_proc, mock_ok, mock_delay):
            p.terminate()
            try:
                p.wait(timeout=5)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
