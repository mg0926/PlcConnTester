# PLC–PC 연결 테스트 개발 참조

PC에서 PLC에 접속해 지정된 주소나 태그를 읽는 시험을 기준으로 제조사별 연결 후보와 데이터 구조를 정의한다. 실제 지원 여부는 CPU 형번, 펌웨어, 장착 통신 모듈, PLC 프로젝트 설정에 따라 결정된다.

## UI 선택 흐름

1. **제조사** → **시리즈** → **CPU 형번** 선택 (형번 미상 시 시리즈 후보 조회)
2. 사용할 **CPU 포트** 또는 **통신 모듈** 지정
3. 해당 조합에 등록된 **인터페이스 / 프로토콜** 선택 (예: `Ethernet / Modbus TCP`, `RS-485 / Modbus RTU`)
4. **접속 정보**와 **시험용 주소/태그**를 입력하고 읽기 실행

상태 표기 기준:
- **문서 확인**: 기재된 구성의 데이터 통신 기능이 제조사 문서에 명시됨
- **조건부**: 모듈·역할·서비스 설정의 추가 확인 필요
- **도구 연결**: 개발 도구 연결이 문서에 명시됨 (공개 데이터 읽기 프로토콜은 별도 확인)

## 제조사·시리즈별 연결 후보

| 제조사 | 시리즈·구성 | PC 연결 시험 후보 | 상태·비고 |
|---|---|---|---|
| LS ELECTRIC | XGB + FEnet | Ethernet / XGT 전용 TCP·UDP, Modbus TCP | 장착 모듈 서비스 설정 확인 |
| LS ELECTRIC | XGB + Cnet | 시리얼 / XGT 전용, Modbus RTU·ASCII 서버 | 문서 확인 |
| LS ELECTRIC | XGT(XGK·XGI·XGR), MASTER-K, GLOFA-GM | Ethernet / FEnet 전용, 시리얼 / Cnet 전용 | 조건부 (모듈별 전용 프레임·Modbus 확인) |
| Mitsubishi Electric | MELSEC iQ-F(FX5), iQ-R, iQ-L | Ethernet / SLMP·MC | CPU·포트별 지원 프레임 확인 |
| Mitsubishi Electric | MELSEC-Q·L·QnA | Ethernet / MC, 시리얼 / 지원 모듈 MC | 조건부 (프레임·모듈 확인) |
| Mitsubishi Electric | MELSEC-A·AnS + AJ71E71N3-T 계열 | Ethernet / MC A 호환 1E | 문서 확인 (구형 시리얼은 모듈별 확인) |
| Mitsubishi Electric | MELSEC-F(FX1·FX2·FX3) | 지원 Ethernet 모듈 MC, 구형 FX 시리얼 Computer Link | 조건부 |
| Siemens | S7-1200·1200 G2, S7-1500, ET 200SP | Ethernet / S7, Modbus TCP, OPC UA, TCP·UDP, 시리얼 / Modbus RTU | 조건부 (CPU·펌웨어·기능 활성화 확인) |
| Siemens | S7-300·400 | Ethernet / S7·Modbus TCP, MPI·PROFIBUS, 시리얼 / Modbus RTU | 조건부 (CPU·CP·PC 어댑터 확인) |
| Siemens | S7-200, S7-200 SMART, LOGO! | S7-200(PPI·Freeport·CP), SMART(S7·Modbus TCP/RTU), LOGO!(S7·Modbus TCP) | 조건부 (3개 제품군 별도 등록) |
| Omron | NJ·NX | Ethernet / EtherNet/IP, FINS/UDP·TCP, 시리얼 / Host Link | CPU별 FINS UDP/TCP 지원 확인 |
| Omron | CJ1·CJ2·CS1, CP1E·CP1L·CP1H·CP2E | Ethernet / FINS·EIP, 시리얼 / Host Link | 조건부 |
| Rockwell / Allen-Bradley | ControlLogix·CompactLogix | Ethernet / CIP 태그, 시리얼 / DF1 | CPU 경로와 슬롯 확인 |
| Rockwell / Allen-Bradley | Micro800 | Modbus TCP, EtherNet/IP, RS-232 CIP Serial, Modbus RTU | 문서 확인 (형번별 개별 검증) |
| Rockwell / Allen-Bradley | MicroLogix·SLC 500·PLC-5 | Ethernet / PCCC, 시리얼 / DF1·DH-485·DH+ | 조건부 (형번·브리지 경로 구분) |
| Schneider Electric | Modicon M171~M580 | Ethernet / Modbus TCP·EtherNet/IP, 시리얼 / Modbus RTU | 모델·모듈별 서버 기능 확인 |
| Schneider Electric | Premium·Quantum·Momentum | Modbus TCP·RTU·Plus | 조건부 |
| Delta | DVP 시리즈 | Ethernet / Modbus TCP, 시리얼 / Modbus RTU·ASCII | 조건부 |
| Delta | AS300·AS500·AX-3, AH 시리즈 | Ethernet / Modbus TCP·EtherNet/IP·OPC UA | 문서 확인 |
| Panasonic | FP0H, FP7, FP0R·FPΣ·FP-X·FP-XH·FP2 | Ethernet / MEWTOCOL-COM·DAT, Modbus TCP, MC, 시리얼 / MEWTOCOL·Modbus RTU | FP0H/FP7 문서 확인, 나머지 모델별 확인 |
| KEYENCE | KV Nano + KV-NC1EP | Ethernet / KV Host Link, MC, EtherNet/IP | 문서 확인 |
| KEYENCE | KV-X·8000·7500·7300·5000·3000 | Host Link·MC/SLMP, Modbus TCP·RTU, EtherNet/IP, KV Socket | 조건부 |
| Beckhoff | CX, TwinCAT PLC | Ethernet / ADS(IP, AMS Net ID, 포트), OPC UA, Modbus TCP | ADS 파라미터 필수 |
| ABB | AC500 V3·AC500-eCo V3 | Ethernet / Modbus TCP·OPC UA, 시리얼 / Modbus RTU | V3 문서 확인 (구형 V2 추가 조사) |
| 오토닉스 | LP-S044·S070·A070·A104 | atLogic (Ethernet·USB·시리얼) | 도구 연결 (공개 읽기 프로토콜 추가 확인) |
| 요코가와 | FA-M3·FA-M3R, e-RT3 | Ethernet / PC Link(ASCII·바이너리)·Modbus TCP, 시리얼 / PC Link ASCII | F3SP71/76 Modbus TCP 문서 확인 |
| IDEC | FC6A MICROSmart | Ethernet / Modbus TCP·EtherNet/IP UCMM, 시리얼 / Modbus RTU | 포트별 역할·매핑 확인 |
| WAGO | PFC200 2세대 | Ethernet / Modbus TCP·OPC UA, 시리얼 / Modbus RTU | 형번·런타임별 확인 |
| Phoenix Contact | PLCnext AXC F (예: 2152) | Ethernet / OPC UA, Modbus TCP·RTU(라이브러리) | 조건부 |
| FATEK | FBs | 시리얼 / FATEK 전용, Modbus RTU·ASCII | 문서 확인 |
| JTEKT | TOYOPUC PC10·Plus | Ethernet / Computer Link | CPU·모듈·PC10 모드 확인 |
| Fuji Electric | MICREX-SX·MICREX-F | SX Ethernet, F Tlink | 읽기 명령 사양 모듈별 확보 필요 |
| Hitachi | HIDIC-EHV | Ethernet | 읽기 명령·주소 CPU별 확보 필요 |
| Unitronics | UniStream | Ethernet / Modbus TCP·EtherNet/IP, 시리얼 / Modbus RTU | PLC 역할·매핑 확인 |
| AutomationDirect | CLICK·Productivity, DirectLOGIC | Ethernet / Modbus TCP | CPU별 서버 기능·주소 매핑 확인 |

## 드라이버 전달 정보 및 관측 결과

| 항목 | 저장·전달할 값 |
|---|---|
| 장비 식별 | 제조사, 시리즈, CPU 형번, 펌웨어, 통신 모듈, 사용 포트 |
| 방식 식별 | 인터페이스, 프로토콜, TCP/UDP 또는 시리얼, 프레임 변형, PLC 역할 |
| 접속 설정 | Ethernet(IP·포트·슬롯·라우팅) 또는 시리얼(COM 포트·속도·패리티·정지 비트·국번) |
| 읽기 설정 | 주소 또는 태그, 데이터 형식·길이, (필요 시) Modbus Unit ID·주소 기준 / OPC UA 노드·보안 설정 |
| 관측 결과 | 연결 상태, 프로토콜 응답 여부, 읽은 값 또는 장비 오류, 타임아웃, 실행 로그 |

> **3단계 분리 판정 원칙**: Ethernet(또는 시리얼) **연결 상태**, **프로토콜 응답 여부**, **데이터 읽기 성공 여부**를 각각 독립 표시한다. 예: TCP 연결은 성공했으나 PLC가 주소 오류를 응답한 경우 → 연결 성공 / 프로토콜 응답 성공 / 데이터 읽기 실패.
