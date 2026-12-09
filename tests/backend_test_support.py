"""실제 백엔드 실행 파일을 대상으로 하는 HTTP 통합 테스트 공통 도구."""

import json
import os
import socket
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


ROOT_DIR = Path(__file__).resolve().parents[1]


def _wait_for_port(host: str, port: int, timeout: float = 10.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((host, port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.1)
    raise TimeoutError(f"{host}:{port}가 {timeout}초 내에 열리지 않았습니다.")


def _http_json(
    method: str,
    url: str,
    payload: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
) -> tuple[int, Any]:
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    req_headers: dict[str, str] = {}
    if data is not None:
        req_headers["Content-Type"] = "application/json"
    if headers:
        req_headers.update(headers)
    req = urllib.request.Request(url, data=data, method=method, headers=req_headers)
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        with err:
            body = err.read().decode("utf-8", errors="replace")
            try:
                return err.code, json.loads(body)
            except json.JSONDecodeError:
                return err.code, body


def _find_backend_exe() -> Path:
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT_DIR / "backend" / "target")
    target = os.environ.get("CARGO_BUILD_TARGET", "")
    filename = "plc-conn-tester-backend" + (".exe" if os.name == "nt" else "")
    exe = target_dir / target / "debug" / filename
    if not exe.is_file():
        raise FileNotFoundError(f"먼저 backend를 cargo build로 빌드하세요: {exe}")
    return exe.resolve()
