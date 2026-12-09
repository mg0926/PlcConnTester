"""PLC 통신 프로토콜 공통 인터페이스.

Modbus TCP 외에 추후 Siemens S7, Mitsubishi MC 등 다양한 제조사 프로토콜을
동일한 인터페이스로 확장할 수 있도록 추상 기반 클래스를 정의한다.
"""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass
from typing import Any


@dataclass(slots=True)
class PlcConnectionConfig:
    """PLC 접속 설정."""

    host: str
    port: int
    timeout: float = 2.0
    unit_id: int = 1


@dataclass(slots=True)
class PlcReadResult:
    """3단계 분리 판정 결과 (연결 / 프로토콜 응답 / 데이터 읽기)."""

    connected: bool
    protocol_responded: bool
    read_succeeded: bool
    values: list[Any] | None = None
    error: str | None = None


class BasePlcClient(ABC):
    """모든 PLC 프로토콜 드라이버가 구현해야 하는 추상 인터페이스."""

    def __init__(self, config: PlcConnectionConfig) -> None:
        self.config = config

    @abstractmethod
    def connect(self) -> bool:
        """장비 연결을 수립한다."""

    @abstractmethod
    def disconnect(self) -> None:
        """장비 연결을 종료한다."""

    @abstractmethod
    def read_coils(self, address: int, count: int) -> PlcReadResult:
        """코일(비트) 영역을 읽는다."""

    @abstractmethod
    def read_holding_registers(self, address: int, count: int) -> PlcReadResult:
        """홀딩 레지스터(워드) 영역을 읽는다."""

    @abstractmethod
    def write_register(self, address: int, value: int) -> bool:
        """단일 홀딩 레지스터에 값을 쓴다."""
