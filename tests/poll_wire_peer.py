"""실제 TCP 프레임을 관측하는 테스트 피어. Rust 드라이버/스케줄러 코드를 공유하지 않는다."""

import asyncio
import struct
import time
from collections.abc import Awaitable, Callable, Sequence
from dataclasses import dataclass


ADDRESS, WORDS, UNIT = 0x1234, 3, 7


@dataclass
class WireRead:
    number: int
    session: int
    at: float
    frame: bytes
    writer: asyncio.StreamWriter
    protocol: str

    def check_request(self) -> None:
        if self.protocol == "Modbus TCP":
            # MBAP protocol=0, length=6, unit=7; FC03, start 0x1234, quantity=3.
            assert self.frame[2:] == bytes.fromhex("00 00 00 06 07 03 12 34 00 03")
        else:
            # 3E / Ethernet, local station, 12-byte body, monitoring timer (variable),
            # batch read 0401/subcommand 0000, 24-bit D4660, three contiguous words.
            assert self.frame[:9] == bytes.fromhex("50 00 00 FF FF 03 00 0C 00")
            assert self.frame[11:] == bytes.fromhex("01 04 00 00 34 12 00 A8 03 00")

    def response(self, values: Sequence[int]) -> bytes:
        assert len(values) == WORDS
        if self.protocol == "Modbus TCP":
            pdu = bytes([3, WORDS * 2]) + struct.pack(">3H", *values)
            return self.frame[:4] + struct.pack(">HB", len(pdu) + 1, UNIT) + pdu
        # 3E has no transaction ID. Response D000, same route, end code and LE words.
        return bytes.fromhex("D0 00 00 FF FF 03 00 08 00 00 00") + struct.pack("<3H", *values)

    async def reply(self, values: Sequence[int]) -> None:
        self.writer.write(self.response(values))
        await self.writer.drain()


class WirePeer:
    def __init__(self, protocol: str, respond: Callable[[WireRead], Awaitable[None]]):
        self.protocol = protocol
        self.respond = respond
        self.reads: list[WireRead] = []
        self.peak_in_flight = self.pending = self.sessions = 0
        self.tasks: set[asyncio.Task] = set()
        self.errors: list[Exception] = []

    async def __aenter__(self):
        self.server = await asyncio.start_server(self._accept, "127.0.0.1", 0)
        self.port = self.server.sockets[0].getsockname()[1]
        return self

    async def __aexit__(self, exc_type, exc, tb):
        self.server.close()
        tasks = list(self.tasks)
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        await self.server.wait_closed()
        if self.errors:
            raise AssertionError(f"{self.protocol} wire peer: {self.errors!r}") from self.errors[0]

    def _spawn(self, coro):
        task = asyncio.create_task(coro)
        self.tasks.add(task)
        task.add_done_callback(self.tasks.discard)
        return task

    def _accept(self, reader, writer):
        self.sessions += 1
        self._spawn(self._read_session(self.sessions, reader, writer))

    async def _read_session(self, session, reader, writer):
        replies = set()
        try:
            # Read independently of reply scheduling: pipelined requests on this same
            # socket are observable, as are simultaneous requests on other sockets.
            while True:
                frame = await reader.readexactly(12 if self.protocol == "Modbus TCP" else 21)
                req = WireRead(len(self.reads) + 1, session, time.monotonic(),
                               frame, writer, self.protocol)
                self.reads.append(req)
                req.check_request()
                self.pending += 1
                self.peak_in_flight = max(self.peak_in_flight, self.pending)
                task = self._spawn(self._reply(req))
                replies.add(task)
                task.add_done_callback(replies.discard)
        except asyncio.IncompleteReadError as err:
            if err.partial:
                self.errors.append(AssertionError(f"truncated request: {err.partial.hex()}"))
        except ConnectionResetError:
            pass
        except Exception as err:
            self.errors.append(err)
        finally:
            # Keep the sending half available after client FIN, so an expired A
            # response can really be written after B arrives on a new TCP connection.
            try:
                await asyncio.gather(*replies, return_exceptions=True)
            finally:
                writer.close()
                try:
                    await writer.wait_closed()
                except ConnectionError:
                    pass

    async def _reply(self, req):
        try:
            await self.respond(req)
        except Exception as err:
            self.errors.append(err)
        finally:
            self.pending -= 1
