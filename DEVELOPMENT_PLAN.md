# PlcConnTester 개발 계획

**PlcConnTester**는 PC와 다양한 제조사의 PLC 간 연결·읽기 시험 및 24/7 운영 안정성을 검증하는 통신 테스트·모니터링 프로그램이다.

관련 문서:
- [PLC–PC 연결 참조표](PLC_REFERENCE.md)
- [실행 계약 및 24/7 운영 인수 기준](ACCEPTANCE_CRITERIA.md)

## 기술 스택

| 계층 | 기술 구성 | 역할 |
|---|---|---|
| 백엔드 | **Rust / Tokio** | PLC별 독립 비동기 폴링, 중앙 상태 집계, 설정 파일 검증·원자적 저장, 독립 프로세스 및 Windows Service 지원 |
| 통신 인터페이스 | **REST API + 바이너리 WebSocket** | 설정·제어는 REST, 실시간 상태 스트리밍은 고정 레이아웃 바이너리 WebSocket (`ArrayBuffer` / `TypedArray`) |
| 프론트엔드 | **Svelte 5 / TypeScript** (정적 SPA) | 설정 UI, PLC 상태·제어 패널, 가상 스크롤 알람 표, Canvas 2D AGV 뷰포트 |
| 데스크톱 앱 | **Tauri v2** | 브라우저와 동일 SPA 산출물 공유, Windows Fixed Version WebView2 포함, OS 기능은 `IHostBridge`로 격리 |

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
