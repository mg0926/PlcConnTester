"""가상 Modbus TCP PLC 서버(scripts/mock_plc_server.py) 대상 자동화 테스트."""

from __future__ import annotations

import socket
import subprocess
import sys
import time
from pathlib import Path

import pytest
from pymodbus.client import ModbusTcpClient

ROOT_DIR = Path(__file__).resolve().parents[1]
MOCK_SERVER_SCRIPT = ROOT_DIR / "scripts" / "mock_plc_server.py"


def _wait_for_port(host: str, port: int, timeout: float = 5.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((host, port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.1)
    raise TimeoutError(f"가상 PLC 서버({host}:{port})가 {timeout}초 내에 열리지 않았습니다.")


def _start_mock_server(port: int, delay: float = 0.0) -> subprocess.Popen[str]:
    cmd = [
        sys.executable,
        str(MOCK_SERVER_SCRIPT),
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
    ]
    if delay > 0:
        cmd.extend(["--delay", str(delay)])
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    _wait_for_port("127.0.0.1", port)
    return proc


def test_modbus_connect_read_and_write() -> None:
    """연결, 초기 코일/홀딩 레지스터 읽기, 레지스터 쓰기 및 재읽기를 검증한다."""
    port = 15020
    proc = _start_mock_server(port=port)
    client = ModbusTcpClient("127.0.0.1", port=port, timeout=2.0)
    try:
        assert client.connect(), "가상 PLC 서버 연결 실패"

        coils = client.read_coils(address=0, count=5)
        assert not coils.isError()
        assert coils.bits[:5] == [True, False, True, False, True]

        regs = client.read_holding_registers(address=0, count=5)
        assert not regs.isError()
        assert regs.registers == [100, 200, 300, 400, 500]

        write_res = client.write_register(address=0, value=777)
        assert not write_res.isError()

        updated = client.read_holding_registers(address=0, count=1)
        assert not updated.isError()
        assert updated.registers == [777]
    finally:
        client.close()
        proc.terminate()
        proc.wait(timeout=5)


def test_modbus_timeout_handling() -> None:
    """강제 지연 서버에서 클라이언트 타임아웃이 정상 발생하는지 검증한다."""
    port = 15021
    proc = _start_mock_server(port=port, delay=1.5)
    client = ModbusTcpClient("127.0.0.1", port=port, timeout=0.3, retries=0)
    try:
        assert client.connect(), "지연 프록시 서버 연결 실패"
        with pytest.raises(Exception):
            result = client.read_holding_registers(address=0, count=1)
            if result.isError():
                raise TimeoutError("Modbus timeout error response")
    finally:
        client.close()
        proc.terminate()
        proc.wait(timeout=5)
