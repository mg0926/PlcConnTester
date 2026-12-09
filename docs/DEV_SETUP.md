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

## 4. Windows에서 공용 SPA와 데스크톱 호스트 실행

아래 명령은 모두 저장소 **루트** 기준이다. Rust x64 MSVC, Visual Studio Build Tools(C++ 및 Windows SDK), Node.js/npm, WebView2 Runtime이 필요하다. Python은 앞 절의 시험 도구이며 운영 앱 빌드에는 필요 없다.

```powershell
# 최초 1회 (CLI가 없을 때)
rustup toolchain install stable-x86_64-pc-windows-msvc
cargo +stable-x86_64-pc-windows-msvc install tauri-cli --version "^2" --locked
npm --prefix frontend ci

# 터미널 1: 공용 SPA 빌드 후 독립 백엔드 기동
npm --prefix frontend run check
npm --prefix frontend run build
cargo +stable-x86_64-pc-windows-msvc run --locked --manifest-path backend/Cargo.toml

# 터미널 2: 데스크톱 개발 모드 (Vite는 Tauri가 기동)
cargo +stable-x86_64-pc-windows-msvc tauri dev

# 릴리스 실행 파일 및 Windows 설치본 (개발 모드 종료 후)
cargo +stable-x86_64-pc-windows-msvc tauri build
```

실제 호스트 시험에는 설치된 Edge와 WebView2가 필요하다. 아래 검증으로 백엔드와 릴리스를 빌드한 뒤, 3001번 포트가 비어 있을 때 `npm --prefix frontend run test:hosts`를 실행한다. 시험은 전용 Rust 백엔드를 기동하고 Edge에서 설정 창·파일 저장·콘솔을 검사한다. 릴리스 WebView2 전용 임시 프로필을 열어 `http://tauri.localhost`에서 실제로 온 요청에 같은 카탈로그가 반환되는지도 확인한다. `CARGO_TARGET_DIR`를 따로 지정했다면 `npm --prefix frontend run test:hosts -- <릴리스 exe 절대경로>`로 전달한다.

- 브라우저는 `http://127.0.0.1:3001/`에서 같은 SPA의 `/api`를 사용한다. Vite 단독 개발 시 `npm --prefix frontend run dev`의 `/api` 프록시도 같은 서버를 가리킨다.
- 데스크톱은 `frontend/dist/`를 내장하고 `IHostBridge`를 통해 `http://127.0.0.1:3001`의 REST API를 사용한다. 백엔드를 먼저 실행한다. 백엔드 설정 경로는 두 호스트 모두 **백엔드 작업 디렉터리** 기준이다.
- 백엔드와 데스크톱은 별도 프로세스다. 이번 설치본은 UI 호스트용이며 백엔드 서비스나 Fixed Version WebView2를 설치하지 않는다. 릴리스 결과는 `src-tauri/target/release/` 아래에 생성된다.

## 5. 재현 가능한 검증

```powershell
npm --prefix frontend run check
npm --prefix frontend run build
foreach ($manifest in 'backend/Cargo.toml', 'src-tauri/Cargo.toml') {
    cargo +stable-x86_64-pc-windows-msvc check --locked --manifest-path $manifest
    cargo +stable-x86_64-pc-windows-msvc clippy --locked --manifest-path $manifest --all-targets -- -D warnings
    cargo +stable-x86_64-pc-windows-msvc test --locked --manifest-path $manifest
}
cargo +stable-x86_64-pc-windows-msvc build --locked --manifest-path backend/Cargo.toml
.\.venv\Scripts\python.exe -m pytest -W error
cargo +stable-x86_64-pc-windows-msvc tauri build
```

## 6. 1단계 설정 API

파일 경로는 **백엔드 머신 기준**이다. 상대 경로는 백엔드 작업 디렉터리를 기준으로 해석한다. 확장자는 `.json` 또는 `.toml`이며 대소문자를 구분하지 않는다. 모든 POST 요청은 `Content-Type: application/json`을 사용한다.

- `GET /api/catalog`: `vendor → series_list[] → cpus[] → modules[] → candidates[]`. 각 후보는 `interface`, `protocol`, `default_port`(없으면 `null`), `status`, `note`를 제공한다. 기존 조회 클라이언트용 `modules_or_cpus`, `candidates`도 시리즈 아래에 유지한다.
- `POST /api/catalog/validate`: `{vendor, series, cpu, module, interface, protocol}`에 정확히 일치하는 후보와 문서 근거를 반환한다.
- `POST /api/config/validate`: 아래와 같은 설정을 검증하고 정규화한 v2 설정을 반환한다. 디스크 변경이나 PLC 연결은 없다.
- `POST /api/config/save`: `{path, config}` → `{saved_path}`. 저장 전에도 서버가 전체 설정을 검증한다.
- `POST /api/config/load`: `{path}` → `{config, recovered_from_backup, recovery_reason}`. 정상적인 구형 파일은 메모리에서만 v2로 변환한다. 원본이 손상 또는 유실됐을 때만 유효한 `.bak`을 원본 경로에 복원한다.

Windows 편집기가 만든 UTF-8 BOM도 허용한다. 지원하지 않는 스키마 버전은 손상으로 취급하지 않으며, 더 오래된 백업으로 되돌리지 않는다. 원본이 유효하지 않고 복원할 백업도 없다면 같은 경로의 저장을 거절해 유일한 사본을 보존한다.

```json
{
  "schema_version": 2, "name": "로컬 시뮬레이터",
  "vendor": "Simulator (내장/가상 PLC)", "series": "Mock Modbus TCP Server",
  "cpu": "가상 PLC", "module": "mock_plc_server.py",
  "interface": "Ethernet", "protocol": "Modbus TCP",
  "host": "127.0.0.1", "port": 5020, "unit_id": 1, "timeout_ms": 2000,
  "read_function": "holding_registers", "address": 0, "count": 5
}
```

Ethernet은 IP 리터럴과 1~65535 포트를 사용한다. `Serial`/`RS-232`는 `host`/`port` 대신 `serial_port`(예: `COM10`), `baudrate`(양의 정수)를 사용한다. 시리얼 Modbus 읽기는 Unit ID 1~247이다. v1은 `cpu_or_module`을 당시의 카탈로그 선택 경로에서 변환하며, v1 시리얼 파일에 없던 COM/속도는 편집 가능한 `COM1`/`9600`으로 시작한다. 주소는 0 기준으로 마지막 주소까지 65535 이하여야 한다. 실행 드라이버는 여전히 Ethernet / Modbus TCP뿐이다.

파일 저장과 자동 복원은 `<path>.lock`의 OS 잠금을 사용한다. 잠금 파일은 남아 있어도 정상이며 프로세스 종료 시 잠금 자체는 해제된다. 충돌한 요청은 `409`로 거절되므로 파일을 다시 열어 내용을 확인한 뒤 재시도한다. 독립적으로 나중에 보낸 저장은 기존 파일을 교체한다(편집 세션 단위의 버전 충돌 검사는 아님). 오류 응답의 `error`에 입력·잠금·I/O 원인을 반환한다. 강제 종료 인수 범위는 **프로세스 종료**이며 저장장치 전원 차단을 뜻하지 않는다.
