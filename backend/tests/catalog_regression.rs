#[path = "../src/catalog.rs"]
mod catalog;

use catalog::{build_plc_catalog, find_candidate, resolve_legacy};
use std::collections::{BTreeMap, BTreeSet};

// Independently transcribed acceptance matrix. Each line names an actual row
// in the reference, the selectable CPUs/modules, the *complete* allowed paths
// for that evidence level, its status, and a required qualifier from the note.
type Check = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);
const OK: &str = "문서 확인";
const IF: &str = "조건부";
const NO: &str = "미확인";
const SIEMENS_SMALL: &str = "S7-200, S7-200 SMART, LOGO!";
const PANASONIC: &str = "FP0H, FP7, FP0R·FPΣ·FP-X·FP-XH·FP2";
const PANASONIC_PATHS: &str =
    "Ethernet:MEWTOCOL-COM,MEWTOCOL-DAT,Modbus TCP,MC;Serial:MEWTOCOL,Modbus RTU";
const KV: &str = "KV-X·8000·7500·7300·5000·3000";
const YOKOGAWA: &str = "FA-M3·FA-M3R, e-RT3";
const PLCNEXT: &str = "PLCnext AXC F (예: 2152)";

#[rustfmt::skip]
const CHECKS: &[Check] = &[
    ("XGB + FEnet", "FEnet", "Ethernet:XGT 전용 TCP,XGT 전용 UDP,Modbus TCP", IF, "장착 모듈 서비스 설정"),
    ("XGB + Cnet", "Cnet", "Serial:XGT 전용,Modbus RTU,Modbus ASCII", OK, "서버"),
    ("XGT(XGK·XGI·XGR), MASTER-K, GLOFA-GM", "XGK + FEnet,XGI + FEnet,XGR + FEnet,MASTER-K + FEnet,GLOFA-GM + FEnet", "Ethernet:FEnet 전용", IF, "모듈별 전용 프레임·Modbus"),
    ("XGT(XGK·XGI·XGR), MASTER-K, GLOFA-GM", "XGK + Cnet,XGI + Cnet,XGR + Cnet,MASTER-K + Cnet,GLOFA-GM + Cnet", "Serial:Cnet 전용", IF, "모듈별 전용 프레임·Modbus"),
    ("MELSEC iQ-F(FX5), iQ-R, iQ-L", "iQ-F(FX5),iQ-R,iQ-L", "Ethernet:SLMP,MC", IF, "CPU·포트별 지원 프레임"),
    ("MELSEC-Q·L·QnA", "MELSEC-Q,MELSEC-L,MELSEC-QnA", "Ethernet:MC;Serial:MC", IF, "프레임·모듈"),
    ("MELSEC-A·AnS + AJ71E71N3-T 계열", "AJ71E71N3-T 계열", "Ethernet:MC A 호환 1E", OK, "구형 시리얼은 모듈별 확인"),
    ("MELSEC-F(FX1·FX2·FX3)", "FX1,FX2,FX3", "Ethernet:MC", IF, "지원 Ethernet 모듈"),
    ("MELSEC-F(FX1·FX2·FX3)", "FX1,FX2,FX3", "Serial:Computer Link", IF, "구형 FX 시리얼"),
    ("S7-1200·1200 G2, S7-1500, ET 200SP", "S7-1200,S7-1200 G2,S7-1500,ET 200SP", "Ethernet:S7,Modbus TCP,OPC UA,TCP,UDP;Serial:Modbus RTU", IF, "CPU·펌웨어·기능 활성화"),
    ("S7-300·400", "S7-300,S7-400", "Ethernet:S7,Modbus TCP;MPI:MPI;PROFIBUS:PROFIBUS;Serial:Modbus RTU", IF, "CPU·CP·PC 어댑터"),
    (SIEMENS_SMALL, "S7-200", "Serial:PPI,Freeport", IF, "S7-200"),
    (SIEMENS_SMALL, "S7-200", "CP (인터페이스 미확인):미확인", NO, "CP 형번"),
    (SIEMENS_SMALL, "S7-200 SMART", "Ethernet:S7,Modbus TCP;Serial:Modbus RTU", IF, "SMART"),
    (SIEMENS_SMALL, "LOGO!", "Ethernet:S7,Modbus TCP", IF, "LOGO!"),
    ("NJ·NX", "NJ,NX", "Ethernet:EtherNet/IP;Serial:Host Link", IF, "CPU별"),
    ("NJ·NX", "NJ,NX", "Ethernet:FINS/UDP,FINS/TCP", IF, "CPU별 FINS UDP/TCP"),
    ("CJ1·CJ2·CS1, CP1E·CP1L·CP1H·CP2E", "CJ1,CJ2,CS1,CP1E,CP1L,CP1H,CP2E", "Ethernet:FINS,EtherNet/IP;Serial:Host Link", IF, "지원 확인"),
    ("ControlLogix·CompactLogix", "ControlLogix,CompactLogix", "Ethernet:CIP 태그;Serial:DF1", IF, "CPU 경로와 슬롯"),
    ("Micro800", "Micro800", "Ethernet:Modbus TCP,EtherNet/IP;RS-232:CIP Serial;Serial:Modbus RTU", OK, "형번별 개별 검증"),
    ("MicroLogix·SLC 500·PLC-5", "MicroLogix,SLC 500,PLC-5", "Ethernet:PCCC;Serial:DF1,DH-485,DH+", IF, "형번·브리지 경로"),
    ("Modicon M171~M580", "Modicon M171~M580", "Ethernet:Modbus TCP,EtherNet/IP;Serial:Modbus RTU", IF, "모델·모듈별 서버 기능"),
    ("Premium·Quantum·Momentum", "Premium,Quantum,Momentum", "Ethernet:Modbus TCP;Serial:Modbus RTU;Modbus Plus:Modbus Plus", IF, "지원 확인"),
    ("DVP 시리즈", "DVP", "Ethernet:Modbus TCP;Serial:Modbus RTU,Modbus ASCII", IF, "지원 확인"),
    ("AS300·AS500·AX-3, AH 시리즈", "AS300,AS500,AX-3,AH", "Ethernet:Modbus TCP,EtherNet/IP,OPC UA", OK, "Ethernet"),
    (PANASONIC, "FP0H,FP7", PANASONIC_PATHS, OK, "FP0H/FP7 문서 확인"),
    (PANASONIC, "FP0R,FPΣ,FP-X,FP-XH,FP2", PANASONIC_PATHS, IF, "모델별 확인"),
    ("KV Nano + KV-NC1EP", "KV-NC1EP", "Ethernet:KV Host Link,MC,EtherNet/IP", OK, "KV Nano + KV-NC1EP"),
    (KV, "KV-X,KV-8000,KV-7500,KV-7300,KV-5000,KV-3000", "Ethernet:Modbus TCP,EtherNet/IP;Serial:Modbus RTU", IF, "지원 확인"),
    (KV, "KV-X,KV-8000,KV-7500,KV-7300,KV-5000,KV-3000", "미확인:Host Link,MC/SLMP,KV Socket", IF, "인터페이스 확인"),
    ("CX, TwinCAT PLC", "CX,TwinCAT PLC", "Ethernet:ADS", IF, "IP, AMS Net ID, 포트"),
    ("CX, TwinCAT PLC", "CX,TwinCAT PLC", "Ethernet:OPC UA,Modbus TCP", IF, "지원 확인"),
    ("AC500 V3·AC500-eCo V3", "AC500 V3,AC500-eCo V3", "Ethernet:Modbus TCP,OPC UA;Serial:Modbus RTU", OK, "구형 V2 추가 조사"),
    ("LP-S044·S070·A070·A104", "LP-S044,LP-S070,LP-A070,LP-A104", "Ethernet:atLogic;USB:atLogic;Serial:atLogic", "도구 연결", "공개 읽기 프로토콜 추가 확인"),
    (YOKOGAWA, "FA-M3,FA-M3R,e-RT3,F3SP71,F3SP76", "Ethernet:PC Link ASCII,PC Link 바이너리;Serial:PC Link ASCII", IF, "PC Link 지원 확인"),
    (YOKOGAWA, "FA-M3,FA-M3R,e-RT3", "Ethernet:Modbus TCP", IF, "F3SP71/76 외"),
    (YOKOGAWA, "F3SP71,F3SP76", "Ethernet:Modbus TCP", OK, "F3SP71/76 Modbus TCP 문서 확인"),
    ("FC6A MICROSmart", "FC6A MICROSmart", "Ethernet:Modbus TCP,EtherNet/IP UCMM;Serial:Modbus RTU", IF, "포트별 역할·매핑"),
    ("PFC200 2세대", "PFC200 2세대", "Ethernet:Modbus TCP,OPC UA;Serial:Modbus RTU", IF, "형번·런타임"),
    (PLCNEXT, "AXC F 2152", "Ethernet:OPC UA", IF, "OPC UA 지원 확인"),
    (PLCNEXT, "AXC F 2152", "Ethernet:Modbus TCP;Serial:Modbus RTU", IF, "라이브러리"),
    ("FBs", "FBs", "Serial:FATEK 전용,Modbus RTU,Modbus ASCII", OK, "시리얼"),
    ("TOYOPUC PC10·Plus", "TOYOPUC PC10,TOYOPUC Plus", "Ethernet:Computer Link", IF, "CPU·모듈·PC10 모드"),
    ("MICREX-SX·MICREX-F", "MICREX-SX", "Ethernet:미확인", NO, "읽기 명령 사양 모듈별 확보 필요"),
    ("MICREX-SX·MICREX-F", "MICREX-F", "Tlink:미확인", NO, "읽기 명령 사양 모듈별 확보 필요"),
    ("HIDIC-EHV", "HIDIC-EHV", "Ethernet:미확인", NO, "읽기 명령·주소 CPU별 확보 필요"),
    ("UniStream", "UniStream", "Ethernet:Modbus TCP,EtherNet/IP;Serial:Modbus RTU", IF, "PLC 역할·매핑"),
    ("CLICK·Productivity, DirectLOGIC", "CLICK,Productivity,DirectLOGIC", "Ethernet:Modbus TCP", IF, "CPU별 서버 기능·주소 매핑"),
];

#[test]
fn all_reference_rows_have_exact_scoped_paths_status_and_conditions() -> Result<(), String> {
    let rows: BTreeMap<_, _> = include_str!("../../PLC_REFERENCE.md")
        .lines()
        .skip_while(|line| !line.starts_with("| 제조사 | 시리즈·구성 |"))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| {
            let mut cells = line.trim_matches('|').split('|').map(str::trim);
            let vendor = cells.next()?;
            Some((cells.next()?, vendor))
        })
        .collect();
    assert_eq!(rows.len(), 35);
    let covered: BTreeSet<_> = CHECKS.iter().map(|r| r.0).collect();
    assert_eq!(covered, rows.keys().copied().collect());

    let mut actual = BTreeMap::new();
    for v in build_plc_catalog().into_iter().skip(1) {
        let mut names = BTreeSet::new();
        for s in v.series_list {
            assert!(names.insert(s.series), "duplicate series: {}", s.series);
            assert!(!s.modules_or_cpus.is_empty() && !s.candidates.is_empty());
            // Existing consumers select a candidate by protocol within a series.
            let mut choices = BTreeSet::new();
            for c in s.candidates {
                assert!(
                    choices.insert(c.protocol),
                    "ambiguous: {} / {}",
                    s.series,
                    c.protocol
                );
                if c.interface != "Ethernet" {
                    assert_eq!(c.default_port, None, "{} / {}", s.series, c.protocol);
                } else if c.protocol == "Modbus TCP" {
                    assert_eq!(c.default_port, Some(502), "{}", s.series);
                }
                for &module in &s.modules_or_cpus {
                    let key = (v.vendor, module, c.interface, c.protocol);
                    assert!(actual.insert(key, (c.status, c.note)).is_none(), "{key:?}");
                }
            }
        }
    }

    for &(row, modules, paths, status, qualifier) in CHECKS {
        let vendor = rows[row];
        for module in modules.split(',') {
            for path in paths.split(';') {
                let (interface, protocols) = path.split_once(':').ok_or(path)?;
                for protocol in protocols.split(',') {
                    let key = (vendor, module, interface, protocol);
                    let (found_status, note) = actual
                        .remove(&key)
                        .ok_or_else(|| format!("missing {key:?} ({row})"))?;
                    assert_eq!(found_status, status, "{key:?}");
                    assert!(
                        note.contains(qualifier),
                        "{key:?}: {qualifier:?} missing in {note:?}"
                    );
                }
            }
        }
    }
    // Detect extras too, e.g. FEnet × Modbus RTU, LOGO! × PPI, KV Nano × Modbus TCP.
    assert!(actual.is_empty(), "unlisted combinations: {actual:#?}");
    Ok(())
}

#[test]
fn series_selectors_do_not_offer_sibling_or_unconfirmed_protocols() -> Result<(), String> {
    let catalog = build_plc_catalog();
    for (vendor, series, module, allowed, forbidden) in [
        (
            "LS ELECTRIC",
            "XGB + FEnet",
            "FEnet",
            "Modbus TCP",
            "Modbus RTU",
        ),
        (
            "LS ELECTRIC",
            "XGB + Cnet",
            "Cnet",
            "Modbus RTU",
            "Modbus TCP",
        ),
        ("Siemens", "S7-200", "S7-200", "PPI", "Modbus TCP"),
        (
            "Siemens",
            "S7-200 SMART",
            "S7-200 SMART",
            "Modbus RTU",
            "PPI",
        ),
        ("Siemens", "LOGO!", "LOGO!", "S7", "Modbus RTU"),
        (
            "KEYENCE",
            "KV Nano + KV-NC1EP",
            "KV-NC1EP",
            "MC",
            "Modbus TCP",
        ),
        ("오토닉스", "LP (USB)", "LP-A104", "atLogic", "Modbus TCP"),
        (
            "Fuji Electric",
            "MICREX-F",
            "MICREX-F",
            "미확인",
            "Modbus RTU",
        ),
    ] {
        let entry = catalog
            .iter()
            .find(|v| v.vendor == vendor)
            .and_then(|v| v.series_list.iter().find(|s| s.series == series))
            .ok_or_else(|| format!("unselectable series: {vendor} / {series}"))?;
        assert!(entry.modules_or_cpus.contains(&module));
        assert!(entry.candidates.iter().any(|c| c.protocol == allowed));
        assert!(!entry.candidates.iter().any(|c| c.protocol == forbidden));
    }
    Ok(())
}

#[test]
fn legacy_json_and_simulator_default_are_preserved() -> Result<(), serde_json::Error> {
    let catalog = serde_json::to_value(build_plc_catalog())?;
    assert_eq!(
        catalog[0]["series_list"][0],
        serde_json::json!({
                "series": "Mock Modbus TCP Server",
                "modules_or_cpus": ["scripts/mock_plc_server.py (127.0.0.1:5020)"],
                "candidates": [{
                    "interface": "Ethernet", "protocol": "Modbus TCP", "default_port": 5020,
                    "status": "문서 확인", "note": "로컬 가상 Modbus TCP 시뮬레이터 (Coils / Holding Registers)"
                }],
                "cpus": [{
                    "cpu": "가상 PLC",
                    "modules": [{
                        "module": "mock_plc_server.py",
                        "candidates": [{
                            "interface": "Ethernet", "protocol": "Modbus TCP", "default_port": 5020,
                            "status": "문서 확인", "note": "로컬 가상 Modbus TCP 시뮬레이터 (Coils / Holding Registers)"
                        }]
                    }]
                }]
        })
    );
    assert_eq!(catalog[0]["vendor"], "Simulator (내장/가상 PLC)");
    assert_eq!(
        catalog[0]["series_list"][1]["candidates"][0]["protocol"],
        "Seeded simulator"
    );
    Ok(())
}

#[test]
fn all_v1_paths_and_full_hierarchy_match_in_both_directions() -> Result<(), String> {
    let catalog = build_plc_catalog();
    assert_eq!(catalog.len(), 23);
    for v in catalog {
        for s in v.series_list {
            // The original, independently checked 35-row matrix supplies the
            // source of truth. Every v1 path must retain the entire candidate,
            // not just its protocol or the first interface offered by a CPU.
            let mut expected = BTreeSet::new();
            for legacy in &s.modules_or_cpus {
                for c in &s.candidates {
                    let old = (v.vendor, s.series, legacy, c.interface, c.protocol);
                    let (vendor, cpu, module) =
                        resolve_legacy(v.vendor, s.series, legacy, c.interface, c.protocol)
                            .ok_or_else(|| format!("unresolved v1 selector: {old:?}"))?;
                    assert_eq!(vendor, v.vendor);
                    let key = (cpu, module, c.interface, c.protocol);
                    assert!(expected.insert(key), "v1 choices collapsed: {old:?}");
                    assert_eq!(
                        find_candidate(vendor, s.series, cpu, module, c.interface, c.protocol)
                            .as_ref(),
                        Some(c),
                        "{old:?} -> {key:?}"
                    );
                }
            }
            let mut cpu_names = BTreeSet::new();
            assert!(!s.cpus.is_empty());
            for cpu in s.cpus {
                assert!(cpu_names.insert(cpu.cpu) && !cpu.cpu.is_empty());
                assert!(!cpu.modules.is_empty());
                let mut module_names = BTreeSet::new();
                for m in cpu.modules {
                    assert!(module_names.insert(m.module) && !m.module.is_empty());
                    assert!(!m.candidates.is_empty());
                    for c in m.candidates {
                        let key = (cpu.cpu, m.module, c.interface, c.protocol);
                        assert!(
                            expected.remove(&key),
                            "extra/duplicate nested path: {key:?}"
                        );
                    }
                }
            }
            assert!(
                expected.is_empty(),
                "{} / {}: {expected:?}",
                v.vendor,
                s.series
            );
        }
    }
    Ok(())
}

#[test]
fn historical_simulator_aliases_are_limited_to_the_simulator_v1_path() {
    let vendor = "Simulator (내장/가상 PLC)";
    let series = "Mock Modbus TCP Server";
    let cpu = "가상 PLC";
    let module = "mock_plc_server.py";
    for v1_vendor in [vendor, "Simulator"] {
        for selector in [module, "scripts/mock_plc_server.py (127.0.0.1:5020)"] {
            assert_eq!(
                resolve_legacy(v1_vendor, series, selector, "Ethernet", "Modbus TCP"),
                Some((vendor, cpu, module))
            );
        }
    }
    assert!(resolve_legacy("Simulator", series, module, "Serial", "Modbus TCP").is_none());
    assert!(resolve_legacy("Simulator", "unknown", module, "Ethernet", "Modbus TCP").is_none());
    assert!(resolve_legacy(
        "LS ELECTRIC",
        "XGB + FEnet",
        module,
        "Ethernet",
        "Modbus TCP"
    )
    .is_none());
    assert!(find_candidate("Simulator", series, cpu, module, "Ethernet", "Modbus TCP").is_none());
}

#[test]
#[rustfmt::skip]
fn explicit_hardware_and_interface_scoped_ports_do_not_cross() {
    for (vendor, series, old, cpu, module, interface, protocol) in [
        ("LS ELECTRIC", "XGB + FEnet", "FEnet", "XGB", "FEnet", "Ethernet", "Modbus TCP"),
        ("LS ELECTRIC", "XGT / MASTER-K / GLOFA-GM + Cnet", "XGK + Cnet", "XGK", "Cnet", "Serial", "Cnet 전용"),
        ("Mitsubishi Electric", "MELSEC-A / AnS + AJ71E71N3-T 계열", "AJ71E71N3-T 계열", "MELSEC-A / AnS", "AJ71E71N3-T 계열", "Ethernet", "MC A 호환 1E"),
        ("Mitsubishi Electric", "MELSEC-F (Ethernet 지원 모듈)", "FX2", "FX2", "MC 지원 Ethernet 모듈 (형번 미지정)", "Ethernet", "MC"),
        ("KEYENCE", "KV Nano + KV-NC1EP", "KV-NC1EP", "KV Nano", "KV-NC1EP", "Ethernet", "MC"),
        ("Siemens", "S7-200 SMART", "S7-200 SMART", "S7-200 SMART", "Ethernet 포트/모듈 (형번 미지정)", "Ethernet", "Modbus TCP"),
        ("Siemens", "S7-200 SMART", "S7-200 SMART", "S7-200 SMART", "시리얼 포트/모듈 (형번 미지정)", "Serial", "Modbus RTU"),
        ("Siemens", "S7-200", "S7-200", "S7-200", "CP (형번 미확인)", "CP (인터페이스 미확인)", "미확인"),
        ("KEYENCE", "KV-X / 8000 / 7500 / 7300 / 5000 / 3000", "KV-X", "KV-X", "통신 포트/모듈 (인터페이스 미확인)", "미확인", "KV Socket"),
    ] {
        assert_eq!(
            resolve_legacy(vendor, series, old, interface, protocol),
            Some((vendor, cpu, module)),
            "{vendor} / {series} / {old} / {protocol}"
        );
    }

    for (vendor, series, cpu, module, interface, protocol) in [
        ("LS ELECTRIC", "XGB + FEnet", "XGB", "Cnet", "Ethernet", "Modbus TCP"),
        ("LS ELECTRIC", "XGB + FEnet", "XGK", "FEnet", "Ethernet", "Modbus TCP"),
        ("KEYENCE", "KV Nano + KV-NC1EP", "KV-X", "KV-NC1EP", "Ethernet", "MC"),
        ("KEYENCE", "KV Nano + KV-NC1EP", "KV Nano", "KV-NC1EP", "Ethernet", "Modbus TCP"),
        ("Siemens", "S7-200 SMART", "S7-200 SMART", "Ethernet 포트/모듈 (형번 미지정)", "Serial", "Modbus RTU"),
        ("Siemens", "S7-200 SMART", "S7-200 SMART", "시리얼 포트/모듈 (형번 미지정)", "Ethernet", "Modbus TCP"),
    ] {
        assert!(
            find_candidate(vendor, series, cpu, module, interface, protocol).is_none(),
            "unexpected candidate: {series} / {cpu} / {module} / {protocol}"
        );
    }
    assert!(resolve_legacy("LS ELECTRIC", "XGB + Cnet", "FEnet", "Serial", "Modbus RTU").is_none());
}
