# 백엔드를 Windows 서비스로 실행하기

서비스는 콘솔 모드와 같은 Rust 백엔드(`plc-conn-tester-backend.exe`)를 실행한다. 기본 주소는 `http://127.0.0.1:3001`이다. 콘솔과 서비스를 같은 주소에서 동시에 시작하면 두 번째 프로세스는 바인딩 오류로 종료한다.

## 설치 및 시작

1. 프로젝트 루트에서 `cargo build --release --locked --manifest-path backend/Cargo.toml`을 실행한다. 생성된 `backend\target\release\plc-conn-tester-backend.exe`를 예를 들어 `C:\Program Files\PlcConnTester\`에 배치한다. `CARGO_TARGET_DIR`를 지정했다면 해당 출력 디렉터리를 사용한다.
2. 브라우저에서도 SPA를 제공하려면 빌드한 `frontend\dist\`를 **실행 파일 옆의 `frontend\dist\`**에 복사한다. 없으면 REST API만 제공한다. 서비스의 작업 디렉터리는 실행 파일이 있는 폴더이므로 상대 설정 경로 `configs\default_plc.json`도 이곳 기준이다. 기본 경로에 저장할 경우 `configs\`를 미리 만들고 예제의 `LocalService` 계정에 **그 폴더만** 수정 권한을 준다(잠금·임시 파일·백업·교체에 필요). 실행 파일과 정적 자산에는 읽기/실행 권한만 있으면 된다.
3. 다음은 **관리자 권한 명령 프롬프트(`cmd.exe`)** 예시다. `binPath=` 뒤의 공백과 실행 파일 경로를 감싸는 따옴표를 유지한다.

```bat
sc.exe create PlcConnTester type= own start= demand obj= "NT AUTHORITY\LocalService" binPath= "\"C:\Program Files\PlcConnTester\plc-conn-tester-backend.exe\" --service"
sc.exe qc PlcConnTester
sc.exe start PlcConnTester
sc.exe queryex PlcConnTester
curl.exe --fail http://127.0.0.1:3001/api/health
```

`qc`의 `BINARY_PATH_NAME`에 따옴표로 묶인 전체 실행 파일 경로와 그 뒤의 `--service`가 보여야 한다. `START_PENDING`을 거쳐 HTTP 리스너 바인딩이 성공해야 `RUNNING`이 된다. `queryex`의 PID와 `/api/health`를 함께 확인하면 같은 주소에서 이미 실행 중인 콘솔 프로세스를 서비스로 오인하지 않을 수 있다. 서비스 상태 조회와 PLC 연결 상태는 별개다. 바인드 주소를 바꿀 때는 서비스 프로세스가 받는 환경에 `PLC_TESTER_BIND`를 설정한다. 설치 명령을 실행한 셸의 임시 환경 변수는 서비스에 전달되지 않는다.

## 중지 및 제거

```bat
sc.exe interrogate PlcConnTester
sc.exe stop PlcConnTester
sc.exe queryex PlcConnTester
```

`interrogate`는 상태를 바꾸지 않는다. 중지 또는 Windows 종료 통지를 받으면 `STOP_PENDING`으로 전환하고, 콘솔의 `Ctrl+C`와 같은 서버 종료 경로에서 폴링 작업과 HTTP 서버를 정리한 후 `STOPPED`를 보고한다. 빠른 전이는 조회 시 보이지 않을 수 있다. 정상 종료 코드는 `0`이다. 시작 실패 등에서는 `sc.exe query`의 `WIN32_EXIT_CODE`(예: 주소 사용 중 `10048`) 또는 `SERVICE_EXIT_CODE`를 확인한다.

서비스를 완전히 제거하려면 `STOPPED` 확인 후 `sc.exe delete PlcConnTester`를 실행한다. 이 명령은 서비스 등록만 제거하며 실행 파일과 설정은 남는다.

## 콘솔 모드와 지원 범위

- 서비스 등록 없이 실행하려면 프로젝트 루트에서 `cargo run --locked --manifest-path backend/Cargo.toml`을 사용한다. 콘솔은 호출한 작업 디렉터리를 유지하며 `Ctrl+C`로 종료한다. `--service`는 SCM이 시작할 때만 사용한다. 일반 셸에서 직접 붙여 실행하면 SCM 연결 실패로 종료하는 것이 정상이다.
- 위 등록 예시는 수동 시작(`demand`)이다. 운영자가 부팅 시 자동 시작을 원할 때만 `sc.exe config PlcConnTester start= auto`로 변경한다. 서비스 기동 자체가 저장된 설정을 읽거나 중지된 PLC 폴링을 재개한다는 뜻은 아니다.
- 데스크톱 UI·WebView2를 서비스로 실행하거나 설치하지 않는다. Tauri 설치본의 서비스 자동 등록, 서비스 계정 생성, 장애 복구 정책, Windows 이벤트 로그 전용 출력, 재부팅·장시간 운전 인수 검증도 이 절차에 포함되지 않는다.

Windows 실동작 시험에서는 임시 `LocalService` 서비스에서 포트 충돌 시 `STOPPED / 10048`, 포트 해제 후 `RUNNING`과 `/api/health`, 실행 파일 기준 정적 파일 제공, `interrogate`, 중지 시 `STOP_PENDING → STOPPED / 0`을 확인했다. 시험 등록은 삭제했다. 별도의 콘솔에서도 실제 `Ctrl+C`로 종료 코드 `0`을 확인했다.
