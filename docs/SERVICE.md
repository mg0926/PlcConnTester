# 백엔드를 Windows 서비스로 실행하기

서비스는 콘솔 모드와 같은 Rust 백엔드(`plc-conn-tester-backend.exe`)를 실행한다. 기본 주소는 `http://127.0.0.1:3001`이다. 콘솔과 서비스를 같은 주소에서 동시에 시작하면 두 번째 프로세스는 바인딩 오류로 종료한다. Tauri 데스크톱 앱은 실행 시 이미 가동 중인 Windows Service를 자동 감지해 중복 기동 없이 연결한다.

## 1. 현장용 스크립트로 원클릭 설치·제어 (권장)

관리자 권한 PowerShell 또는 명령 프롬프트에서 저장소 루트의 현장 스크립트를 사용한다.

```powershell
# 설치 + configs 권한 설정 + 장애 시 자동 재시작 정책(5s→10s→30s) 등록 + 즉시 시작 + 헬스 체크
.\scripts\manage-service.ps1 -Action install -StartType auto -BindAddr "127.0.0.1:3001"

# 상태 조회 / 중지 / 재시작 / 제거
.\scripts\manage-service.ps1 -Action status
.\scripts\manage-service.ps1 -Action stop
.\scripts\manage-service.ps1 -Action restart
.\scripts\manage-service.ps1 -Action uninstall
```

배치 파일 래퍼도 함께 제공한다(관리자 권한으로 실행):
- `scripts\install-service.bat`: 설치 및 시작
- `scripts\service-control.bat [start|stop|restart|status]`: 서비스 제어 및 상태 확인
- `scripts\uninstall-service.bat`: 서비스 중지 및 등록 제거

## 2. 백엔드 바이너리 내장 서비스 CLI 직접 사용

`plc-conn-tester-backend.exe` 자체에 Windows SCM 등록·제어 서브커맨드가 내장되어 있다.

```powershell
# 등록 (장애 시 5s -> 10s -> 30s 자동 재시작 복구 정책 및 설명 자동 등록)
plc-conn-tester-backend.exe service install --name PlcConnTester --start auto --account "NT AUTHORITY\LocalService" --bind 127.0.0.1:3001

# 시작 / 상태 조회 / 중지 / 제거
plc-conn-tester-backend.exe service start --name PlcConnTester
plc-conn-tester-backend.exe service status --name PlcConnTester
plc-conn-tester-backend.exe service stop --name PlcConnTester
plc-conn-tester-backend.exe service uninstall --name PlcConnTester
```

## 3. 수동 `sc.exe` 등록 및 권한 구성

1. 프로젝트 루트에서 `cargo build --release --locked --manifest-path backend/Cargo.toml`을 실행해 생성된 `plc-conn-tester-backend.exe`를 예를 들어 `C:\Program Files\PlcConnTester\`에 배치한다.
2. 브라우저에서도 SPA를 제공하려면 빌드한 `frontend\dist\`를 **실행 파일 옆의 `frontend\dist\`**에 복사한다. 없으면 REST API만 제공한다. 서비스의 작업 디렉터리는 실행 파일이 있는 폴더이므로 상대 설정 경로 `configs\default_plc.json`도 이곳 기준이다. `configs\` 폴더에만 서비스 계정(`LocalService`)의 수정 권한을 부여한다.
3. 관리자 권한 명령 프롬프트(`cmd.exe`)에서 등록·시작한다:

```bat
sc.exe create PlcConnTester type= own start= auto obj= "NT AUTHORITY\LocalService" binPath= "\"C:\Program Files\PlcConnTester\plc-conn-tester-backend.exe\" --service --bind 127.0.0.1:3001"
sc.exe qc PlcConnTester
sc.exe start PlcConnTester
sc.exe queryex PlcConnTester
curl.exe --fail http://127.0.0.1:3001/api/health
```

`START_PENDING`을 거쳐 HTTP 리스너 바인딩이 성공해야 `RUNNING`이 된다. 중지 또는 Windows 종료 통지를 받으면 `STOP_PENDING`으로 전환하고 폴링 작업과 HTTP 서버를 정리한 후 종료 코드 `0`으로 `STOPPED`를 보고한다.

## 콘솔 모드 및 경계

- 서비스 등록 없이 실행하려면 프로젝트 루트에서 `cargo run --locked --manifest-path backend/Cargo.toml`을 사용한다(`--bind <IP:PORT>` 또는 `PLC_TESTER_BIND` 지원).
- `--service`는 Windows SCM이 시작할 때만 사용한다. 일반 셸에서 직접 실행하면 SCM 연결 실패로 종료하는 것이 정상이다.
- 데스크톱 UI·WebView2는 Windows Service로 실행하지 않는다. 서비스는 백엔드 통신·상태 집계만 담당하고, 브라우저와 Tauri 데스크톱 UI는 동일 백엔드에 접속해 제어권(Lease)과 실시간 바이너리 스트림을 공유한다.
