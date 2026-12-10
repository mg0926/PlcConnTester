# PlcConnTester UI/UX 재설계 명세서 (일반 사용자 접근성 강화)

> **문서 목적:** 본 문서는 `PlcConnTester` 프론트엔드(`frontend/src/`) UI를 PLC 비전문가 및 현장 일반 사용자도 쉽게 이해하고 안전하게 조작할 수 있도록 재설계하기 위한 구현 기준입니다. 기존 비즈니스 로직과 24/7 운영 계약(`OPS-VIEW`, `OPS-TIER`, `OPS-HOST`)을 훼손하지 않고 UI/UX를 점진적으로 리팩토링합니다.

관련 문서:
- [개발 계획](DEVELOPMENT_PLAN.md)
- [실행 계약 및 24/7 운영 인수 기준](ACCEPTANCE_CRITERIA.md)
- [개발 환경 설정 및 디버깅 가이드](docs/DEV_SETUP.md)

---

## 1. 작업 지침 및 제약 사항 (Critical Constraints)

1. **기존 비즈니스 로직 및 스토어 보존**
   - Svelte 5 Runes 기반 스토어(`frontend/src/lib/*.svelte.ts`: `alarmStore`, `leaseStore`, `streamStore`, `tierStore`, `touchLockStore`)의 상태 구조와 핵심 메서드를 임의로 삭제하거나 시그니처를 깨뜨리지 않습니다.
   - 통신·상태 머신·렌더링 코어 모듈(`alarmBuffer.ts`, `api.ts`, `binaryProtocol.ts`, `catalog.ts`, `hostBridge.ts`, `opsGuard.ts`, `tierMachine.ts`, `touchLockMachine.ts`, `viewportRenderer.ts`)의 코어 로직은 그대로 유지합니다.
2. **호스트 경계 및 테스트 계약 준수**
   - 일반 UI 컴포넌트에서 `@tauri-apps/api`를 직접 import하지 않으며, 모든 호스트 차이는 `hostBridge.ts`(`IHostBridge`)를 통해서만 처리합니다.
   - `frontend/scripts/`의 기존 검증 스크립트(`check-host-boundary.mjs`, `test-binary-protocol.mjs`, `test-ops-view-tier.mjs`, `smoke-polling.mjs`, `smoke-hosts.mjs`)가 깨지지 않도록 주요 `data-testid`와 DOM 상태 계약을 유지하거나 함께 갱신합니다.
3. **프레임워크 및 스타일 규칙**
   - Svelte 5 Runes 문법(`$state`, `$derived`, `$effect`, `$props`)을 일관되게 사용합니다.
   - 무거운 외부 UI 라이브러리 추가를 지양하고, CSS 변수(Design Tokens) 기반의 반응형 스타일을 구축합니다.

---

## 2. 핵심 UX 설계 원칙 (Core UX Principles)

### 2.1 점진적 공개 (Progressive Disclosure)
- **기본 모드 (일반 사용자용):** 연결 상태 확인, 원클릭 연결 테스트, AGV/설비 현황 요약, 주요 알람 확인 등 핵심 기능만 깔끔하게 노출합니다.
- **전문가 모드 (엔지니어용):** 상단 토글을 통해 활성화하며, 상세 폴링 주소 설정, 티어 머신 제어(`TierControlBar`), 상세 프로토콜 파라미터, 로우(Raw) 데이터 디버깅 영역을 노출합니다.

### 2.2 쉬운 용어 순화 (Plain Language Mapping)
엔지니어링 용어를 일반 사용자가 직관적으로 이해할 수 있는 표현으로 대체합니다. (툴팁으로 영문 원어 병기 권장)

| 기존 기술 용어 | 일반 사용자용 권장 표현 | 툴팁/보조 설명 예시 |
| :--- | :--- | :--- |
| Stream Lease | **제어 권한** (보기 전용 / 제어 중) | 설비를 조작할 수 있는 권한 상태입니다. |
| Poll / Polling | **데이터 읽기** (실시간 확인) | PLC 장치에서 현재 값을 주기적으로 가져옵니다. |
| Attempt Stages | **연결 진단 단계** | PLC와 통신하기 위한 단계별 점검 과정입니다. |
| Candidate Status | **연결 가능 장비** | 현재 네트워크에서 응답하는 장비 상태입니다. |
| Tier Control | **화면 표시 모드** | 네트워크/장비 상태에 따른 화면 갱신 수준입니다. |
| Touch Lock | **화면 잠금 (오조작 방지)** | 실수로 버튼을 누르지 않도록 화면을 잠급니다. |

### 2.3 직관적인 상태 피드백 (Traffic Light System)
- **정상 (Green):** 연결됨, 정상 작동 중
- **주의/진행 중 (Amber):** 연결 시도 중, 지연 발생, 보기 전용 모드
- **오류/위험 (Red):** 연결 끊김, 심각한 알람 발생 (반드시 **"무엇이 문제인지"**와 **"어떻게 해결할지"** 1줄 가이드 동반)

### 2.4 오조작 방지 및 터치 친화성 (Safety & Ergonomics)
- 현장 태블릿/터치스크린 환경을 고려하여 모든 주요 버튼의 최소 터치 영역을 `44px × 44px` 이상으로 설계합니다.
- `TouchLockBar`와 `opsGuard`를 연동하여 잠금 상태에서는 제어 버튼이 시각적으로 비활성화되고, 잠금 해제 시 명확한 안내(예: "2초 길게 눌러 잠금 해제" 또는 해제 코드 입력)를 제공합니다.

---

## 3. 정보 구조(IA) 및 화면 레이아웃 설계

복잡한 단일 화면 나열 방식을 탈피하여 **[상단 상태 바 + 좌측(또는 상단) 4개 핵심 탭 + 메인 작업 영역]** 구조로 재편합니다.

```text
+-----------------------------------------------------------------------+
| [로고] PlcConnTester   [● 연결됨] [제어권: 보기전용] [🔒 잠금] [전문가모드] [⚙ 설정] |
+-------------------+---------------------------------------------------+
|                   |                                                   |
|  1. 한눈에 보기    |   [메인 콘텐츠 영역]                               |
|  2. 연결 테스트    |   - 선택된 탭에 따라 핵심 기능만 집중 배치           |
|  3. 데이터 확인    |   - 여백과 카드형(Card) UI로 시각적 피로도 최소화    |
|  4. 알람 이력      |                                                   |
|                   |                                                   |
+-------------------+---------------------------------------------------+
```

### 탭별 상세 구성
1. **한눈에 보기 (Dashboard - 기본 진입 화면)**
   - **상단 요약 카드 3개:** 현재 PLC 연결 상태 / 활성 알람 수 / 제어 권한 상태
   - **중앙 메인:** `AgvViewport.svelte` (직관적인 확대/축소/중앙 정렬 버튼 추가)
   - **하단 요약:** 최근 발생한 중요 알람 3~5건 미리보기 ("전체 보기" 클릭 시 4번 탭 이동)
2. **연결 테스트 (Connection Wizard)**
   - `CandidateStatus.svelte`와 `AttemptStages.svelte`를 통합.
   - **[연결 테스트 시작]** 대형 버튼 1개로 시작.
   - 진행 과정을 가로형 스텝 바(Stepper)로 표시 (예: `1. 네트워크 확인` → `2. 장비 응답` → `3. 프로토콜 검증` → `4. 완료`).
   - 실패 시 해당 단계에 빨간색 강조 및 쉬운 조치 안내(예: "IP 주소와 케이블 연결을 확인해 주세요").
3. **데이터 확인 (Live Data Monitor)**
   - `PollPanel.svelte`와 `PollDevice.svelte` 재구성.
   - 일반 모드: 등록된 주요 장비/태그의 현재 값을 읽기 쉬운 카드 또는 깔끔한 표 형태로 표시 (읽기 시작/일시정지 토글).
   - 전문가 모드: 폴링 주기, 원시 주소, 레지스터 상세 옵션 노출.
4. **알람 이력 (Alarms & Logs)**
   - `AlarmVirtualTable.svelte` 개선.
   - 상단에 원클릭 필터 칩 배치: `[전체]` `[심각(Error)]` `[경고(Warn)]` `[정보(Info)]` + 검색창.
   - 알람 행 클릭 시 우측 또는 하단에 쉬운 상세 설명 표시.

---

## 4. 기존 컴포넌트별 리팩토링 매핑 가이드

| 기존 파일 | 리팩토링 목표 및 구현 방향 |
| :--- | :--- |
| `App.svelte` | 전체 레이아웃 셸(Shell) 역할로 단순화. 상단 글로벌 헤더, 탭 네비게이션, `isExpertMode` 전역 UI 상태 관리. |
| `StreamLeaseBar.svelte` | 상단 헤더 내부의 컴팩트한 상태 배지(Pill)로 통합. 클릭 시 팝오버로 제어권 요청/반납 버튼 제공. |
| `TouchLockBar.svelte` | 상단 헤더의 명확한 자물쇠 토글 버튼으로 배치. 잠금 시 화면 상단에 얇은 안내 배너 표시. |
| `TierControlBar.svelte` | 기본 모드에서는 숨김(자동 모드 표시만 유지). **전문가 모드** 활성화 시 헤더 하단 또는 설정 영역에 표시. |
| `ConfigDialog.svelte` | 긴 단일 폼을 **3개 탭(1. 기본 연결 / 2. 장비 및 프로토콜 / 3. 고급 설정)**으로 분리. 입력 필드에 플레이스홀더와 예시값(예: `192.168.0.10`) 제공. |
| `AttemptStages.svelte` | 텍스트 로그 나열 대신 시각적 스텝 인디케이터(아이콘 + 진행률 + 상태 색상)로 변경. |
| `CandidateStatus.svelte` | 카드 형태로 장비 이름, IP, 응답 상태를 배지로 표시하고 클릭 시 바로 선택/테스트 가능하게 개선. |
| `PollPanel.svelte` / `PollDevice.svelte` | 장치별 상태 카드화. 값 변경 시 미세한 하이라이트 애니메이션으로 실시간 갱신 여부 인지 강화. |
| `AgvViewport.svelte` | 캔버스 외곽에 플로팅 툴바(확대 `+`, 축소 `-`, 화면 맞춤 `⟲`)를 배치해 마우스 휠을 모르는 사용자도 쉽게 조작 가능하게 함. |
| `AlarmVirtualTable.svelte` | 가상 스크롤 성능은 유지하되, 행 높이 확대(최소 `40px`), 심각도별 좌측 컬러 바(Color Strip) 적용으로 가독성 향상. |

---

## 5. 디자인 시스템 (Design Tokens)

`frontend/src/app.css`를 신규 생성하여 `frontend/src/main.ts`에서 import하고, 아래 CSS 변수를 정의해 일관된 룩앤필을 유지합니다.

```css
:root {
  /* 배경 및 표면 (라이트 모드 기본 - 현장 가독성 우선) */
  --bg-app: #f4f6f9;
  --bg-surface: #ffffff;
  --bg-subtle: #eef2f6;
  --border-color: #dce3ec;

  /* 텍스트 (고대비 WCAG AA 이상 준수) */
  --text-primary: #1a202c;
  --text-secondary: #4a5568;
  --text-muted: #718096;

  /* 브랜드 및 상태 색상 */
  --color-primary: #2563eb;       /* 주요 액션 버튼 */
  --color-primary-hover: #1d4ed8;
  --color-success: #16a34a;       /* 연결됨 / 정상 */
  --color-success-bg: #dcfce7;
  --color-warning: #d97706;       /* 주의 / 진행 중 */
  --color-warning-bg: #fef3c7;
  --color-danger: #dc2626;        /* 오류 / 끊김 */
  --color-danger-bg: #fee2e2;

  /* 간격 및 라운드 */
  --radius-sm: 6px;
  --radius-md: 10px;
  --radius-lg: 14px;
  --touch-min: 44px;
}
```

---

## 6. 단계별 구현 로드맵 (Implementation Plan)

한 번에 모든 파일을 수정하지 않고 아래 순서대로 점진적 구현 및 검증을 진행합니다.

- **Phase 1: 디자인 토큰 및 앱 셸(Shell) 구축**
  - `frontend/src/app.css` 전역 CSS 변수 정의 및 `frontend/src/main.ts` 연결.
  - `App.svelte`에 상단 헤더 + 4개 탭 네비게이션 + `전문가 모드` 토글 구현.
  - `StreamLeaseBar`, `TouchLockBar`를 상단 헤더에 맞게 컴팩트하게 리팩토링.
- **Phase 2: 연결 테스트 및 설정 UX 개선**
  - `AttemptStages`, `CandidateStatus`를 스텝퍼/카드 UI로 개선.
  - `ConfigDialog`를 탭 구조(기본/프로토콜/고급)로 분리 및 입력 검증 메시지 순화.
- **Phase 3: 모니터링 및 알람 화면 고도화**
  - `AgvViewport` 플로팅 컨트롤 추가 및 대시보드 통합.
  - `PollPanel` / `PollDevice` 카드형 레이아웃 적용.
  - `AlarmVirtualTable` 필터 칩, 검색, 가독성 스타일 적용.
- **Phase 4: 회귀 테스트 및 검증**
  - `frontend/` 기준 정적·단위 검증 통과 확인:
    - `npm run check` (`check-host-boundary.mjs`, `test-binary-protocol.mjs`, `test-ops-view-tier.mjs`, `svelte-check`)
    - `npm run build` (Vite 프로덕션 번들 빌드)
  - 브라우저 및 호스트 통합 검증 통과 확인:
    - `npm run test:browser` 또는 `npm run test:hosts` (`smoke-hosts.mjs` / `smoke-polling.mjs`)
