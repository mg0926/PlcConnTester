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

실제 호스트 시험에는 설치된 Edge와 WebView2가 필요하다. 아래 검증으로 백엔드와 릴리스를 빌드한 뒤, 3001번 포트가 비어 있을 때 `npm --prefix frontend run test:hosts`를 실행한다. 시험은 전용 Rust 백엔드를 기동하고 Edge에서 화면·카탈로그·콘솔을 검사한다. 동시에 릴리스 WebView2 전용 임시 프로필을 열어 `http://tauri.localhost`에서 실제로 온 요청에 같은 카탈로그가 반환되는지 확인한다. `CARGO_TARGET_DIR`를 따로 지정했다면 `npm --prefix frontend run test:hosts -- <릴리스 exe 절대경로>`로 전달한다.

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
