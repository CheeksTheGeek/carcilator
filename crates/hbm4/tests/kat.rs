// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-HBM4: the tables in docs/ref/hbm4 are parsed by the test itself (not through the crate's generated tables) and compared with what
//! the crate resolves: AC timing per data rate, tRFC per density, rounding rules, command decode from the truth tables, mode registers.

use hbm4::cmd::{decode_col, decode_row, Col, Row};
use hbm4::mr::ModeRegisters;
use hbm4::*;
use std::collections::BTreeMap;

const TIMING: &str = include_str!("../../../docs/ref/hbm4/timing.toml");
const COMMANDS: &str = include_str!("../../../docs/ref/hbm4/commands.toml");

/// Rows of a `[[tag]]` TOML file as key -> raw value text.
fn rows(text: &str, tag: &str) -> Vec<BTreeMap<String, String>> {
    let mut out = vec![];
    let mut cur: Option<BTreeMap<String, String>> = None;
    for l in text.lines() {
        let l = l.trim();
        if l == format!("[[{tag}]]") {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            cur = Some(BTreeMap::new());
        } else if l.starts_with("[[") {
            if let Some(c) = cur.take() {
                out.push(c);
            }
        } else if let (Some(c), Some((k, v))) = (cur.as_mut(), l.split_once(" = ")) {
            c.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out
}

fn param(name: &str, grade: &str, key: &str) -> f64 {
    let all = rows(TIMING, "param");
    let r = all.iter().find(|r| r["name"] == name && (r["grade"] == grade || r["grade"] == "*")).unwrap_or_else(|| panic!("{name} {grade}"));
    r[key].parse().unwrap_or_else(|_| panic!("{name}.{key}"))
}

fn cfg_of(stack: Stack, rate: u32) -> Config {
    Config::new(stack, rate, Config::tck_of_rate(rate)).unwrap()
}

#[test]
fn per_rate_ac_timings_match_toml() {
    for rate in [4800u32, 5200, 5600, 6000, 6400, 6800, 7200, 7600, 8000] {
        let g = format!("HBM4-{rate}");
        let c = cfg_of(Stack::G24H8, rate);
        let t = Timings::resolve(&c, c.tck_fs);
        assert_eq!(t.tis_fs, (param("tIS", &g, "min") * 1000.0) as u64, "tIS {rate}");
        assert_eq!(t.tih_fs, (param("tIH", &g, "min") * 1000.0) as u64, "tIH {rate}");
        assert_eq!(t.tcipw_fs, (param("tCIPW", &g, "min") * 1000.0) as u64, "tCIPW {rate}");
        assert_eq!(t.tck_min_fs, (param("tCK", &g, "min") * 1_000_000.0).round() as u64, "tCK {rate}");
        // the printed tWDQS(min) is rounded to 3 decimals; the model never asks for more than the half period of the bin's nominal clock
        let printed = (param("tWDQS", &g, "min") * 1_000_000.0).round() as u64;
        assert_eq!(t.twdqs_min_fs, printed.min(Config::tck_of_rate(rate) / 2), "tWDQS {rate}");
        assert!(printed - t.twdqs_min_fs <= 1000, "tWDQS {rate}: the printed value is at most 1 ps above the half period");
        assert!(c.tck_fs >= t.tck_min_fs, "nominal tCK at {rate} is below the minimum");
        // UI is a quarter clock; the tDIVW / tDIPW fractions of §10 Table 107
        assert_eq!(t.ui_fs, c.tck_fs / 4);
        assert_eq!(t.tdivw_fs, t.ui_fs * 300 / 1000);
        assert_eq!(t.tdipw_fs, t.ui_fs * 550 / 1000);
    }
}

#[test]
fn trfc_per_density_matches_toml() {
    let names = [
        (Stack::G24H4, "tRFCab[3Gb]"),
        (Stack::G24H8, "tRFCab[6Gb]"),
        (Stack::G24H12, "tRFCab[9Gb]"),
        (Stack::G24H16, "tRFCab[12Gb]"),
        (Stack::G32H4, "tRFCab[4Gb]"),
        (Stack::G32H8, "tRFCab[8Gb]"),
        (Stack::G32H12, "tRFCab[12bGb]"),
        (Stack::G32H16, "tRFCab[16Gb]"),
    ];
    for (s, n) in names {
        let c = cfg_of(s, 6400);
        let t = Timings::resolve(&c, c.tck_fs);
        let ns = param(n, "*", "min");
        assert_eq!(t.trfcab_fs, (ns * 1e6) as u64, "{n}");
        // half-clock rounding of §6.3.2.4: the spacing is a whole number of clocks, in half clocks
        assert_eq!(t.trfcab, 2 * (t.trfcab_fs).div_ceil(c.tck_fs), "{n}");
        let pb = if s.die_gb() == 24 { "tRFCpb[24Gb/die]" } else { "tRFCpb[32Gb/die]" };
        assert_eq!(t.trfcpb, 2 * ((param(pb, "*", "min") * 1e6) as u64).div_ceil(c.tck_fs), "{pb}");
    }
}

#[test]
fn formula_rows_resolve_with_the_rounding_of_6_3_2_4() {
    for rate in [4800u32, 6400, 8000] {
        let c = cfg_of(Stack::G24H8, rate);
        let t = Timings::resolve(&c, c.tck_fs);
        let tck = c.tck_fs;
        // tCCDL = max(4 nCK, 2.5 ns), tCCDS = 2 nCK, tPPD = 2 nCK
        assert_eq!(t.tccdl, 2 * 4u64.max(2_500_000u64.div_ceil(tck)));
        assert_eq!(t.tccds, 4);
        assert_eq!(t.tppd, 4);
        // tXP = tCPDED = max(10 nCK, 7.5 ns); tPD = tCPDED + 6 nCK; tCKPDE = RU(tCPDED/tCK) + 1
        let tcpded = (10 * tck).max(7_500_000).div_ceil(tck);
        assert_eq!(t.txp, 2 * tcpded);
        assert_eq!(t.tpd, 2 * (7_500_000u64.max(10 * tck) + 6 * tck).div_ceil(tck));
        assert_eq!(t.tckpde, 2 * (tcpded + 1));
        // tRREFD = max(3 nCK, 8 ns), tXSMRS = max(10 nCK, 15 ns)
        assert_eq!(t.trrefd, 2 * (3 * tck).max(8_000_000).div_ceil(tck));
        assert_eq!(t.txsmrs, 2 * (10 * tck).max(15_000_000).div_ceil(tck));
        // tREFI 3.9 us and 9 x tREFI maxima
        assert_eq!(t.trefi_fs, 3_900_000_000);
        assert_eq!(t.tpd_max, 2 * (9 * 3_900_000_000u64).div_ceil(tck));
    }
}

#[test]
fn vendor_rows_are_defined_here_and_overridable() {
    let c = cfg_of(Stack::G24H8, 6400);
    let t = Timings::resolve(&c, c.tck_fs);
    let prof = rows(TIMING, "profile");
    assert_eq!(prof.len(), 24);
    let v = |n: &str| prof.iter().find(|r| r["name"] == n).unwrap()["value"].parse::<f64>().unwrap();
    assert_eq!(t.trcdrd, 2 * ((v("tRCDRD") * 1e6) as u64).div_ceil(c.tck_fs));
    assert_eq!(t.trrdl, 2 * ((v("tRRDL") * 1e6) as u64).div_ceil(c.tck_fs));
    let mut o = Options::default();
    o.vendor.set("tRCDRD", 20.0);
    let c2 = Config::with_options(Stack::G24H8, 6400, c.tck_fs, Variant::Hbm4, o).unwrap();
    let t2 = Timings::resolve(&c2, c2.tck_fs);
    assert_eq!(t2.trcdrd, 2 * 20_000_000u64.div_ceil(c.tck_fs));
}

#[test]
fn stack_geometry() {
    let want = [(Stack::G24H4, 3, 16), (Stack::G24H8, 6, 32), (Stack::G24H12, 9, 48), (Stack::G24H16, 12, 64), (Stack::G32H4, 4, 16), (Stack::G32H8, 8, 32), (Stack::G32H12, 12, 48), (Stack::G32H16, 16, 64)];
    for (s, gb, banks) in want {
        assert_eq!(s.channel_gb(), gb);
        assert_eq!(s.banks(), banks);
        assert_eq!(s.bank_groups(), banks / 8);
    }
    assert!(matches!(Config::new(Stack::G24H8, 6500, 615_384), Err(ConfigError::Rate(6500))));
    assert!(matches!(Config::new(Stack::G24H8, 6400, 625_001), Err(ConfigError::Tck(_))));
}

// ------------------------------------------------------------------ command decode from the truth tables
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// Pin vector of a symbolic row: H/L fixed, V random, anything else the named field value.
fn vec_of(sym: &[&str], f: &BTreeMap<&str, u64>, rng: &mut Lcg) -> u64 {
    let mut v = 0;
    for (i, s) in sym.iter().enumerate() {
        let b = match *s {
            "H" => 1,
            "L" => 0,
            "V" => rng.next() & 1,
            n => *f.get(n).unwrap_or_else(|| panic!("symbol {n}")) & 1,
        };
        v |= b << i;
    }
    v
}

fn arr(s: &str) -> Vec<String> {
    s.trim_matches(|c| c == '[' || c == ']').split(',').map(|x| x.trim().trim_matches('"').to_string()).collect()
}

#[test]
fn row_and_column_decode_follow_commands_toml() {
    let cmds = rows(COMMANDS, "command");
    assert!(cmds.len() >= 15);
    let mut rng = Lcg(7);
    let mut seen = vec![];
    for r in &cmds {
        let name = r["name"].as_str();
        seen.push(name.to_string());
        for _ in 0..200 {
            let (pc, sid, ba, ecs) = (rng.next() & 1, rng.next() & 3, rng.next() & 15, rng.next() & 1);
            let mut f: BTreeMap<&str, u64> = BTreeMap::new();
            f.insert("PC", pc);
            f.insert("SID0", sid & 1);
            f.insert("SID1", sid >> 1);
            f.insert("ECS", ecs);
            for i in 0..4 {
                f.insert(["BA0", "BA1", "BA2", "BA3"][i], (ba >> i) & 1);
            }
            let (ma, op, ca) = (rng.next() & 31, rng.next() & 255, rng.next() & 31);
            for i in 0..5 {
                f.insert(["MA0", "MA1", "MA2", "MA3", "MA4"][i], (ma >> i) & 1);
                f.insert(["CA0", "CA1", "CA2", "CA3", "CA4"][i], (ca >> i) & 1);
            }
            for i in 0..8 {
                f.insert(["OP0", "OP1", "OP2", "OP3", "OP4", "OP5", "OP6", "OP7"][i], (op >> i) & 1);
            }
            let sym = |k: &str| arr(&r[k]);
            let s = |k: &str| -> Vec<String> { sym(k) };
            match r["bus"].as_str() {
                "row" => {
                    let key = if r.contains_key("R") { "R" } else { "R1" };
                    let sv = s(key);
                    let sv: Vec<&str> = sv.iter().map(|x| x.as_str()).collect();
                    let v = vec_of(&sv, &f, &mut rng);
                    let got = decode_row(v);
                    let (pc, sid, ba) = (pc as usize, sid as u32, ba as u32);
                    let ok = match (name, got) {
                        ("RNOP", Row::Rnop) => true,
                        ("ACT", Row::Act { pc: p, sid: s2, ba: b2 }) => (p, s2, b2) == (pc, sid, ba),
                        ("PREpb", Row::Prepb { pc: p, sid: s2, ba: b2 }) => (p, s2, b2) == (pc, sid, ba),
                        ("PREab", Row::Preab { pc: p }) => p == pc,
                        ("REFpb", Row::Refpb { pc: p, sid: s2, ba: b2 }) => (p, s2, b2) == (pc, sid, ba),
                        ("RFMpb", Row::Rfmpb { pc: p, sid: s2, ba: b2 }) => (p, s2, b2) == (pc, sid, ba),
                        ("REFab", Row::Refab { pc: p, ecs: e }) => p == pc && e == (ecs == 0),
                        ("RFMab", Row::Rfmab { pc: p }) => p == pc,
                        ("PDE", Row::Pde) => true,
                        ("SRE", Row::Sre { ecs: e }) => e == (ecs == 0),
                        ("PDX/SRX", Row::Rnop) => true,
                        _ => false,
                    };
                    assert!(ok, "{name}: R = {v:#05x} decoded as {got:?}");
                }
                _ => {
                    let rs = s("R");
                    let fs = s("F");
                    let rs: Vec<&str> = rs.iter().map(|x| x.as_str()).collect();
                    let fs: Vec<&str> = fs.iter().map(|x| x.as_str()).collect();
                    let (rv, fv) = (vec_of(&rs, &f, &mut rng), vec_of(&fs, &f, &mut rng));
                    let got = decode_col(rv, fv);
                    let (pc, sid, ba) = (pc as usize, sid as u32, ba as u32);
                    let ok = match (name, got) {
                        ("CNOP", Col::Cnop) => true,
                        ("RD", Col::Rd { pc: p, sid: s2, ba: b2, col, ap }) => (p, s2, b2, col, ap) == (pc, sid, ba, ca as u32, false),
                        ("RDA", Col::Rd { pc: p, sid: s2, ba: b2, col, ap }) => (p, s2, b2, col, ap) == (pc, sid, ba, ca as u32, true),
                        ("WR", Col::Wr { pc: p, sid: s2, ba: b2, col, ap }) => (p, s2, b2, col, ap) == (pc, sid, ba, ca as u32, false),
                        ("WRA", Col::Wr { pc: p, sid: s2, ba: b2, col, ap }) => (p, s2, b2, col, ap) == (pc, sid, ba, ca as u32, true),
                        ("MRS", Col::Mrs { ma: m, op: o }) => m as u64 == ma && o as u64 == op,
                        _ => false,
                    };
                    assert!(ok, "{name}: C = {rv:#04x}/{fv:#04x} decoded as {got:?}");
                }
            }
        }
    }
    for n in ["RNOP", "ACT", "PREpb", "PREab", "REFpb", "REFab", "RFMpb", "RFMab", "PDE", "SRE", "PDX/SRX", "CNOP", "RD", "RDA", "WR", "WRA", "MRS"] {
        assert!(seen.iter().any(|s| s == n), "{n} missing from commands.toml");
    }
}

// ------------------------------------------------------------------ mode registers (Tables 9-30)
#[test]
fn mode_register_fields_decode() {
    let mut m = ModeRegisters::default();
    assert!(m.tcsr(), "TCSR defaults to 1");
    m.raw[0] = 0b0111_1011;
    assert!(m.capar() && m.wpar() && m.rpar() && m.drfm() && !m.tcsr() && m.wdbi() && m.rdbi());
    m.raw[1] = (3 << 5) | 19;
    assert_eq!((m.pl(), m.wl()), (3, 19));
    m.raw[2] = 90;
    m.raw[3] = 63;
    m.raw[4] = 4;
    m.raw[5] = 0xf;
    assert_eq!((m.rl(), m.wr(), m.ras(), m.rtp()), (90, 63, 4, 15));
    m.raw[8] = 0b1010_1000;
    assert_eq!((m.brc(), m.rfml(), m.wdqs2ck()), (4, 2, true));
    m.raw[9] = 0b1011_0111;
    assert!(m.ecsres() && !m.ecscem() && m.ecssrf() && m.ecsref() && !m.eccvec_cw1() && m.ecctm() && m.sevr() && m.md());
    m.raw[10] = 0x5a;
    m.raw[11] = 0xa5;
    assert_eq!((m.dca_rdqs(0), m.dca_rdqs(1), m.dca_wdqs(0), m.dca_wdqs(1)), (0xa, 0x5, 0x5, 0xa));
}

#[test]
fn mode_register_legality_matrix() {
    let c = cfg_of(Stack::G24H8, 6400);
    let t = Timings::resolve(&c, c.tck_fs);
    let id = DeviceId::default();
    let old = ModeRegisters::default();
    let chk = |ma: u8, op: u8| hbm4::mr::check_write(&c, &id, &t, &old, ma, op).map(|x| x.0);
    // MR1: PL 0..4, WL 4..19
    assert_eq!(chk(1, 4), None);
    assert_eq!(chk(1, (4 << 5) | 19), None);
    assert_eq!(chk(1, 3), Some(Rule::mr_latency));
    assert_eq!(chk(1, 20), Some(Rule::mr_latency));
    assert_eq!(chk(1, 5 << 5 | 4), Some(Rule::mr_latency));
    // MR2: RL 17..90
    assert_eq!(chk(2, 17), None);
    assert_eq!(chk(2, 90), None);
    assert_eq!(chk(2, 91), Some(Rule::mr_latency));
    // MR3 / MR4 minimum vs the analog value
    let wr = (t.twr_fs).div_ceil(c.tck_fs) as u8;
    assert_eq!(chk(3, wr), None);
    assert_eq!(chk(3, wr - 1), Some(Rule::mr_wr));
    assert_eq!(chk(3, 64), Some(Rule::mr_reserved));
    // reserved MA and RFU bits
    assert_eq!(chk(20, 0), Some(Rule::mr_reserved));
    assert_eq!(chk(0, 0x80), Some(Rule::mr_reserved));
    assert_eq!(chk(8, 0xc0), Some(Rule::mr_reserved));
    assert_eq!(chk(16, 0), Some(Rule::mr_reserved));
    assert_eq!(chk(10, 0x08), Some(Rule::mr_reserved));
}

/// tXSMRSF (SRX to MRS after a frequency change, vendor) is always below tXS, which also gates that MRS: it can never be the binding limit.
#[test]
fn txsmrsf_is_dominated_by_txs() {
    for stack in Stack::ALL {
        for rate in [4800u32, 5200, 5600, 6000, 6400, 6800, 7200, 7600, 8000] {
            let c = cfg_of(stack, rate);
            let t = Timings::resolve(&c, c.tck_fs);
            assert!(t.txsmrsf < t.txs, "{stack:?} {rate}: tXSMRSF {} >= tXS {}", t.txsmrsf, t.txs);
        }
    }
}

/// The lattice argument of docs/ref/hbm4/mutation-report.md: ACT, REF, RD, WR, MRS, PDE and PDX start only on RISING edges, so the distance
/// between two of them is an even number of half clocks, and a limit of an even number of half clocks cannot be undershot by one half clock.
/// Every spacing limit in that class is even at every data rate and stack (a limit that can be odd, those with PRE on a falling edge, is not
/// in the list).
#[test]
fn lattice_limits_are_even_at_every_rate_and_stack() {
    let mut odd_somewhere = [false; 4];
    for stack in Stack::ALL {
        for rate in [4800u32, 5200, 5600, 6000, 6400, 6800, 7200, 7600, 8000] {
            let c = cfg_of(stack, rate);
            let t = Timings::resolve(&c, c.tck_fs);
            let even = [
                ("trc", t.trc), ("tras_max", t.tras_max), ("trcdrd", t.trcdrd), ("trcdwr", t.trcdwr), ("trrdl", t.trrdl), ("trrds", t.trrds),
                ("tfaw", t.tfaw), ("tppd", t.tppd), ("tccdl", t.tccdl), ("tccds", t.tccds), ("tccdr", t.tccdr), ("twtrl", t.twtrl),
                ("twtrs", t.twtrs), ("trfcab", t.trfcab), ("trfcpb", t.trfcpb), ("trrefd", t.trrefd), ("tmod", t.tmod), ("tmrd", t.tmrd),
                ("tcpded", t.tcpded), ("tckpde", t.tckpde), ("tckpdx", t.tckpdx), ("tcksre", t.tcksre), ("tcksrx", t.tcksrx), ("txp", t.txp),
                ("txs", t.txs), ("txsmrs", t.txsmrs), ("txsmrsf", t.txsmrsf), ("tpd", t.tpd), ("tcksr", t.tcksr), ("tdrfm2pre", t.tdrfm2pre),
                ("trraasrf", t.trraasrf), ("tparac", t.tparac), ("tpardq", t.tpardq), ("tdrfm_per_row", t.tdrfm_per_row),
            ];
            for (n, v) in even {
                assert_eq!(v % 2, 0, "{n} = {v} half clocks at {stack:?} {rate}");
            }
            for (i, v) in [t.tras, t.trtp, t.trp, t.twr].into_iter().enumerate() {
                odd_somewhere[i] |= v % 2 == 1;
            }
        }
    }
    // the limits that PRE (rising or falling) takes part in are odd somewhere: they are pinned from both sides, not by this argument
    assert_eq!(odd_somewhere, [true; 4]);
}
