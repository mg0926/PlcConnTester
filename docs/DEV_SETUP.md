# 개발 환경 설정 및 디버깅 가이드

## 1. Python 가상환경 및 패키지 설치

```powershell
# 가상환경 생성
python -m venv .venv

# 가상환경 활성화 (PowerShell)
.\.venv\Scripts\Activate.ps1

# 필수 패키지 설치
pip install -r requirements.txt
```

## 2. 가상 PLC 시뮬레이터 실행 및 테스트

```powershell
# 기본 실행 (127.0.0.1:5020)
python scripts/mock_plc_server.py

# 응답 지연(타임아웃) 테스트용 (응답 2.0초 지연)
python scripts/mock_plc_server.py --port 5021 --delay 2.0

# 자동화 테스트 실행
pytest -v
```

## 3. 통신 패킷 디버깅 외부 툴 활용법

### Wireshark (Ethernet / Modbus TCP·MC·S7 패킷 캡처)
- 로컬 루프백(`127.0.0.1`) 캡처 시 설치 과정에서 **Npcap Loopback Adapter** 옵션을 활성화한다.
- 디스플레이 필터 예시:
  - Modbus TCP: `modbus` 또는 `tcp.port == 5020`
  - 특정 PLC IP: `ip.addr == 192.168.0.10 && tcp.port == 502`
- 확인 항목: TCP 3-way handshake 성립 여부, 요청/응답 Transaction ID 일치 여부, 예외 코드(Exception Code), 재전송(Retransmission) 및 RST 발생 시점.

### Packet Sender (단발성 TCP/UDP 프레임 수동 송수신)
- PLC 드라이버 구현 전, 제조사 매뉴얼의 원시 Hex 프레임(예: Mitsubishi MC 3E, LS XGT, Modbus TCP ADU)을 직접 송신해 장비 응답 바이트를 검증할 때 사용한다.
- `HEX` 입력란에 바이트열을 넣고 대상 IP/포트와 프로토콜(TCP/UDP)을 지정해 송신한다.

### com0com (가상 시리얼 포트 쌍 — RS-232 / RS-485 RTU 테스트)
- 실물 시리얼 케이블 없이 `COM10 <-> COM11` 같은 가상 포트 쌍을 생성해 Modbus RTU/ASCII, XGT Cnet, Host Link 등의 시리얼 드라이버를 로컬에서 검증한다.
- 한쪽 포트(`COM10`)에 시뮬레이터를 연결하고 반대쪽 포트(`COM11`)에 `PlcConnTester`를 연결해 테스트한다.

## 4. 현장 PC 배포용 단일 실행 파일(`.exe`) 빌드

PyInstaller를 사용해 Python 런타임이 없는 현장 Windows PC에서도 바로 실행 가능한 단일 `.exe` 파일을 생성한다.

```powershell
# 콘솔 창 포함 (디버깅·로그 확인용)
pyinstaller --onefile --name PlcConnTester src/ui/main.py

# GUI 전용 (콘솔 창 숨김, 현장 배포용)
pyinstaller --onefile --noconsole --name PlcConnTester src/ui/main.py
```

- 빌드 결과물: `dist/PlcConnTester.exe`
- 중간 산출물(`build/`, `*.spec`)은 `.gitignore`에 의해 Git 추적에서 제외된다.
