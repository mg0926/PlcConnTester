use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolCandidate {
    pub interface: &'static str,
    pub protocol: &'static str,
    pub default_port: Option<u16>,
    pub status: &'static str,
    pub note: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleEntry {
    pub module: &'static str,
    pub candidates: Vec<ProtocolCandidate>,
    // Actual v1 selector; not always the CPU or module name (e.g. "XGK + FEnet").
    #[serde(skip)]
    legacy_choice: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuEntry {
    pub cpu: &'static str,
    pub modules: Vec<ModuleEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesEntry {
    pub series: &'static str,
    pub modules_or_cpus: Vec<&'static str>,
    pub candidates: Vec<ProtocolCandidate>,
    #[serde(default)]
    pub cpus: Vec<CpuEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorEntry {
    pub vendor: &'static str,
    pub series_list: Vec<SeriesEntry>,
}

const ETH: &str = "Ethernet";
const SERIAL: &str = "Serial";
const CONFIRMED: &str = "문서 확인";
const CONDITIONAL: &str = "조건부";
const UNKNOWN: &str = "미확인";
const TOOL: &str = "도구 연결";

const SIM_VENDOR: &str = "Simulator (내장/가상 PLC)";
const SIM_SERIES: &str = "Mock Modbus TCP Server";
const SIM_LEGACY: &str = "scripts/mock_plc_server.py (127.0.0.1:5020)";
const SIM_MODULE: &str = "mock_plc_server.py";

// Each reference row applies the same candidate set to its listed CPUs. Keep
// the original v1 selector alongside the CPU so aliases do not require parsing
// display names. An unspecified module is grouped by interface, not assumed
// to be a built-in port or any particular manufacturer's hardware.
struct SeriesSpec {
    series: &'static str,
    choices: Vec<(&'static str, &'static str)>, // (old selector, CPU or CPU family)
    module: Option<&'static str>,
    candidates: Vec<ProtocolCandidate>,
}

fn series(series: &'static str, cpus: &[&'static str]) -> SeriesSpec {
    SeriesSpec {
        series,
        choices: cpus.iter().map(|&cpu| (cpu, cpu)).collect(),
        module: None,
        candidates: Vec::new(),
    }
}

fn module_series(
    series: &'static str,
    module: &'static str,
    choices: &[(&'static str, &'static str)],
) -> SeriesSpec {
    SeriesSpec {
        series,
        choices: choices.to_vec(),
        module: Some(module),
        candidates: Vec::new(),
    }
}

fn unspecified_module(interface: &'static str) -> &'static str {
    match interface {
        ETH => "Ethernet 포트/모듈 (형번 미지정)",
        SERIAL => "시리얼 포트/모듈 (형번 미지정)",
        "RS-232" => "RS-232 포트/모듈 (형번 미지정)",
        "MPI" => "MPI 포트/어댑터 (형번 미지정)",
        "PROFIBUS" => "PROFIBUS 포트/어댑터 (형번 미지정)",
        "Modbus Plus" => "Modbus Plus 포트/모듈 (형번 미지정)",
        "USB" => "USB 포트 (형번 미지정)",
        "Tlink" => "Tlink 포트/모듈 (형번 미지정)",
        "CP (인터페이스 미확인)" => "CP (형번 미확인)",
        UNKNOWN => "통신 포트/모듈 (인터페이스 미확인)",
        other => other,
    }
}

impl SeriesSpec {
    fn via(mut self, module: &'static str) -> Self {
        self.module = Some(module);
        self
    }

    fn finish(self) -> SeriesEntry {
        let mut cpus = Vec::new();
        let mut modules_or_cpus = Vec::new();
        for (legacy_choice, cpu) in self.choices {
            modules_or_cpus.push(legacy_choice);
            let mut modules: Vec<ModuleEntry> = Vec::new();
            for candidate in &self.candidates {
                let module = self
                    .module
                    .unwrap_or_else(|| unspecified_module(candidate.interface));
                if let Some(entry) = modules.iter_mut().find(|m| m.module == module) {
                    entry.candidates.push(candidate.clone());
                } else {
                    modules.push(ModuleEntry {
                        module,
                        candidates: vec![candidate.clone()],
                        legacy_choice,
                    });
                }
            }
            cpus.push(CpuEntry { cpu, modules });
        }
        SeriesEntry {
            series: self.series,
            modules_or_cpus,
            candidates: self.candidates,
            cpus,
        }
    }

    fn with(
        mut self,
        status: &'static str,
        note: &'static str,
        paths: &[(&'static str, &[&'static str])],
    ) -> Self {
        for &(interface, protocols) in paths {
            for &protocol in protocols {
                self.candidates.push(ProtocolCandidate {
                    interface,
                    protocol,
                    // Prefill previously known service ports, not a guarantee of
                    // the port configured on a particular CPU/module.
                    default_port: match (interface, protocol) {
                        (ETH, "Modbus TCP") => Some(502),
                        (ETH, "S7") => Some(102),
                        (ETH, "OPC UA") => Some(4840),
                        (ETH, "EtherNet/IP" | "CIP 태그") => Some(44818),
                        (ETH, "FINS/TCP" | "FINS/UDP") => Some(9600),
                        (ETH, "ADS") => Some(48898),
                        _ => None,
                    },
                    status,
                    note,
                });
            }
        }
        self
    }
}

fn vendor(vendor: &'static str, series_list: Vec<SeriesSpec>) -> VendorEntry {
    VendorEntry {
        vendor,
        series_list: series_list.into_iter().map(SeriesSpec::finish).collect(),
    }
}

fn catalog_series(vendor: &str, series: &str) -> Option<(&'static str, &'static SeriesEntry)> {
    static CATALOG: OnceLock<Vec<VendorEntry>> = OnceLock::new();
    let v = CATALOG
        .get_or_init(build_plc_catalog)
        .iter()
        .find(|v| v.vendor == vendor)?;
    Some((v.vendor, v.series_list.iter().find(|s| s.series == series)?))
}

/// Resolve only a complete, historically selectable v1 path. Do not select a
/// similar CPU, an arbitrary sibling module, or a protocol on another interface.
pub fn resolve_legacy(
    vendor: &str,
    series: &str,
    cpu_or_module: &str,
    interface: &str,
    protocol: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    let vendor = if vendor == "Simulator" {
        SIM_VENDOR
    } else {
        vendor
    };
    let (vendor, entry) = catalog_series(vendor, series)?;
    let choice = if (vendor, series, cpu_or_module) == (SIM_VENDOR, SIM_SERIES, SIM_MODULE) {
        SIM_LEGACY
    } else {
        cpu_or_module
    };
    entry.cpus.iter().find_map(|cpu| {
        let module = cpu.modules.iter().find(|m| {
            m.legacy_choice == choice
                && m.candidates
                    .iter()
                    .any(|c| (c.interface, c.protocol) == (interface, protocol))
        })?;
        Some((vendor, cpu.cpu, module.module))
    })
}

/// Look up a canonical v2 selection. Aliases are intentionally exclusive to v1.
pub fn find_candidate(
    vendor: &str,
    series: &str,
    cpu: &str,
    module: &str,
    interface: &str,
    protocol: &str,
) -> Option<ProtocolCandidate> {
    let (_, entry) = catalog_series(vendor, series)?;
    let cpu = entry.cpus.iter().find(|c| c.cpu == cpu)?;
    let module = cpu.modules.iter().find(|m| m.module == module)?;
    module
        .candidates
        .iter()
        .find(|c| (c.interface, c.protocol) == (interface, protocol))
        .cloned()
}

// Keep the rows below in PLC_REFERENCE.md table order for side-by-side reviews.
#[rustfmt::skip]
pub fn build_plc_catalog() -> Vec<VendorEntry> {
    // The local simulator listens on its own port, independently of physical devices.
    let simulator = vendor(SIM_VENDOR, vec![SeriesSpec {
        series: SIM_SERIES,
        choices: vec![(SIM_LEGACY, "가상 PLC")],
        module: Some(SIM_MODULE),
        candidates: vec![ProtocolCandidate {
            interface: ETH, protocol: "Modbus TCP", default_port: Some(5020), status: CONFIRMED,
            note: "로컬 가상 Modbus TCP 시뮬레이터 (Coils / Holding Registers)",
        }],
    }, series("내장 결정적 시뮬레이터", &["가상 PLC"]).via("인프로세스")
        .with(CONFIRMED, "외부 서버 불필요 · 동일 시드/설정에서 같은 순서로 재생", &[("Internal", &["Seeded simulator"])])]);

    const LS_MODULE: &str = "모듈별 전용 프레임·Modbus 확인. Modbus 지원은 확인 전 후보로 등록하지 않음.";
    const PANASONIC: &[(&str, &[&str])] = &[(ETH, &["MEWTOCOL-COM", "MEWTOCOL-DAT", "Modbus TCP", "MC"]), (SERIAL, &["MEWTOCOL", "Modbus RTU"])];
    const ATLOGIC: &str = "atLogic 개발 도구 연결 전용. 공개 읽기 프로토콜 추가 확인.";
    const YOKOGAWA_ETH: &[(&str, &[&str])] = &[(ETH, &["PC Link ASCII", "PC Link 바이너리"])];

    vec![
        simulator,
        vendor("LS ELECTRIC", vec![
            module_series("XGB + FEnet", "FEnet", &[("FEnet", "XGB")]).with(CONDITIONAL, "장착 모듈 서비스 설정 확인", &[(ETH, &["XGT 전용 TCP", "XGT 전용 UDP", "Modbus TCP"])]),
            module_series("XGB + Cnet", "Cnet", &[("Cnet", "XGB")]).with(CONFIRMED, "Cnet 시리얼 전용 통신 및 Modbus RTU·ASCII 서버", &[(SERIAL, &["XGT 전용", "Modbus RTU", "Modbus ASCII"])]),
            module_series("XGT / MASTER-K / GLOFA-GM + FEnet", "FEnet", &[("XGK + FEnet", "XGK"), ("XGI + FEnet", "XGI"), ("XGR + FEnet", "XGR"), ("MASTER-K + FEnet", "MASTER-K"), ("GLOFA-GM + FEnet", "GLOFA-GM")]).with(CONDITIONAL, LS_MODULE, &[(ETH, &["FEnet 전용"])]),
            module_series("XGT / MASTER-K / GLOFA-GM + Cnet", "Cnet", &[("XGK + Cnet", "XGK"), ("XGI + Cnet", "XGI"), ("XGR + Cnet", "XGR"), ("MASTER-K + Cnet", "MASTER-K"), ("GLOFA-GM + Cnet", "GLOFA-GM")]).with(CONDITIONAL, LS_MODULE, &[(SERIAL, &["Cnet 전용"])]),
        ]),
        vendor("Mitsubishi Electric", vec![
            series("MELSEC iQ-F(FX5) / iQ-R / iQ-L", &["iQ-F(FX5)", "iQ-R", "iQ-L"]).with(CONDITIONAL, "CPU·포트별 지원 프레임 확인", &[(ETH, &["SLMP", "MC"])]),
            series("MELSEC-Q / L / QnA (Ethernet)", &["MELSEC-Q", "MELSEC-L", "MELSEC-QnA"]).with(CONDITIONAL, "프레임·모듈 확인", &[(ETH, &["MC"])]),
            series("MELSEC-Q / L / QnA (시리얼 지원 모듈)", &["MELSEC-Q", "MELSEC-L", "MELSEC-QnA"]).via("시리얼 MC 지원 모듈 (형번 미지정)").with(CONDITIONAL, "프레임·모듈 확인 (시리얼 MC 지원 모듈)", &[(SERIAL, &["MC"])]),
            // v1 identified only the module family; do not infer an exact CPU.
            module_series("MELSEC-A / AnS + AJ71E71N3-T 계열", "AJ71E71N3-T 계열", &[("AJ71E71N3-T 계열", "MELSEC-A / AnS")]).with(CONFIRMED, "MC A 호환 1E. 구형 시리얼은 모듈별 확인", &[(ETH, &["MC A 호환 1E"])]),
            series("MELSEC-F (Ethernet 지원 모듈)", &["FX1", "FX2", "FX3"]).via("MC 지원 Ethernet 모듈 (형번 미지정)").with(CONDITIONAL, "MC 지원 Ethernet 모듈 확인", &[(ETH, &["MC"])]),
            series("MELSEC-F (구형 FX 시리얼)", &["FX1", "FX2", "FX3"]).with(CONDITIONAL, "구형 FX 시리얼 Computer Link 지원 확인", &[(SERIAL, &["Computer Link"])]),
        ]),
        vendor("Siemens", vec![
            series("S7-1200 / S7-1500 / ET 200SP", &["S7-1200", "S7-1200 G2", "S7-1500", "ET 200SP"]).with(CONDITIONAL, "CPU·펌웨어·기능 활성화 확인", &[(ETH, &["S7", "Modbus TCP", "OPC UA", "TCP", "UDP"]), (SERIAL, &["Modbus RTU"])]),
            series("S7-300 / S7-400", &["S7-300", "S7-400"]).with(CONDITIONAL, "CPU·CP·PC 어댑터 확인", &[(ETH, &["S7", "Modbus TCP"]), ("MPI", &["MPI"]), ("PROFIBUS", &["PROFIBUS"]), (SERIAL, &["Modbus RTU"])]),
            series("S7-200", &["S7-200"]).with(CONDITIONAL, "S7-200 전용 후보 (SMART·LOGO!와 구분)", &[(SERIAL, &["PPI", "Freeport"])])
                .with(UNKNOWN, "CP 형번·인터페이스·데이터 읽기 프로토콜 미확인", &[("CP (인터페이스 미확인)", &[UNKNOWN])]),
            series("S7-200 SMART", &["S7-200 SMART"]).with(CONDITIONAL, "SMART 형번별 확인 (S7-200·LOGO!와 구분)", &[(ETH, &["S7", "Modbus TCP"]), (SERIAL, &["Modbus RTU"])]),
            series("LOGO!", &["LOGO!"]).with(CONDITIONAL, "LOGO! 형번별 확인 (S7-200·SMART와 구분)", &[(ETH, &["S7", "Modbus TCP"])]),
        ]),
        vendor("Omron", vec![
            series("NJ / NX", &["NJ", "NX"]).with(CONDITIONAL, "CPU별 지원 포트 확인", &[(ETH, &["EtherNet/IP"]), (SERIAL, &["Host Link"])])
                .with(CONDITIONAL, "CPU별 FINS UDP/TCP 지원 확인", &[(ETH, &["FINS/UDP", "FINS/TCP"])]),
            series("CJ / CS / CP", &["CJ1", "CJ2", "CS1", "CP1E", "CP1L", "CP1H", "CP2E"]).with(CONDITIONAL, "CPU·모듈별 지원 확인", &[(ETH, &["FINS", "EtherNet/IP"]), (SERIAL, &["Host Link"])]),
        ]),
        vendor("Rockwell / Allen-Bradley", vec![
            series("ControlLogix / CompactLogix", &["ControlLogix", "CompactLogix"]).with(CONDITIONAL, "CPU 경로와 슬롯 확인", &[(ETH, &["CIP 태그"]), (SERIAL, &["DF1"])]),
            series("Micro800", &["Micro800"]).with(CONFIRMED, "형번별 개별 검증", &[(ETH, &["Modbus TCP", "EtherNet/IP"]), ("RS-232", &["CIP Serial"]), (SERIAL, &["Modbus RTU"])]),
            series("MicroLogix / SLC 500 / PLC-5", &["MicroLogix", "SLC 500", "PLC-5"]).with(CONDITIONAL, "형번·브리지 경로 구분", &[(ETH, &["PCCC"]), (SERIAL, &["DF1", "DH-485", "DH+"])]),
        ]),
        vendor("Schneider Electric", vec![
            series("Modicon M171~M580", &["Modicon M171~M580"]).with(CONDITIONAL, "모델·모듈별 서버 기능 확인", &[(ETH, &["Modbus TCP", "EtherNet/IP"]), (SERIAL, &["Modbus RTU"])]),
            series("Premium / Quantum / Momentum", &["Premium", "Quantum", "Momentum"]).with(CONDITIONAL, "모델·모듈별 지원 확인", &[(ETH, &["Modbus TCP"]), (SERIAL, &["Modbus RTU"]), ("Modbus Plus", &["Modbus Plus"])]),
        ]),
        vendor("Delta", vec![
            series("DVP 시리즈", &["DVP"]).with(CONDITIONAL, "모델별 지원 확인", &[(ETH, &["Modbus TCP"]), (SERIAL, &["Modbus RTU", "Modbus ASCII"])]),
            series("AS300 / AS500 / AX-3 / AH", &["AS300", "AS500", "AX-3", "AH"]).with(CONFIRMED, "AS300·AS500·AX-3, AH 시리즈 Ethernet 후보", &[(ETH, &["Modbus TCP", "EtherNet/IP", "OPC UA"])]),
        ]),
        vendor("Panasonic", vec![
            series("FP0H / FP7", &["FP0H", "FP7"]).with(CONFIRMED, "FP0H/FP7 문서 확인", PANASONIC),
            series("FP0R / FPΣ / FP-X / FP-XH / FP2", &["FP0R", "FPΣ", "FP-X", "FP-XH", "FP2"]).with(CONDITIONAL, "FP0H/FP7 외 모델별 확인", PANASONIC),
        ]),
        vendor("KEYENCE", vec![
            module_series("KV Nano + KV-NC1EP", "KV-NC1EP", &[("KV-NC1EP", "KV Nano")]).with(CONFIRMED, "KV Nano + KV-NC1EP 구성", &[(ETH, &["KV Host Link", "MC", "EtherNet/IP"])]),
            series("KV-X / 8000 / 7500 / 7300 / 5000 / 3000", &["KV-X", "KV-8000", "KV-7500", "KV-7300", "KV-5000", "KV-3000"]).with(CONDITIONAL, "모델·유닛별 지원 확인", &[(ETH, &["Modbus TCP", "EtherNet/IP"]), (SERIAL, &["Modbus RTU"])])
                .with(CONDITIONAL, "모델·유닛별 인터페이스 확인", &[(UNKNOWN, &["Host Link", "MC/SLMP", "KV Socket"])]),
        ]),
        vendor("Beckhoff", vec![
            series("CX / TwinCAT PLC", &["CX", "TwinCAT PLC"]).with(CONDITIONAL, "ADS 파라미터 필수: IP, AMS Net ID, 포트", &[(ETH, &["ADS"])])
                .with(CONDITIONAL, "대상 구성의 서비스 지원 확인", &[(ETH, &["OPC UA", "Modbus TCP"])]),
        ]),
        vendor("ABB", vec![
            series("AC500 V3 / AC500-eCo V3", &["AC500 V3", "AC500-eCo V3"]).with(CONFIRMED, "V3 문서 확인 (구형 V2 추가 조사)", &[(ETH, &["Modbus TCP", "OPC UA"]), (SERIAL, &["Modbus RTU"])]),
        ]),
        vendor("오토닉스", [(ETH, "LP (Ethernet)"), ("USB", "LP (USB)"), (SERIAL, "LP (시리얼)")].into_iter().map(|(interface, name)| {
            series(name, &["LP-S044", "LP-S070", "LP-A070", "LP-A104"]).with(TOOL, ATLOGIC, &[(interface, &["atLogic"])])
        }).collect()),
        vendor("요코가와", vec![
            series("FA-M3 / FA-M3R / e-RT3 (Ethernet)", &["FA-M3", "FA-M3R", "e-RT3"]).with(CONDITIONAL, "CPU·모듈별 PC Link 지원 확인", YOKOGAWA_ETH)
                .with(CONDITIONAL, "F3SP71/76 외 Modbus TCP 지원은 모델별 확인", &[(ETH, &["Modbus TCP"])]),
            series("F3SP71/76 (Ethernet)", &["F3SP71", "F3SP76"]).with(CONFIRMED, "F3SP71/76 Modbus TCP 문서 확인", &[(ETH, &["Modbus TCP"])])
                .with(CONDITIONAL, "CPU·모듈별 PC Link 지원 확인", YOKOGAWA_ETH),
            series("FA-M3 / FA-M3R / e-RT3 (시리얼)", &["FA-M3", "FA-M3R", "e-RT3", "F3SP71", "F3SP76"]).with(CONDITIONAL, "CPU·모듈별 PC Link 지원 확인", &[(SERIAL, &["PC Link ASCII"])]),
        ]),
        vendor("IDEC", vec![
            series("FC6A MICROSmart", &["FC6A MICROSmart"]).with(CONDITIONAL, "포트별 역할·매핑 확인", &[(ETH, &["Modbus TCP", "EtherNet/IP UCMM"]), (SERIAL, &["Modbus RTU"])]),
        ]),
        vendor("WAGO", vec![
            series("PFC200 2세대", &["PFC200 2세대"]).with(CONDITIONAL, "형번·런타임별 확인", &[(ETH, &["Modbus TCP", "OPC UA"]), (SERIAL, &["Modbus RTU"])]),
        ]),
        vendor("Phoenix Contact", vec![
            series("PLCnext AXC F", &["AXC F 2152"]).with(CONDITIONAL, "대상 AXC F 형번의 OPC UA 지원 확인", &[(ETH, &["OPC UA"])])
                .with(CONDITIONAL, "Modbus TCP·RTU 라이브러리 구성 확인", &[(ETH, &["Modbus TCP"]), (SERIAL, &["Modbus RTU"])]),
        ]),
        vendor("FATEK", vec![
            series("FBs", &["FBs"]).with(CONFIRMED, "FBs 시리얼 구성", &[(SERIAL, &["FATEK 전용", "Modbus RTU", "Modbus ASCII"])]),
        ]),
        vendor("JTEKT", vec![
            series("TOYOPUC PC10 / Plus", &["TOYOPUC PC10", "TOYOPUC Plus"]).with(CONDITIONAL, "CPU·모듈·PC10 모드 확인", &[(ETH, &["Computer Link"])]),
        ]),
        vendor("Fuji Electric", vec![
            series("MICREX-SX", &["MICREX-SX"]).with(UNKNOWN, "SX Ethernet: 읽기 명령 사양 모듈별 확보 필요", &[(ETH, &[UNKNOWN])]),
            series("MICREX-F", &["MICREX-F"]).with(UNKNOWN, "F Tlink: 읽기 명령 사양 모듈별 확보 필요", &[("Tlink", &[UNKNOWN])]),
        ]),
        vendor("Hitachi", vec![
            series("HIDIC-EHV", &["HIDIC-EHV"]).with(UNKNOWN, "읽기 명령·주소 CPU별 확보 필요", &[(ETH, &[UNKNOWN])]),
        ]),
        vendor("Unitronics", vec![
            series("UniStream", &["UniStream"]).with(CONDITIONAL, "PLC 역할·매핑 확인", &[(ETH, &["Modbus TCP", "EtherNet/IP"]), (SERIAL, &["Modbus RTU"])]),
        ]),
        vendor("AutomationDirect", vec![
            series("CLICK / Productivity / DirectLOGIC", &["CLICK", "Productivity", "DirectLOGIC"]).with(CONDITIONAL, "CPU별 서버 기능·주소 매핑 확인", &[(ETH, &["Modbus TCP"])]),
        ]),
    ]
}
