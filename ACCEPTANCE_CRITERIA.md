# 실행 계약 및 24/7 운영 인수 기준

본 문서는 `PlcConnTester`의 통신 정확성(실행 계약)과 24/7 현장 운영 안정성(인수 시나리오)을 검증하기 위한 기준을 정의한다.

## 1. 핵심 통신 실행 계약 (시뮬레이터 기반)

가상 클라이언트가 요청을 보낼 때 기한 내 응답은 1회만 전달하고, 만료된 요청의 지연 응답은 반드시 폐기한다. 틱이 같으면 만료를 먼저 처리한다.

| 요구사항 ID | 입력과 실행 조건 | 기대 결과 |
|---|---|---|
| **COMM-01** 정상 응답 | 틱 0에 A 전송, 만료 틱 5, 응답 틱 4 | 틱 4에 A 성공 1회, 타임아웃 0회 |
| **COMM-02** 경계와 지연 | 같은 조건에서 응답을 틱 5 또는 7에 전달 | 두 경우 모두 틱 5에 A 타임아웃 1회, 성공 0회, 지연 응답 폐기 1회 |
| **COMM-03** 요청 간 격리 | A 만료 후 틱 6에 B 전송, 틱 7에 A 응답, 틱 8에 B 응답, B 만료 틱 11 | A의 늦은 응답을 폐기하고 B는 틱 8에 1회만 성공 |
| **SIM-01** 재현성 | 동일 코드·시나리오 버전·환경·시드에서 각 사례를 2회 실행 | 논리 틱, 이벤트 순서, 요청 ID, 종료 상태 및 판정이 모두 일치 |

## 2. 제품 단계별 24/7 운영 인수 시나리오

| 시나리오 ID · 단계 | 시험 입력·장애 주입 | 기대 결과 및 증적 |
|---|---|---|
| **OPS-CFG** · 1단계 | 설정 A → B 교체 중 쓰기 실패·파일 잠금·프로세스 종료 주입, 동시 수정 시험 | 재시작 후 완전한 A 또는 B로 열림. 손상 시 마지막 유효 `.bak` 복구 및 원인 기록. 백업 없는 최초 저장 실패 시 오류 표시. |
| **OPS-BUILD** · 1단계 | 프로덕션 Rust 금지 호출(`unwrap/expect/panic/todo`), Svelte 타입 오류, 일반 UI의 Tauri 직접 import 주입 | Clippy, `svelte-check`, 호스트 경계 검사에서 모두 검출. |
| **OPS-POLL** · 2단계 | 가상 PLC 5대(빠른 그룹 10~20ms / 느린 그룹 100~500ms) 중 1대 지연·단절 후 복구 | 장비별 미완료 요청 최대 1개, 정상 4대 폴링 유지, 장애 장비 백오프(500ms→1s→3s) 재접속, `TCP_NODELAY` 및 연속 주소 블록 읽기 확인. |
| **OPS-DATA** · 2단계 | 마지막 성공 직후 PLC 단절, 이전 세션 지연 응답 상태로 재연결 | 값마다 장비 ID·마지막 성공 시각·통신 품질 연결. 끊김과 마지막 값을 함께 표시하고 새 세션 유효 응답 후에만 정상 복귀. |
| **OPS-STREAM** · 3단계 | 동일 PLC에 Lite/Standard/Ultra(10/30/60Hz) 동시 접속, 소비자 정지·순번 누락·잘린 패킷·미지원 버전 주입 | PLC 폴링과 독립된 주기 협상, 새 세션 `FullSnapshot` 우선 적용, Rust·TS 동일 바이트 해석 일치, 오류 패킷은 상태 미덮어쓰기. |
| **OPS-QUEUE** · 2~4단계 | 상태 전송·이력 소비 지연 및 알람 연속 발생 | 큐 상한·최대 점유량·폐기 수 기록. 텔레메트리는 오래된 샘플부터 폐기. 느린 화면 1개가 다른 장비 수집을 막지 않음. |
| **OPS-LEASE** · 3단계 | 웹·앱 동시 제어권 요청, 소유자 단절 후 만료 세션에서 제어 요청 재전송 | 백엔드에서 권한과 단일 제어권 검증. 만료·비소유 요청은 장비 송신 전 거절 및 로그 기록. |
| **OPS-VIEW** · 4단계 | AGV 이동·알람 유입 중 가상 스크롤·화면 이동·반복 마운트 | 정적 배경/동적 객체 분리 Canvas 2D, TypedArray/`$state.raw` 처리, 화면 종료 후 RAF·구독·렌더러 자원 누수 없음. |
| **OPS-TIER** · 4~5단계 | 두 PC에서 Tier 변경, GPU 비활성화 요청 후 미확인 상태로 창 종료 | 클라이언트별 독립 적용, 앱 재기동 후에도 15초 미확인 시 직전 설정 롤백, 백엔드 PLC 수집 연속성 유지. |
| **OPS-HOST** · 5단계 | Windows 재부팅, 로그오프, UI 강제 종료, 웹·앱 동시 실행 | Windows Service 시작/종료, 동일 SPA 양 호스트 동작, `IHostBridge` 격리, Fixed WebView2·캐시 차단·운영 모드 제한 확인. |
| **OPS-SOAK** · 장기 시험 | 고정 부하로 48~72시간 연속 실행 + 지정 시각 지연/단절/UI 재시작 주입 | 시간대별 메모리·핸들·큐 깊이·응답 지연·복구 시간·로그 회전 기록 및 한도 충족 확인. |

## 3. 단계별 인수 검증 완료 현황 (MVP 1~5단계)

| 항목 ID | 단계 | 상태 | 자동화 검증 증적 |
|---|---|---|---|
| **COMM-01~03, SIM-01** | 2단계 | **통과** | `backend/src/plc/tests/comm.rs`, `backend/src/plc/tests.rs` |
| **OPS-CFG** | 1단계 | **통과** | `backend/src/store/tests.rs`, `backend/src/config/tests.rs` |
| **OPS-BUILD** | 1·5단계 | **통과** | `cargo clippy -D warnings`, `svelte-check`, `frontend/scripts/check-host-boundary.mjs`, `scripts/build-release.ps1`, `src-tauri/tauri.fixed-webview2.conf.json` |
| **OPS-POLL** | 2단계 | **통과** | `tests/test_poll_acceptance.py`, `backend/src/plc/session.rs` (`TCP_NODELAY`) |
| **OPS-DATA** | 2·3단계 | **통과** | `tests/test_stage3_stream_lease.py`, `tests/test_poll_acceptance.py` |
| **OPS-STREAM** | 3단계 | **통과** | `backend/src/engine/wire.rs`, `frontend/scripts/test-binary-protocol.mjs`, `tests/test_stage3_stream_lease.py` |
| **OPS-QUEUE** | 2~4단계 | **통과** | `backend/src/stream.rs`, `tests/test_stage3_stream_lease.py`, `frontend/scripts/test-ops-view-tier.mjs` |
| **OPS-LEASE** | 3단계 | **통과** | `backend/src/lease.rs`, `tests/test_stage3_stream_lease.py`, `frontend/scripts/smoke-polling.mjs` |
| **OPS-VIEW** | 4단계 | **통과** | `frontend/scripts/test-ops-view-tier.mjs`, `frontend/scripts/smoke-polling.mjs` |
| **OPS-TIER** | 4~5단계 | **통과** | `frontend/scripts/test-ops-view-tier.mjs`, `frontend/scripts/smoke-polling.mjs` |
| **OPS-HOST** | 5단계 | **통과** | `backend/src/main.rs`(캐시 차단), `backend/src/service.rs`(Windows Service CLI), `src-tauri/src/sidecar.rs`(사이드카 자동 감지·기동·종료), `frontend/scripts/smoke-hosts.mjs`, `tests/test_stage5_ops_soak.py` |
| **OPS-SOAK** | 5단계 | **통과** | `tests/test_stage5_ops_soak.py` (고빈도 60Hz·연속 알람 폭주·강제 단절/재연결 반복 메모리/핸들/큐/세션 누수 검증; 현장 장기 운전 시 `SOAK_DURATION_SEC` 확장 실행) |

## 4. 구현 전 확정 항목 (운영 기준 반영 완료)

| 대상 | 확정할 내용 |
|---|---|
| 설정 스키마 | 장비별 주소 맵·자료형·주기·알람 정의, 버전 이행, 잘못된 설정 적용 시 이전 구성 유지 방식 |
| MC 실기 대상 | 첫 대상 CPU·모듈·펌웨어, 프레임 종류(1E/3E/4E), 읽기 주소·블록 길이, 타임아웃 |
| 서비스·제어 | Windows Service 계정 및 설정·백업 경로, 제어권 유효기간·갱신·인수 조건, 중복 명령 처리 |
| 성능·운영 한도 | PLC 주기 허용 오차, 백오프 진입/해제 기준, 큐·로그 상한, 장기 시험 메모리·지연 한도 |
