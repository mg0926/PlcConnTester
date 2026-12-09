"""로컬 가상 Modbus TCP PLC 시뮬레이터.

실물 PLC 장비 없이 PC 한 대로 연결, 코일/홀딩 레지스터 읽기·쓰기,
강제 응답 지연(타임아웃) 및 연결 끊김 예외 상황을 테스트할 수 있습니다.

실행 방법:
    # 1. 기본 실행 (127.0.0.1:5020 대기)
    python scripts/mock_plc_server.py

    # 2. 포트 및 지연 시간(타임아웃 테스트) 지정
    python scripts/mock_plc_server.py --host 127.0.0.1 --port 5021 --delay 2.5

    # 3. N회 요청 후 강제 연결 끊김 시뮬레이션
    python scripts/mock_plc_server.py --port 5022 --drop-after 1
"""

from __future__ import annotations

import argparse
import asyncio
import logging
from typing import Any

from pymodbus.server import StartAsyncTcpServer
from pymodbus.simulator import DataType, SimData, SimDevice

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
)
logger = logging.getLogger("mock_plc_server")

# 테스트용 초기값
# - Coils (0x0000 ~ 0x0009): [True, False, True, False, ...]
# - Holding Registers (0x0000 ~ 0x0009): [100, 200, 300, 400, 500, 600, 700, 800, 900, 1000]
DEFAULT_COILS = [True, False, True, False, True, False, False, False, False, False]
DEFAULT_HOLDING_REGISTERS = [100, 200, 300, 400, 500, 600, 700, 800, 900, 1000]


def create_server_context() -> list[SimDevice]:
    """테스트용 초기 Coils / Holding Registers가 채워진 Modbus SimDevice를 생성한다."""
    return [
        SimDevice(
            0,
            simdata=(
                [SimData(0, values=DEFAULT_COILS + [False] * 90, datatype=DataType.BITS)],
                [SimData(0, values=[False] * 100, datatype=DataType.BITS)],
                [
                    SimData(
                        0,
                        values=DEFAULT_HOLDING_REGISTERS + [0] * 90,
                        datatype=DataType.REGISTERS,
                    )
                ],
                [
                    SimData(
                        0,
                        values=[10, 20, 30, 40, 50] + [0] * 95,
                        datatype=DataType.REGISTERS,
                    )
                ],
            ),
        )
    ]


async def run_fault_proxy(
    host: str,
    listen_port: int,
    backend_port: int,
    delay: float,
    drop_after: int,
) -> None:
    """응답 지연(타임아웃) 또는 강제 연결 끊김을 주입하는 경량 TCP 프록시."""
    request_count = 0

    async def handle_client(
        client_reader: asyncio.StreamReader,
        client_writer: asyncio.StreamWriter,
    ) -> None:
        nonlocal request_count
        backend_reader, backend_writer = await asyncio.open_connection(host, backend_port)

        async def forward_c2b() -> None:
            nonlocal request_count
            try:
                while data := await client_reader.read(4096):
                    request_count += 1
                    if drop_after > 0 and request_count >= drop_after:
                        logger.warning("강제 연결 끊김 주입 (요청 #%d)", request_count)
                        client_writer.close()
                        return
                    if delay > 0:
                        logger.info("응답 지연 주입: %.2f초 (요청 #%d)", delay, request_count)
                        await asyncio.sleep(delay)
                    backend_writer.write(data)
                    await backend_writer.drain()
            finally:
                backend_writer.close()

        async def forward_b2c() -> None:
            try:
                while data := await backend_reader.read(4096):
                    client_writer.write(data)
                    await client_writer.drain()
            finally:
                client_writer.close()

        await asyncio.gather(forward_c2b(), forward_b2c(), return_exceptions=True)

    server = await asyncio.start_server(handle_client, host, listen_port)
    logger.info(
        "장애 주입 프록시 대기 중: %s:%d -> %s:%d (delay=%.2fs, drop_after=%d)",
        host,
        listen_port,
        host,
        backend_port,
        delay,
        drop_after,
    )
    async with server:
        await server.serve_forever()


async def run_mock_server(
    host: str = "127.0.0.1",
    port: int = 5020,
    delay: float = 0.0,
    drop_after: int = 0,
) -> None:
    """가상 Modbus TCP 서버를 시작한다."""
    context = create_server_context()

    if delay > 0 or drop_after > 0:
        backend_port = port + 1000
        logger.info("내부 Modbus 백엔드 시작: %s:%d", host, backend_port)
        backend_task = asyncio.create_task(
            StartAsyncTcpServer(context=context, address=(host, backend_port))
        )
        await asyncio.sleep(0.2)
        try:
            await run_fault_proxy(host, port, backend_port, delay, drop_after)
        finally:
            backend_task.cancel()
    else:
        logger.info("가상 Modbus TCP PLC 서버 시작: %s:%d", host, port)
        logger.info("초기 Coils(0..9): %s", DEFAULT_COILS)
        logger.info("초기 Holding Registers(0..9): %s", DEFAULT_HOLDING_REGISTERS)
        await StartAsyncTcpServer(context=context, address=(host, port))


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="PlcConnTester 가상 Modbus TCP PLC 서버")
    parser.add_argument("--host", default="127.0.0.1", help="바인딩 호스트 (기본: 127.0.0.1)")
    parser.add_argument("--port", type=int, default=5020, help="바인딩 포트 (기본: 5020)")
    parser.add_argument("--delay", type=float, default=0.0, help="응답 지연 시간(초, 타임아웃 테스트용)")
    parser.add_argument("--drop-after", type=int, default=0, help="N회 요청 후 강제 연결 끊김 (0=비활성)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = parse_args(argv)
    try:
        asyncio.run(
            run_mock_server(
                host=args.host,
                port=args.port,
                delay=args.delay,
                drop_after=args.drop_after,
            )
        )
    except KeyboardInterrupt:
        logger.info("가상 PLC 서버를 종료합니다.")


if __name__ == "__main__":
    main()
