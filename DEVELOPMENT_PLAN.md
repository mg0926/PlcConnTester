# PlcConnTester 개발 계획

**PlcConnTester**는 PC와 다양한 제조사의 PLC 간 연결·읽기 시험 및 24/7 운영 안정성을 검증하는 통신 테스트·모니터링 프로그램이다.

관련 문서:
- [PLC–PC 연결 참조표](PLC_REFERENCE.md)
- [실행 계약 및 24/7 운영 인수 기준](ACCEPTANCE_CRITERIA.md)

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

## 현재 상태 — 1단계

- **설정과 첫 연결**: 웹과 Tauri가 공용 설정 대화상자를 사용한다. JSON/TOML과 구형 v1 설정을 열어 검증하고 v2로 저장한다. 저장한 프로필을 다시 열어 가상 Modbus TCP 서버의 연결·응답·읽기 결과를 확인할 수 있다.
- **카탈로그**: 참조표 35행의 22개 제조사와 별도 시뮬레이터를 제조사 → 시리즈 → CPU → 모듈/포트 → 프로토콜로 조회한다. 문서 확인·조건부·도구 연결·미확인은 **문서 근거**이지 실행 드라이버 유무가 아니다. 형번이 없는 포트는 임의 모델로 대체하지 않는다. 기본 포트도 편집 가능한 서비스 기본값이다.
- **OPS-CFG**: 같은 경로의 저장·복원은 OS 잠금으로 보호한다. 유효한 이전 파일의 `.bak`과 새 본문을 각각 같은 디렉터리에서 동기화한 뒤 원자 교체한다. 원본이 손상·유실되면 유효한 `.bak`의 바이트로 원본을 복원하고 원인을 기록한다. [API 계약 및 검증 절차](docs/DEV_SETUP.md#6-1단계-설정-api)를 참조한다.
- **데스크톱 골격과 5단계의 차이**: 공용 SPA와 호스트 브리지 연결까지가 이번 범위다. Windows Service, Fixed Version WebView2 동봉, 운영 모드 제한, 48~72시간 연속 운전은 별도 인수 항목이다.

## Windows 빌드 기준

x64 **MSVC** Rust 도구체인(`stable-x86_64-pc-windows-msvc`), Visual Studio Build Tools의 C++ 빌드 도구 및 Windows SDK, Node.js/npm, Tauri CLI v2를 사용한다. 두 Rust 프로젝트는 독립 Cargo 매니페스트와 잠금 파일을 사용한다. 검증 시 프론트엔드 타입·호스트 경계 검사와 정적 빌드 후 양쪽 crate의 `check` / `clippy` / `test`, 가상 PLC 통합 시험, Tauri 릴리스 빌드를 수행한다.

## 제품 MVP 구현 순서

| 단계 | 구현 범위 | 완료 기준 |
|---|---|---|
| **1. 설정과 첫 연결** | 새로 만들기·기존 파일(JSON/TOML) 불러오기, 별도 설정 창, [PLC 참조표](PLC_REFERENCE.md) 기반 제조사 → 시리즈 → CPU → 모듈 → 프로토콜 선택. Rust 설정 API에서 검증 후 동일 볼륨 임시 파일 쓰기 → `sync_all` → 원자적 교체(`.bak` 백업 포함) | 저장한 설정을 다시 열어 동일한 값으로 내장 시뮬레이터 읽기에 성공한다. 저장 실패 시 기존 파일 또는 `.bak`로 복구 가능하다. |
| **2. 통신과 상태 집계** | PLC별 독립 Tokio 작업, 내장 시뮬레이터 및 Mitsubishi MC Protocol 읽기 드라이버, 중앙 상태 집계. 독립 프로세스 및 Windows Service 시작·종료 지원 | 한 PLC의 응답 지연·단절 중에도 다른 PLC의 읽기가 유지된다. 3단계 관측 결과(연결 / 프로토콜 응답 / 데이터 읽기)를 구분해 기록한다. |
| **3. 상태 전송과 제어** | 설정·제어는 REST, 상태는 고정 레이아웃 바이너리 WebSocket(패킷 버전·길이·바이트 순서·순번 명시). 단일 제어권(Lease) 관리 | 클라이언트별 **10 / 30 / 60Hz** 전송 주기를 PLC 폴링 주기와 독립적으로 협상한다. 재접속 시 `FullSnapshot`을 먼저 적용한다. |
| **4. 운영 화면** | PLC 상태·제어 패널, 가상 스크롤 알람 표, Canvas 2D AGV 뷰포트, Tier(Auto/Lite/Standard/Ultra) 전환 설정 | 알람 스크롤 중에도 상태가 끊김 없이 갱신된다. Tier 변경 후 15초 내 미확인 시 직전 설정으로 자동 롤백한다. |
| **5. 앱 패키징** | 동일 SPA를 브라우저와 Tauri v2에서 동시 실행. Windows 설치본에 Fixed Version WebView2 포함, `IHostBridge` 격리, 캐시 차단 및 터치 잠금/해제 제공 | 웹·앱 동시 접속 및 재접속, 런타임 포함 설치본 기동, 운영 모드 제한(줌·우클릭·선택·개발자 도구 차단)을 확인한다. |

## 후속 확장 경계 (예약)

- **백엔드 연동**: 광통신 보드 DLL FFI, 인메모리 FTP, C# VisionPro 사이드카, ONNX 비전 파이프라인
- **화면/렌더러**: WebGL2(PixiJS)·Three.js 렌더러, 비전 ROI 편집기
- **호스트/전송**: Session 1 UI Watchdog, Shared Memory(Lock-Free Triple Buffer)

## 코드 품질 및 빌드 원칙

- **Rust**: 프로덕션 경로에서 `unwrap`, `expect`, `panic`, `todo` 사용 금지 (Clippy로 강제)
- **Svelte 5 / TS**: `runes: true`, `svelte-check` 통과, 일반 UI 코드에서 Tauri API 직접 import 금지 (`IHostBridge` 경유)
