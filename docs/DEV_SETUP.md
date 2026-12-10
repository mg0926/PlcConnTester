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
- 데스크톱은 `frontend/dist/`를 내장하고 `IHostBridge`를 통해 `http://127.0.0.1:3001`의 REST API와 바이너리 WebSocket을 사용한다.
- **백엔드 사이드카 자동 감지·기동**: 데스크톱 앱 실행 시 먼저 `127.0.0.1:3001/api/health`를 확인해 외부 Windows Service나 콘솔 백엔드가 이미 실행 중이면 자동 연결한다. 외부 백엔드가 없으면 MSI에 함께 번들된 `plc-conn-tester-backend.exe` 사이드카를 백그라운드로 자동 기동·상태 확인하고, 데스크톱 창 종료 시 자체 기동한 사이드카만 정리한다.
- 릴리스 결과는 `src-tauri/target/release/` 및 `src-tauri/target/release/bundle/msi/` 아래에 생성된다.

### 오프라인 현장 배포용 Fixed Version WebView2 번들링 (`OPS-BUILD`)

인터넷이 차단된 공장·현장 PC에서는 Microsoft Edge WebView2 **Fixed Version Runtime (x64)**을 MSI 설치본에 동봉해 배포한다.

1. 인터넷이 연결된 빌드 PC에서 Microsoft 공식 WebView2 다운로드 페이지의 **Fixed Version (x64)** `.cab` 파일(예: `Microsoft.WebView2.FixedVersionRuntime.<버전>.x64.cab`)을 내려받는다.
2. 아래 빌드 스크립트로 `.cab` 압축 해제, 백엔드 사이드카 스테이징, 검사, 오프라인 MSI 패키징을 한 번에 수행한다:

```powershell
# .cab 파일에서 자동 압축 해제 후 Fixed Version WebView2 동봉 MSI 빌드
.\scripts\build-release.ps1 -CabPath "C:\downloads\Microsoft.WebView2.FixedVersionRuntime.x64.cab" -RequireFixedWebView2
```

3. 이미 `src-tauri\webview2-fixed\` 폴더(내부에 `msedgewebview2.exe` 존재)에 압축을 풀어 두었다면 아래 명령으로 바로 빌드할 수 있다:

```powershell
# PowerShell 빌드 스크립트 사용 (권장)
.\scripts\build-release.ps1 -RequireFixedWebView2

# 또는 Tauri CLI에 오버레이 설정 직접 전달
node scripts/stage-sidecar.mjs --build
cargo +stable-x86_64-pc-windows-msvc tauri build --config src-tauri/tauri.fixed-webview2.conf.json
```

`src-tauri/webview2-fixed/`와 `src-tauri/binaries/*.exe`는 대용량 바이너리이므로 `.gitignore`로 Git 추적에서 제외되어 있다.

## 5. 재현 가능한 검증

```powershell
npm --prefix frontend run check
npm --prefix frontend run build
cargo +stable-x86_64-pc-windows-msvc build --locked --manifest-path backend/Cargo.toml
node scripts/stage-sidecar.mjs --build
foreach ($manifest in 'backend/Cargo.toml', 'src-tauri/Cargo.toml') {
    cargo +stable-x86_64-pc-windows-msvc check --locked --manifest-path $manifest
    cargo +stable-x86_64-pc-windows-msvc clippy --locked --manifest-path $manifest --all-targets -- -D warnings
    cargo +stable-x86_64-pc-windows-msvc test --locked --manifest-path $manifest
}
.\.venv\Scripts\python.exe -m pytest -W error
cargo +stable-x86_64-pc-windows-msvc tauri build
npm --prefix frontend run test:hosts
```

24/7 장기 운영 Soak 테스트(`tests/test_stage5_ops_soak.py`)의 기본 회귀 시간은 6초이며, 현장 장시간 시험 시 `SOAK_DURATION_SEC` 환경변수로 연장 실행할 수 있다(예: `$env:SOAK_DURATION_SEC='3600'; .\.venv\Scripts\python.exe -m pytest tests/test_stage5_ops_soak.py -v`).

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

Ethernet은 IP 리터럴과 1~65535 포트를 사용한다. `Serial`/`RS-232`는 `host`/`port` 대신 `serial_port`(예: `COM10`), `baudrate`(양의 정수)를 사용한다. 시리얼 Modbus 읽기는 Unit ID 1~247이다. v1은 `cpu_or_module`을 당시의 카탈로그 선택 경로에서 변환하며, v1 시리얼 파일에 없던 COM/속도는 편집 가능한 `COM1`/`9600`으로 시작한다. 주소는 0 기준으로 마지막 주소까지 65535 이하여야 한다. 실행 가능한 읽기 조합은 다음 절과 같다.

파일 저장과 자동 복원은 `<path>.lock`의 OS 잠금을 사용한다. 잠금 파일은 남아 있어도 정상이며 프로세스 종료 시 잠금 자체는 해제된다. 충돌한 요청은 `409`로 거절되므로 파일을 다시 열어 내용을 확인한 뒤 재시도한다. 독립적으로 나중에 보낸 저장은 기존 파일을 교체한다(편집 세션 단위의 버전 충돌 검사는 아님). 오류 응답의 `error`에 입력·잠금·I/O 원인을 반환한다. 강제 종료 인수 범위는 **프로세스 종료**이며 저장장치 전원 차단을 뜻하지 않는다.

## 7. 2단계 다중 장비 폴링

1. 설정 창에서 프로필을 선택한다. 외부 서버 없이 시험하려면 `Simulator (내장/가상 PLC)` → `내장 결정적 시뮬레이터`를 선택한다. 기존 `Mock Modbus TCP Server`는 여전히 Python 서버에 실제로 접속하는 별도 프로필이다.
2. 시작 주소·개수·폴링 주기와 시뮬레이터 시드를 지정해 적용한다. v1/v2 파일에 `poll_interval_ms`나 `seed`가 없으면 각각 `100`과 `1`로 정규화한다. 주기는 10~60000ms, 시드는 0~4294967295이다.
3. 장비 ID를 입력해 폴링을 시작한다. 두 번째 ID에 다른 설정을 시작해도 첫 장비는 계속 읽는다. 화면을 닫아도 백엔드 수집은 계속되고, 다시 열면 중앙 상태를 조회한다. 서비스 프로세스를 재시작하면 **운전 등록은 비어 있는 상태**로 시작한다. 저장한 프로필 자체는 유지된다.

### 읽기 범위

- Modbus TCP: FC01 코일 / FC03 홀딩 레지스터, 0 기준 주소에서 연속 1~125개. 기존 단발 FC06 쓰기는 Modbus 전용이며 자동 폴링은 쓰지 않는다.
- Mitsubishi Ethernet MC/SLMP: 직접 연결국의 **Q 호환 바이너리 3E**, `0401/0000`, `D0`~`D65535` 범위에서 연속 1~125워드. 카탈로그의 iQ-F/iQ-R/iQ-L 및 Q/L/QnA Ethernet 후보 중 실제 CPU·모듈이 이 형식을 사용하도록 설정된 경우에만 적용한다. 포트는 장비 설정값이다. 1E/4E, ASCII, 시리얼, 원격국 라우팅은 구현 범위가 아니다. 검증 대상은 루프백 프레임이며 특정 실물 형번·펌웨어 호환성을 보증하지 않는다.
- 내장 시뮬레이터: 네트워크 없이 동일 시드·주소·읽기 영역·논리 요청 순서에 같은 값을 반환한다. 중지 후 시작하면 첫 샘플부터 재생한다. 가상 연결 성공은 TCP 성립을 의미하지 않는다.

### REST 제어 및 집계

- `GET /api/health`: 백엔드 상태(`{status, service}`) 확인.
- `POST /api/plc/test-read`, `POST /api/plc/test-write`: 단발성 읽기·Modbus FC06 쓰기 시험.
- `POST /api/poll/{id}/start`: 본문은 `/api/config/validate`와 같은 프로필이다. 정규화·드라이버 검증 후 태스크를 시작하고 장비 스냅숏을 반환한다. `id`는 `[A-Za-z0-9_-]{1,64}`. 같은 ID/설정으로 재전송해도 태스크를 늘리지 않는다. 같은 ID의 다른 설정이 운전 중이면 `409`이고 기존 수집은 유지된다.
- `POST /api/poll/{id}/stop`: 본문 없음. 소켓·백오프를 취소하고 태스크 종료 뒤 상태를 반환한다. 중지된 장비는 재조회·재중지할 수 있다. 미등록 ID는 `404`다. 중지 후 시작은 카운터·로그를 초기화한 새 운전 세션이다.
- `POST /api/poll/{id}/reset`: 지정 장비의 오류·통계 상태를 초기화한다.
- `GET /api/poll`: ID순 장비 목록. `last`는 최근 **완료된 시도**의 세 판정, 값, 오류 코드, 지연(ms), 송수신 프레임이다. `in_flight`이면 `request_id`는 아직 완료되지 않은 요청이다. `last_values`/`last_success_ms`(Unix epoch ms)는 실패·중지 시에도 마지막 성공 블록을 가리킨다. `running`/`phase`와 함께 해석해야 하며 중지 후 과거에 성립한 TCP를 현재 연결로 오해하면 안 된다.
- 각 세션은 요청을 직렬화한다. 연결·송신·조각난 응답 전체에 **하나의 단조 시계 기한**을 적용하고, 만료 시 세션을 폐기한다. 장비 예외 응답은 재접속 사유가 아니며, 전송/프레임 오류에는 500 → 1000 → 3000ms(이후 3000ms)로 재시도한다. 유효 응답을 받으면 백오프 단계를 초기화한다.
- 로그는 장비당 최근 64건만 유지한다. `logs_dropped`는 이번 운전에서 밀려난 건수다. 상태 조회는 PLC 폴링과 독립적이다.

## 8. 3단계 바이너리 WebSocket 스트리밍 및 단일 제어권(Lease) API

- `GET /api/ws/stream?hz=10|30|60&queue_cap=<N>&client_id=<ID>`: 중앙 상태 집계의 최신 스냅샷을 8바이트 정렬 Little-Endian 바이너리 프레임(`PLCS` v1)으로 스트리밍한다. 초기·재접속 시 `FullSnapshot`을 최우선 송신하며, 유한 송신 큐가 가득 차면 오래된 텔레메트리를 폐기하고 `FullSnapshot`으로 승격한다.
- `GET /api/stream/stats`: 활성 WebSocket 클라이언트 수, 큐 최대 점유량, 폐기 건수 등 스트림 통계를 반환한다.
- `GET /api/lease`: 현재 단일 제어권(Lease) 소유자·만료 시각·에포크(`epoch`) 상태를 조회한다.
- `POST /api/lease/acquire` / `renew` / `release` / `takeover`: 제어권 획득, 하트비트 갱신, 반납, 관리자 강제 인계를 처리한다.
- 제어 요청(`test-write`, `poll/start`, `poll/stop`, `poll/reset`)은 `x-lease-token`, `x-client-id` 헤더로 백엔드에서 단일 제어권을 검증하며, 비소유·만료 요청은 실제 PLC 송신 전 `403` 또는 `423 Locked`로 차단된다.

콘솔과 Windows SCM 실행 경계, 서비스 등록·시작·중지는 [Windows 서비스 운영](SERVICE.md)을 참조한다.
