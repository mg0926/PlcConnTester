# PlcConnTester 개발 계획

**PlcConnTester**는 PC와 다양한 제조사의 PLC 간 연결·읽기 시험 및 24/7 운영 안정성을 검증하는 통신 테스트·모니터링 프로그램이다.

관련 문서:
- [PLC–PC 연결 참조표](PLC_REFERENCE.md)
- [실행 계약 및 24/7 운영 인수 기준](ACCEPTANCE_CRITERIA.md)
- [UI/UX 재설계 명세서](ui_ux.md)
- [개발 환경 설정 및 디버깅 가이드](docs/DEV_SETUP.md)
- [Windows 서비스 운영 가이드](docs/SERVICE.md)

## 기술 스택 (목표 아키텍처)

| 계층 | 기술 구성 | 역할 |
|---|---|---|
| 백엔드 | **Rust / Tokio** | PLC별 독립 비동기 폴링, 중앙 상태 집계, 설정 파일 검증·원자적 저장, 독립 프로세스 및 Windows Service 지원 |
| 통신 인터페이스 | **REST API + 바이너리 WebSocket** | 설정·제어는 REST, 실시간 상태 스트리밍은 고정 레이아웃 바이너리 WebSocket (`ArrayBuffer` / `TypedArray`) |
| 프론트엔드 | **Svelte 5 / TypeScript** (정적 SPA) | 설정 UI, PLC 상태·제어 패널, 가상 스크롤 알람 표, Canvas 2D AGV 뷰포트 |
| 데스크톱 앱 | **Tauri v2** | 브라우저와 동일 SPA 산출물 공유, Windows Fixed Version WebView2 포함, OS 기능은 `IHostBridge`로 격리 |
| 개발·검증 | **Python / pytest** | 가상 Modbus TCP 서버와 자동화 시험 전용. 운영 백엔드·UI·데스크톱 앱에는 Python 런타임을 포함하지 않는다. |

## 폴더와 실행 경계

- `backend/`: 독립 실행하는 Rust/Tokio REST 서버. 카탈로그, 설정 파일, PLC 드라이버의 소유자다. 루트에서 기동하면 `frontend/dist/`도 제공한다.
- `frontend/`: Svelte 5 정적 SPA. UI → REST 클라이언트 → 백엔드로 요청하고 호스트 차이는 `src/lib/hostBridge.ts`의 `IHostBridge`에서만 처리한다.
- `src-tauri/`: 데스크톱 창과 패키징. `frontend/dist/`를 그대로 내장하며 브라우저와 같은 백엔드에 접속한다. 창마다 서버를 띄우거나 PLC 제어 상태를 복제하지 않는다.
- `scripts/`, `tests/`: Python 가상 PLC와 모의 통신·백엔드 통합 시험. `docs/`: [개발 환경과 기동 절차](docs/DEV_SETUP.md). 기존 `src/`의 Python 코드는 제품 진입점이 아니다.

## 현재 상태 — MVP 1·2·3·4·5단계 완료

- **설정과 첫 연결**: 웹과 Tauri가 공용 설정 대화상자를 사용한다. JSON/TOML과 구형 v1 설정을 열어 검증하고 v2로 저장한다. 저장한 프로필을 다시 열어 가상 Modbus TCP 서버의 연결·응답·읽기 결과를 확인할 수 있다.
- **카탈로그**: 참조표 35행의 22개 제조사와 별도 시뮬레이터를 제조사 → 시리즈 → CPU → 모듈/포트 → 프로토콜로 조회한다. 문서 확인·조건부·도구 연결·미확인은 **문서 근거**이지 실행 드라이버 유무가 아니다. 형번이 없는 포트는 임의 모델로 대체하지 않는다. 기본 포트도 편집 가능한 서비스 기본값이다.
- **OPS-CFG**: 같은 경로의 저장·복원은 OS 잠금으로 보호한다. 유효한 이전 파일의 `.bak`과 새 본문을 각각 같은 디렉터리에서 동기화한 뒤 원자 교체한다. 원본이 손상·유실되면 유효한 `.bak`의 바이트로 원본을 복원하고 원인을 기록한다. [API 계약 및 검증 절차](docs/DEV_SETUP.md#6-1단계-설정-api)를 참조한다.
- **다중 장비 통신과 상태 집계**: 장비 ID별 Tokio 태스크가 소켓·단일 진행 요청·폴링 타이머를 소유한다. 운전 제어(시작/중지/리셋) 및 중앙 상태 조회는 REST로 제공한다. 백오프는 500ms → 1s → 3s(상한), 정상적인 장비 오류 응답은 통신 단절과 구분한다. 운영 화면은 최근 시도의 연결/응답/읽기 결과, 통신 품질(`good`/`disconnected_stale`/`device_error`/`stopped`), 마지막 성공 블록·시각, 지연, 오류 코드 및 장비별 이력을 표시한다.
- **읽기 드라이버**: 시드 기반 내장 시뮬레이터, Modbus TCP, Mitsubishi Q 호환 MC/SLMP 바이너리 3E D 워드 읽기. TCP 드라이버는 단일 기한을 연결부터 최종 프레임 판정까지 공유하며, 만료·손상된 세션의 소켓은 폐기한다. 지원 설정과 실기 검증 경계는 [2단계 폴링 API](docs/DEV_SETUP.md#7-2단계-다중-장비-폴링)에 명시한다.
- **바이너리 WebSocket 스트리밍 및 단일 제어권(Lease)**: `GET /api/ws/stream`이 중앙 상태 집계의 최신 스냅샷을 8바이트 정렬 고정 레이아웃 Little-Endian 바이너리 프레임(`PLCS` v1: 48B 공통 헤더 + 장비별 104B 레코드 헤더 + `u16` 값 배열 + UTF-8 문자열)으로 송신한다. 클라이언트별 **10 / 30 / 60Hz** 독립 협상, 초기·재접속 시 `FullSnapshot` 최우선 송신, 유한 송신 큐(기본 16, 가득 차면 오래된 텔레메트리 폐기 및 `FullSnapshot` 승격)를 지원한다. 프론트엔드는 `ArrayBuffer`·`DataView`·제로 카피 `Uint16Array`로 디코딩하고, `GET/POST /api/lease/*`를 통해 단일 제어권 획득·하트비트 갱신(TTL 만료)·반납·관리자 강제 인계(Takeover)를 제어하며 비소유 요청은 `403`/`423 Locked`로 실제 PLC 송신 전에 차단한다.
- **운영 화면 (`OPS-VIEW`, `OPS-TIER`)**: 실시간 바이너리 스트림 상태 전이(통신 단절·타임아웃·장비 오류·복구)를 고정 상한 링 버퍼(`AlarmRingBuffer`)에 O(1)로 수집하고, 10,000건 이상 누적 시에도 가시 영역 행만 DOM에 렌더링하는 **가상 스크롤 알람 표**(심각도/장비/검색 필터 및 자동 스크롤 잠금 지원)를 제공한다. 정적 배경 오프스크린 캐싱과 동적 객체를 분리한 **Canvas 2D 설비·AGV 상태 뷰포트**는 `ResizeObserver`·HiDPI·휠 줌/드래그 팬·노드 클릭 상세 레지스터 조회를 지원한다. 4단계 성능 Tier(`Auto / Lite / Standard / Ultra`)는 스트림 주사율·목표 FPS·Canvas 효과·알람 상한을 클라이언트별로 독립 제어하며, 상위 Tier 전환 시 **15초 확인 카운트다운 및 미확인 시(창 종료 후 재기동 포함) 직전 안전 Tier 자동 롤백**, `Auto` 모드 프레임 드롭 감지 시 하위 Tier 자동 하향을 수행한다.
- **앱 패키징·사이드카·24/7 현장 운영 (`OPS-BUILD`, `OPS-HOST`, `OPS-SOAK`)**: Tauri v2 MSI 설치본이 Rust 백엔드를 사이드카(`externalBin`)로 번들한다. 데스크톱 앱 기동 시 `127.0.0.1:3001`의 외부 Windows Service를 먼저 자동 감지해 연결하고, 미실행 상태이면 번들된 사이드카를 백그라운드 기동·`/api/health` 확인·종료 시 정리한다. 오프라인 현장 PC용 **Fixed Version WebView2** 런타임 동봉 빌드(`src-tauri/tauri.fixed-webview2.conf.json`, `scripts/build-release.ps1`)와 백엔드 내장 Windows Service 제어 CLI(`service install/uninstall/start/stop/status`, 장애 시 5s→10s→30s 자동 재시작 복구 정책) 및 현장용 PowerShell/배치 스크립트(`scripts/manage-service.ps1`, `install-service.bat`, `uninstall-service.bat`, `service-control.bat`)를 제공한다. 모든 HTTP 응답·메타·fetch에 `Cache-Control: no-store, no-cache, must-revalidate`를 적용하고, 현장 터치 패널 오조작 방지를 위한 **터치 잠금/해제 모드**(조회·모니터링 허용, 제어 차단, 2초 길게 누르기 또는 해제 코드 해제) 및 운영 모드 가드(우클릭·줌·일반 텍스트 선택·DevTools 단축키 차단)를 구현했다. 실기 PLC 배선 시험 및 48~72시간 현장 연속 운전은 `SOAK_DURATION_SEC` 확장 실행으로 수행한다.

### 2단계 인수 증적

- **COMM-01~03 / SIM-01 통과**: [논리 틱 시험](backend/src/plc/tests/comm.rs)은 Modbus와 MC 실제 세션 판정기를 정지 시계로 구동한다. 틱 4 성공, 틱 5 경계 만료, 틱 7 폐기, B의 틱 8 단독 성공을 재생하고 이벤트 열 전체를 대조한다. 내장 시뮬레이터는 재시작 후 같은 시드의 값과 요청 순서를 재현한다.
- **OPS-POLL / 마지막 성공값 보존 통과**: [독립 TCP 피어 인수 시험](tests/test_poll_acceptance.py)이 장비 5대의 요청 프레임·시각·동시 미완료 수를 관측한다. 1대 지연·단절 시 나머지 4대의 읽기, 최대 1개 미완료 요청, 백오프와 복구 후 초기화, 연속 블록 읽기를 검증한다. 클라이언트 소켓의 `TCP_NODELAY` 값은 Rust 시험에서 직접 조회한다.
- **운영 경로 통과**: 기존 가상 Modbus 서버의 연결·읽기·쓰기·타임아웃, [Edge 설정·폴링과 릴리스 WebView2 연동](frontend/scripts/smoke-hosts.mjs), Windows SCM 실제 시작·중지 및 실패 종료, x64 MSI 빌드를 확인했다. 운영 호스트와 실물 PLC 사이의 배선·모듈·펌웨어 시험을 대체하지 않는다.

### 3단계 인수 증적

- **OPS-STREAM / 바이너리 프로토콜 계약 통과**: [Rust 프레임 단위 검증](backend/src/engine/wire.rs), [TypeScript 제로 카피 디코더·비정상 패킷 거부 검증](frontend/scripts/test-binary-protocol.mjs), [3단계 WebSocket 인수 시험](tests/test_stage3_stream_lease.py)으로 10/30/60Hz 동시 독립 협상, 최초·재접속 `FullSnapshot(seq=1)` 최우선 수신, 런타임 주사율 변경(`set_hz`) 및 재동기화(`request_snapshot`), 비정상 패킷 거부를 확인했다.
- **OPS-DATA 통과**: 바이너리 WebSocket 스트림에서 단절 직후 `quality=disconnected_stale` 전환과 마지막 유효 값·시각 보존, 이전 세션 지연 응답(`0xDEAD`) 격리, 새 세션 유효 응답 후 `good` 복귀를 검증했다.
- **OPS-QUEUE 통과**: `queue_cap=4` 느린 TCP 소비자에게 백프레셔를 유발해 `queue_peak <= 4`, `queue_dropped > 0`, 소비 재개 시 `FullSnapshot` 복구를 확인했고, 동시 접속 정상 소비자(`dropped == 0`)와 Modbus PLC 폴링 주기에 영향이 없음을 검증했다.
- **OPS-LEASE 통과**: 웹/앱 6개 클라이언트 동시 `acquire` 경합에서 단 1명만 승인(`200`, 나머지 `423 Locked`), 비소유·미보유·만료 토큰의 제어 요청이 실제 TCP 피어 송신 전(`len(peer.reads) == 0`) 차단됨을 확인했다. TTL 만료 재획득, 관리자 강제 인계(`takeover`, `epoch` 증가 및 기존 토큰 즉시 무효화), 감사 이력 기록, [Edge 및 릴리스 WebView2 통합 검증](frontend/scripts/smoke-hosts.mjs)을 통과했다.

### 4단계 인수 증적

- **OPS-VIEW 통과**: [가상 스크롤 알람 버퍼·전이 감지 검증](frontend/scripts/test-ops-view-tier.mjs)에서 25,000건 대량 삽입 시 고정 상한(10,000건)·오래된 항목 폐기(`droppedCount=15,000`)·심각도/장비 필터 및 상태 전이(`device_error`/`timeout`/`recovery`) 감지를 확인했다. [Edge/WebView2 통합 스모크](frontend/scripts/smoke-polling.mjs)에서 10,000건 부하 주입 시 실제 DOM 행 수가 가시 범위(< 60개)로 제한됨과 자동 스크롤 잠금, Canvas 2D 설비·AGV 뷰포트 렌더링 및 노드 선택 시 실시간 레지스터 값 표시를 확인했다.
- **OPS-TIER 통과**: [성능 Tier 상태 머신 단위 검증](frontend/scripts/test-ops-view-tier.mjs)에서 상위 Tier 전환 시 15초 미확인 자동 롤백, 15초 내 `변경 유지` 확정, 미확인 상태로 앱 종료 후 재기동 시 잔여시간 복원 및 만료 롤백, `Auto` 모드 프레임 드롭 감지 시 하위 Tier 자동 하향을 확인했다. 브라우저 통합 시험에서 `Standard → Ultra` 전환 확인 배너·`즉시 복원`, `Lite → Standard` 확인·`변경 유지` 및 WebSocket 주사율 연동을 검증했다.

### 5단계 인수 증적

- **OPS-BUILD 통과**: `backend/Cargo.toml`·`src-tauri/Cargo.toml` 프로덕션 금지 호출(`unwrap`/`expect`/`panic`/`todo`) Clippy `-D warnings` 0건, `svelte-check` 0오류, `IHostBridge` 경계 검사 통과, 사이드카 스테이징(`scripts/stage-sidecar.mjs`) 및 Fixed Version WebView2 오프라인 번들링 구조(`src-tauri/tauri.fixed-webview2.conf.json`, `scripts/build-release.ps1`)와 최종 x64 MSI 패키징 완료.
- **OPS-HOST 통과**: [백엔드 캐시 미들웨어·서비스 CLI 단위 검증](backend/src/service.rs), [Tauri 사이드카 감지·탐색 단위 검증](src-tauri/src/sidecar.rs), [터치 잠금 상태 머신 단위 검증](frontend/scripts/test-ops-view-tier.mjs), [Edge·릴리스 WebView2·사이드카 자동기동/종료·터치 잠금·캐시 차단 통합 검증](frontend/scripts/smoke-hosts.mjs)에서 `Cache-Control: no-store, no-cache, must-revalidate` 정책, 외부 서비스 자동 감지 및 단독 실행 시 사이드카 자동 기동·`/api/health` 확인·창 종료 시 정리, 터치 잠금 시 제어 차단/조회 허용 및 2초 길게 누르기·해제 코드 해제를 확인했다.
- **OPS-SOAK 통과**: [24/7 장기 운영 Soak 인수 시험](tests/test_stage5_ops_soak.py)에서 60Hz 고빈도 스트리밍, 연속 Modbus 예외 알람 폭주, 강제 TCP/WebSocket 단절·재연결 반복 후 메모리 증가량·OS 핸들 수·활성 WS 세션 정리(`active_clients == 0`)·유한 송신 큐(`queue_peak <= capacity`)·장비 로그 상한(`<= 64`, `logs_dropped > 0`)·다중 PLC 격리 및 정상 복귀를 정량 검증했다.

## Windows 빌드 기준

x64 **MSVC** Rust 도구체인(`stable-x86_64-pc-windows-msvc`), Visual Studio Build Tools의 C++ 빌드 도구 및 Windows SDK, Node.js/npm, Tauri CLI v2를 사용한다. 두 Rust 프로젝트는 독립 Cargo 매니페스트와 잠금 파일을 사용한다. 검증 시 프론트엔드 타입·호스트 경계 검사와 정적 빌드 후 양쪽 crate의 `check` / `clippy` / `test`, 가상 PLC 통합 시험, Tauri 릴리스 빌드를 수행한다.

## 제품 MVP 구현 순서

| 단계 | 구현 범위 | 완료 기준 |
|---|---|---|
| **1. 설정과 첫 연결 (완료)** | 새로 만들기·기존 파일(JSON/TOML) 불러오기, 별도 설정 창, [PLC 참조표](PLC_REFERENCE.md) 기반 제조사 → 시리즈 → CPU → 모듈 → 프로토콜 선택. Rust 설정 API에서 검증 후 동일 볼륨 임시 파일 쓰기 → `sync_all` → 원자적 교체(`.bak` 백업 포함) | 저장한 설정을 다시 열어 동일한 값으로 내장 시뮬레이터 읽기에 성공한다. 저장 실패 시 기존 파일 또는 `.bak`로 복구 가능하다. |
| **2. 통신과 상태 집계 (완료)** | PLC별 독립 Tokio 작업, 내장 시뮬레이터·Modbus TCP·Mitsubishi MC 읽기, 중앙 집계 및 REST 시작·중지. 독립 프로세스 및 Windows Service 지원 | 장비 장애 격리와 3단계 관측 결과(연결 / 프로토콜 응답 / 데이터 읽기) 검증 완료. 위 2단계 인수 증적 참조. |
| **3. 상태 전송과 제어 (완료)** | 설정·제어는 REST, 상태는 고정 레이아웃 바이너리 WebSocket(`PLCS` v1: 버전·길이·바이트 순서·순번 명시) 및 유한 큐 드롭 정책. 단일 제어권(Lease) 획득·하트비트 갱신·반납·강제 인계 관리 | 클라이언트별 **10 / 30 / 60Hz** 전송 주기 독립 협상, 재접속 `FullSnapshot` 최우선 수신, 느린 소비자 큐 상한 격리, 동시 제어권 경합 차단 검증 완료. 위 3단계 인수 증적 참조. |
| **4. 운영 화면 (완료)** | PLC 상태·제어 패널, 가상 스크롤 알람 표, Canvas 2D AGV 뷰포트, Tier(Auto/Lite/Standard/Ultra) 전환 설정 | 알람 10,000건 이상 가상 스크롤·자동 스크롤 잠금, 정적/동적 분리 Canvas 2D 뷰포트, Tier 변경 후 15초 미확인(재기동 포함) 시 자동 롤백 및 Auto FPS 하향 검증 완료. 위 4단계 인수 증적 참조. |
| **5. 앱 패키징 및 24/7 운영 완성 (완료)** | 동일 SPA를 브라우저와 Tauri v2에서 동시 실행, 백엔드 사이드카 자동 감지·기동·종료, Fixed Version WebView2 오프라인 번들링 구조, Windows Service 제어 CLI·현장 스크립트, `Cache-Control: no-store` 캐시 차단, 터치 잠금/해제(2초 Long-Press/코드) 및 24/7 Soak 검증 | 웹·앱 동시 접속 및 재접속, 사이드카 자동 기동/종료, Fixed WebView2 오프라인 패키징 구조, 캐시 차단·터치 잠금·운영 모드 제한, 60Hz/알람 폭주/단절 반복 Soak 누수 0건 검증 완료. 위 5단계 인수 증적 참조. |

## 후속 확장 경계 (예약)

- **백엔드 연동**: 광통신 보드 DLL FFI, 인메모리 FTP, C# VisionPro 사이드카, ONNX 비전 파이프라인
- **화면/렌더러**: WebGL2(PixiJS)·Three.js 렌더러, 비전 ROI 편집기
- **호스트/전송**: Session 1 UI Watchdog, Shared Memory(Lock-Free Triple Buffer)

## 코드 품질 및 빌드 원칙

- **Rust**: 프로덕션 경로에서 `unwrap`, `expect`, `panic`, `todo` 사용 금지 (Clippy로 강제)
- **Svelte 5 / TS**: `runes: true`, `svelte-check` 통과, 일반 UI 코드에서 Tauri API 직접 import 금지 (`IHostBridge` 경유)
