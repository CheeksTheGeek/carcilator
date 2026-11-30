// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LPDDR1: every table of docs/ref/lpddr1 is checked against the compiled tables and the decoders. The TOML files are read with a
//! tiny line parser (the crate has no dependencies); a second, hand-typed copy of the printed Table 14 values guards the generator.

use lpddr1::command::{AddrMasks, CaFrame, Command, Undefined, decode};
use lpddr1::config::{Bin, Config, Density, Grade, Options, Width};
use lpddr1::generated::{BIN_ROWS, CL_ROWS, GEOMETRY, GRADES, PARAM_ROWS, REFI_ROWS, Unit};
use lpddr1::mr::{self, Status};
use lpddr1::rules::{ParamUse, Rule, classify_param};
use lpddr1::timing::{Timings, ceil_div, row};
use lpddr1::{Bits, burst};
use std::collections::{BTreeMap, BTreeSet};

type Row = BTreeMap<String, String>;

/// `[[table]]` rows of a TOML file: key = value lines, values kept as text (quotes stripped); multi-line arrays are skipped.
fn parse(path: &str, table: &str) -> Vec<Row> {
    let text = std::fs::read_to_string(format!("{}/../../docs/ref/lpddr1/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut rows = Vec::new();
    let mut cur: Option<Row> = None;
    let mut skip = false;
    for l in text.lines() {
        let l = l.trim();
        if skip {
            skip = l != "]";
            continue;
        }
        if l.ends_with('[') && !l.starts_with('[') {
            skip = true;
            continue;
        }
        if let Some(t) = l.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            if let Some(r) = cur.take() {
                rows.push(r);
            }
            cur = (t == table).then(Row::new);
            continue;
        }
        if l.starts_with('[') {
            if let Some(r) = cur.take() {
                rows.push(r);
            }
            continue;
        }
        if let (Some(r), Some((k, v))) = (cur.as_mut(), l.split_once(" = ")) {
            r.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    if let Some(r) = cur.take() {
        rows.push(r);
    }
    rows
}

fn conv(v: &str, unit: &str) -> i64 {
    let x: f64 = v.parse().unwrap();
    let s = match unit {
        "ns" | "tCK" => 1000.0,
        "us" => 1e6,
        "ms" => 1e9,
        u => panic!("{u}"),
    };
    (x * s).round() as i64
}

#[test]
fn timing_toml_equals_the_compiled_rows() {
    let rows = parse("timing.toml", "param");
    assert_eq!(rows.len(), PARAM_ROWS.len());
    for (r, g) in rows.iter().zip(PARAM_ROWS) {
        assert_eq!(r["name"], g.name);
        assert_eq!(r["grade"], g.grade);
        assert_eq!(r.get("variant").map(String::as_str).unwrap_or(""), g.variant);
        let unit = r["unit"].as_str();
        let u = match unit {
            "ns" => Unit::Ns,
            "us" => Unit::Us,
            "ms" => Unit::Ms,
            _ => Unit::Tck,
        };
        assert_eq!(u, g.unit);
        assert_eq!(r.get("min").map(|v| conv(v, unit)), g.min, "{} {} min", g.name, g.grade);
        assert_eq!(r.get("max").map(|v| conv(v, unit)), g.max, "{} {} max", g.name, g.grade);
        assert!(g.src.starts_with("JESD209B §"), "{}", g.src);
    }
    let refi = parse("timing.toml", "refi");
    assert_eq!(refi.len(), REFI_ROWS.len());
    for (r, g) in refi.iter().zip(REFI_ROWS) {
        assert_eq!(r["width"].parse::<u32>().unwrap(), g.width);
        assert_eq!((r["tREFI_us"].parse::<f64>().unwrap() * 1e6).round() as i64, g.trefi_ps);
    }
}

#[test]
fn every_timing_parameter_is_classified_and_every_checked_one_has_a_rule() {
    let names: BTreeSet<&str> = PARAM_ROWS.iter().map(|r| r.name).collect();
    let mut checked = BTreeSet::new();
    for n in &names {
        match classify_param(n).unwrap_or_else(|| panic!("unclassified timing.toml parameter {n}")) {
            ParamUse::Rule(r) => {
                checked.insert(r);
            }
            ParamUse::DeviceOutput | ParamUse::Retention(_) => {}
        }
    }
    // the registry's parameter-named rules are all backed by a timing.toml row
    for r in [
        Rule::tRCD, Rule::tRP, Rule::tRAS, Rule::tRC, Rule::tRRD, Rule::tWR, Rule::tDAL, Rule::tWTR, Rule::tMRD, Rule::tRFC, Rule::tXSR, Rule::tXP, Rule::tCKE,
        Rule::tINIT, Rule::tCK, Rule::tCH, Rule::tCL, Rule::tIS, Rule::tIH, Rule::tIPW, Rule::tDQSS, Rule::tDQSH, Rule::tDQSL, Rule::tDSS, Rule::tDSH,
        Rule::tWPRES, Rule::tWPRE, Rule::tWPST, Rule::tDS, Rule::tDH, Rule::tDIPW, Rule::tSRR, Rule::tSRC,
    ] {
        assert!(checked.contains(&r), "rule {} has no timing.toml row", r.name());
    }
    // every rule has a name, a citation and a distinct name
    let mut seen = BTreeSet::new();
    for r in Rule::ALL {
        assert!(!r.src().is_empty() && r.src().contains("JESD209") || r.src().starts_with("LP4"), "{}", r.name());
        assert!(seen.insert(r.name()), "duplicate rule name {}", r.name());
    }
}

/// The printed Table 14 values typed a second time, per grade (200, 266, 333, 370, 400), ps (ns x 1000).
#[test]
fn table14_hand_typed() {
    let g = [Grade::Lpddr200, Grade::Lpddr266, Grade::Lpddr333, Grade::Lpddr370, Grade::Lpddr400];
    let tck = [10000u32, 7500, 6000, 5400, 5000];
    let tras = [50000, 45000, 42000, 42000, 40000];
    let trrd = [15000, 15000, 12000, 10800, 10000];
    let trcd333 = [30000, 22500, 18000, 16200, 15000];
    let trcd344 = [0, 30000, 30000, 21600, 20000];
    let twtr = [1, 1, 2, 2, 2];
    let tds_f = [1100, 800, 600, 540, 480];
    let tds_s = [1200, 900, 700, 640, 580];
    let tis_f = [1500, 1300, 1100, 1000, 900];
    let tis_s = [1700, 1500, 1300, 1200, 1100];
    let tipw = [3400, 3000, 2700, 2500, 2300];
    let tdipw = [2400, 1800, 2100, 1900, 1800];
    let tac_max = [7000, 6500, 5500, 5000, 5000];
    let tdqsq = [700, 600, 500, 450, 400];
    let tqhs = [1000, 750, 650, 500, 500];
    let cl2 = [15000, 12000, 12000, 12000, 12000];
    let cl4 = [0, 0, 0, 5400, 5000];
    for i in 0..5 {
        for slow in [false, true] {
            for bin in [Bin::B333, Bin::B344] {
                if bin == Bin::B344 && trcd344[i] == 0 {
                    assert!(Config::with_options(Width::X32, Density::Mb512, g[i].name(), tck[i], Options { bin, ..Options::default() }).is_err());
                    continue;
                }
                let o = Options { bin, slow_slew: slow, ..Options::default() };
                let c = Config::with_options(Width::X32, Density::Mb512, g[i].name(), tck[i], o).unwrap();
                let t = Timings::resolve(&c);
                let want = if bin == Bin::B333 { trcd333[i] } else { trcd344[i] };
                assert_eq!((t.trcd, t.trp), (want, want), "{} {:?}", g[i].name(), bin);
                assert_eq!(t.tras, tras[i]);
                assert_eq!(t.tras_max, 70_000_000);
                assert_eq!(t.trc, tras[i] + want);
                assert_eq!(t.trrd, trrd[i]);
                assert_eq!(t.twr, 15000);
                assert_eq!(t.twtr_clk, twtr[i]);
                assert_eq!((t.tmrd_clk, t.tcke_clk, t.tsrr_clk), (2, 2, 2));
                assert_eq!((t.txsr, t.txp), (200_000, 25_000));
                assert_eq!(t.tref, 64_000_000_000);
                assert_eq!(t.tinit, 200_000_000);
                assert_eq!(t.ttq, 2_000_000_000);
                assert_eq!(t.tds, if slow { tds_s[i] } else { tds_f[i] });
                assert_eq!(t.tdh, t.tds);
                assert_eq!(t.tis, if slow { tis_s[i] } else { tis_f[i] });
                assert_eq!(t.tih, t.tis);
                assert_eq!(t.tipw, tipw[i]);
                assert_eq!(t.tdipw, tdipw[i]);
                assert_eq!((t.tac_min, t.tac_max, t.tdqsck_max, t.thz_max), (2000, tac_max[i], tac_max[i], tac_max[i]));
                assert_eq!((t.tdqsq_max, t.tqhs_max, t.tlz_min), (tdqsq[i], tqhs[i], 1000));
                assert_eq!(t.tck_min, [Some(cl2[i] as i64), Some(tck[i] as i64), if cl4[i] == 0 { None } else { Some(cl4[i] as i64) }]);
                assert_eq!(t.tck_max, 100_000);
                assert_eq!((t.tch_min, t.tch_max, t.tcl_min, t.tcl_max), (450, 550, 450, 550));
                assert_eq!((t.tdqss_min, t.tdqss_max, t.tdqsh_min, t.tdqsl_min, t.tdss, t.tdsh), (750, 1250, 400, 400, 200, 200));
                assert_eq!((t.twpre, t.twpst_min, t.twpres), (250, 400, 0));
                assert_eq!(t.trpst, (400, 600));
                assert_eq!(t.trpre[0], Some((500, 1100)));
                assert_eq!(t.trpre[1], Some((900, 1100)));
                assert_eq!(t.trpre[2], if cl4[i] == 0 { None } else { Some((900, 1100)) });
                // tDAL (note 26): each term rounded up
                assert_eq!(t.tdal_clk, ceil_div(15000, tck[i] as i64) + ceil_div(want, tck[i] as i64));
            }
        }
    }
}

#[test]
fn tref_tdi_and_trfc_by_density_and_width() {
    // Table 2 tREFI and Table 14 tRFC, typed again
    let refi = [(Density::Mb64, 15600, 15600, 80000), (Density::Mb128, 15600, 15600, 80000), (Density::Mb256, 7800, 15600, 80000),
        (Density::Mb512, 7800, 7800, 110000), (Density::Gb1, 7800, 7800, 140000), (Density::Gb2, 7800, 7800, 140000)];
    for (d, x16, x32, rfc) in refi {
        for (w, r) in [(Width::X16, x16), (Width::X32, x32)] {
            let c = Config::new(w, d, "LPDDR400", 5000).unwrap();
            let t = Timings::resolve(&c);
            assert_eq!(t.trefi, r * 1000, "{d:?} {w:?}");
            assert_eq!(t.trfc, rfc);
        }
    }
}

#[test]
fn speed_bins_toml_equals_the_compiled_rows() {
    let grades = parse("speed_bins.toml", "grade");
    assert_eq!(grades.len(), GRADES.len());
    for (r, g) in grades.iter().zip(GRADES) {
        assert_eq!(r["name"], g.name);
        assert_eq!(r["nominal_tck_ps"].parse::<i64>().unwrap(), g.nominal_tck_ps);
        // 100/133/166/185/200 MHz (section 2.3): the clock frequency and the transfer rate
        let mhz: i64 = r["nominal_mhz"].parse().unwrap();
        let want = match g.name {
            "LPDDR200" => 100,
            "LPDDR266" => 133,
            "LPDDR333" => 167,
            "LPDDR370" => 185,
            _ => 200,
        };
        assert!((mhz - want).abs() <= 1, "{} {mhz}", g.name);
    }
    let cls = parse("speed_bins.toml", "cl");
    assert_eq!(cls.len(), CL_ROWS.len());
    for (r, c) in cls.iter().zip(CL_ROWS) {
        assert_eq!(r["grade"], c.grade);
        assert_eq!(r["cl"].parse::<u32>().unwrap(), c.cl);
        assert_eq!(r["tck_min_ps"].parse::<i64>().unwrap(), c.tck_min_ps);
        assert_eq!(r["tck_max_ps"].parse::<i64>().unwrap(), c.tck_max_ps);
        assert_eq!(r["tRPRE_min_milli"].parse::<i64>().unwrap(), c.trpre_min_milli);
        assert_eq!(r["tRPRE_max_milli"].parse::<i64>().unwrap(), c.trpre_max_milli);
        assert_eq!(c.optional, c.cl != 3);
    }
    let bins = parse("speed_bins.toml", "bin");
    assert_eq!(bins.len(), BIN_ROWS.len());
    for (r, b) in bins.iter().zip(BIN_ROWS) {
        assert_eq!((r["grade"].as_str(), r["name"].as_str()), (b.grade, b.name));
        assert_eq!(r["tRCD_ps"].parse::<i64>().unwrap(), b.trcd_ps);
        assert_eq!(r["tRP_ps"].parse::<i64>().unwrap(), b.trp_ps);
    }
    // the [[resolved]] nCK rows of timing.toml are ceil(ps / tCK) of the same values
    for r in parse("timing.toml", "resolved") {
        let ck: i64 = r["tck_ps"].parse().unwrap();
        if let Some(ps) = r.get("min_ps") {
            assert_eq!(r["min_nck"].parse::<i64>().unwrap(), ceil_div(ps.parse().unwrap(), ck), "{r:?}");
        }
    }
}

#[test]
fn rounding_rule_is_ceil() {
    assert_eq!(ceil_div(15000, 5000), 3);
    assert_eq!(ceil_div(15001, 5000), 4);
    assert_eq!(ceil_div(16200, 5400), 3);
    assert_eq!(ceil_div(1, 100_000), 1);
}

fn pin(l: char) -> Vec<u32> {
    match l {
        'H' => vec![1],
        'L' => vec![0],
        _ => vec![0, 1],
    }
}

#[test]
fn commands_toml_decodes_every_pin_combination() {
    let rows = parse("commands.toml", "command");
    assert_eq!(rows.len(), 12);
    let mut matched = 0;
    for r in &rows {
        let c = |k: &str| r[k].chars().next().unwrap();
        for cs in pin(c("cs")) {
            for ras in pin(c("ras")) {
                for cas in pin(c("cas")) {
                    for we in pin(c("we")) {
                        // address pins: A10 as the row prints it
                        for a10 in match r["a10"].as_str() {
                            "H" => vec![1],
                            "L" => vec![0],
                            _ => vec![0, 1],
                        } {
                            let f = CaFrame {
                                cke: Bits::known(1),
                                cs_n: Bits::known(cs),
                                ras_n: Bits::known(ras),
                                cas_n: Bits::known(cas),
                                we_n: Bits::known(we),
                                ba: Bits::known(1),
                                a: Bits::known(a10 << 10 | 0x15),
                            };
                            let d = decode(&f, &AddrMasks::FULL).unwrap();
                            assert_eq!(d.name(), r["name"], "cs {cs} ras {ras} cas {cas} we {we} a10 {a10}");
                            matched += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(matched > 0);
    // together the rows cover all 16 pin codes: CS# high (8 codes) is DESELECT, CS# low gives the 8 distinct commands
    let mut seen = BTreeSet::new();
    for cs in 0..2u32 {
        for code in 0..8u32 {
            let f = CaFrame {
                cke: Bits::known(1),
                cs_n: Bits::known(cs),
                ras_n: Bits::known(code >> 2 & 1),
                cas_n: Bits::known(code >> 1 & 1),
                we_n: Bits::known(code & 1),
                ba: Bits::known(0),
                a: Bits::known(0),
            };
            seen.insert((cs, decode(&f, &AddrMasks::FULL).unwrap().name()));
        }
    }
    assert_eq!(seen.iter().filter(|(cs, _)| *cs == 1).count(), 1);
    assert_eq!(seen.iter().filter(|(cs, _)| *cs == 0).count(), 8, "{seen:?}");
}

#[test]
fn decode_x_handling() {
    let ok = |cs: Bits, ras: Bits| CaFrame { cke: Bits::known(1), cs_n: cs, ras_n: ras, cas_n: Bits::known(1), we_n: Bits::known(1), ba: Bits::x(2), a: Bits::x(14) };
    // CS# high: DESELECT whatever the other pins are
    assert_eq!(decode(&ok(Bits::known(1), Bits::x(1)), &AddrMasks::FULL), Ok(Command::Deselect));
    // CS# X, or CS# low with an X command pin: undecodable
    assert_eq!(decode(&ok(Bits::x(1), Bits::known(1)), &AddrMasks::FULL), Err(Undefined));
    assert_eq!(decode(&ok(Bits::known(0), Bits::x(1)), &AddrMasks::FULL), Err(Undefined));
    // an ACTIVE with floating address pins is flagged x_addr
    let act = decode(&ok(Bits::known(0), Bits::known(0)), &AddrMasks::FULL).unwrap();
    assert!(matches!(act, Command::Active { x_addr: true, .. }));
    // NOP does not care about the address pins
    assert_eq!(decode(&ok(Bits::known(0), Bits::known(1)), &AddrMasks::FULL), Ok(Command::Nop));
}

#[test]
fn cke_rows_are_the_table7_actions() {
    let rows = parse("commands.toml", "cke");
    assert_eq!(rows.len(), 10);
    let actions: BTreeSet<&str> = rows.iter().map(|r| r["action"].as_str()).collect();
    for a in ["Maintain Power Down", "Maintain Self Refresh", "Maintain Deep Power Down", "Exit Power Down", "Exit Self Refresh", "Exit Deep Power Down",
        "Precharge Power Down Entry", "Active Power Down Entry", "Self Refresh entry", "Enter Deep Power Down"] {
        assert!(actions.contains(a), "{a}");
    }
    assert_eq!(parse("commands.toml", "dm").len(), 2);
}

/// Table 4 rows typed by hand (start, sequential, interleaved).
#[test]
fn burst_order_hand_typed_table4() {
    let hex = |s: &str| -> Vec<u32> { s.split('-').map(|c| u32::from_str_radix(c, 16).unwrap()).collect() };
    let rows: &[(u32, u32, &str, &str)] = &[
        (2, 0, "0-1", "0-1"),
        (2, 1, "1-0", "1-0"),
        (4, 0, "0-1-2-3", "0-1-2-3"),
        (4, 1, "1-2-3-0", "1-0-3-2"),
        (4, 2, "2-3-0-1", "2-3-0-1"),
        (4, 3, "3-0-1-2", "3-2-1-0"),
        (8, 0, "0-1-2-3-4-5-6-7", "0-1-2-3-4-5-6-7"),
        (8, 1, "1-2-3-4-5-6-7-0", "1-0-3-2-5-4-7-6"),
        (8, 2, "2-3-4-5-6-7-0-1", "2-3-0-1-6-7-4-5"),
        (8, 3, "3-4-5-6-7-0-1-2", "3-2-1-0-7-6-5-4"),
        (8, 4, "4-5-6-7-0-1-2-3", "4-5-6-7-0-1-2-3"),
        (8, 5, "5-6-7-0-1-2-3-4", "5-4-7-6-1-0-3-2"),
        (8, 6, "6-7-0-1-2-3-4-5", "6-7-4-5-2-3-0-1"),
        (8, 7, "7-0-1-2-3-4-5-6", "7-6-5-4-3-2-1-0"),
        (16, 0, "0-1-2-3-4-5-6-7-8-9-A-B-C-D-E-F", "0-1-2-3-4-5-6-7-8-9-A-B-C-D-E-F"),
        (16, 1, "1-2-3-4-5-6-7-8-9-A-B-C-D-E-F-0", "1-0-3-2-5-4-7-6-9-8-B-A-D-C-F-E"),
        (16, 5, "5-6-7-8-9-A-B-C-D-E-F-0-1-2-3-4", "5-4-7-6-1-0-3-2-D-C-F-E-9-8-B-A"),
        (16, 8, "8-9-A-B-C-D-E-F-0-1-2-3-4-5-6-7", "8-9-A-B-C-D-E-F-0-1-2-3-4-5-6-7"),
        (16, 11, "B-C-D-E-F-0-1-2-3-4-5-6-7-8-9-A", "B-A-9-8-F-E-D-C-3-2-1-0-7-6-5-4"),
        (16, 14, "E-F-0-1-2-3-4-5-6-7-8-9-A-B-C-D", "E-F-C-D-A-B-8-9-6-7-4-5-2-3-0-1"),
        (16, 15, "F-0-1-2-3-4-5-6-7-8-9-A-B-C-D-E", "F-E-D-C-B-A-9-8-7-6-5-4-3-2-1-0"),
    ];
    for (bl, s, seq, il) in rows {
        assert_eq!(burst::order(*bl, *s, false), hex(seq), "BL{bl} start {s} sequential");
        assert_eq!(burst::order(*bl, *s, true), hex(il), "BL{bl} start {s} interleaved");
    }
    // the generated burst.md is the same rule: every printed row equals order()
    let md = std::fs::read_to_string(format!("{}/../../docs/ref/lpddr1/burst.md", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut bl = 0;
    let mut n = 0;
    for l in md.lines() {
        if let Some(b) = l.strip_prefix("## BL = ") {
            bl = b.trim().parse().unwrap();
        } else if l.starts_with("| ") && bl != 0 && !l.contains("start") {
            let c: Vec<&str> = l.split('|').map(str::trim).collect();
            let s = u32::from_str_radix(c[1], 16).unwrap();
            assert_eq!(burst::order(bl, s, false), hex(c[2]));
            assert_eq!(burst::order(bl, s, true), hex(c[3]));
            n += 1;
        }
    }
    assert_eq!(n, 2 + 4 + 8 + 16);
}

#[test]
fn mode_register_codes_match_mode_registers_toml() {
    let st = |s: Status| match s {
        Status::Required => "required",
        Status::Optional => "optional",
        Status::Reserved => "reserved",
    };
    let codes = parse("mode_registers.toml", "code");
    assert_eq!(codes.len(), 8 + 2 + 8 + 8 + 4 + 8);
    for r in &codes {
        let v: u32 = r["value"].parse().unwrap();
        let (got, meaning) = match (r["reg"].as_str(), r["field"].as_str()) {
            ("MR", "BL") => (mr::bl_code(v).1, mr::bl_code(v).0.map(|b| b.to_string())),
            ("MR", "BT") => (Status::Required, Some(if v == 0 { "sequential" } else { "interleave" }.to_string())),
            ("MR", "CL") => (mr::cl_code(v).1, mr::cl_code(v).0.map(|b| b.to_string())),
            ("EMR", "PASR") => (mr::pasr_code(v).1, mr::pasr_code(v).0.map(|(a, b)| format!("{a}/{b}"))),
            ("EMR", "TCSR") => (mr::tcsr_code(v).1, Some(mr::tcsr_code(v).0.to_string())),
            ("EMR", "DS") => (mr::ds_code(v, false).1, mr::ds_code(v, false).0.map(str::to_string)),
            x => panic!("{x:?}"),
        };
        // TCSR codes and the PASR codes beyond "all banks" are optional features
        let want = r["status"].as_str();
        assert_eq!(st(got), want, "{r:?}");
        let m = &r["meaning"];
        match (r["field"].as_str(), meaning) {
            ("BL" | "CL", Some(b)) => assert!(m.starts_with(&b), "{m} vs {b}"),
            ("BL" | "CL", None) => assert_eq!(m, "reserved"),
            ("TCSR", Some(t)) => assert!(m.contains(&t), "{m} vs {t}"),
            ("DS", Some(d)) => assert!(m.contains(&d), "{m} vs {d}"),
            ("DS", None) => assert_eq!(m, "reserved"),
            _ => {}
        }
    }
    // 1.2 V I/O (JESD209A-1 Figure 1): 000 reserved, 001 optional half, 010 and 011 reserved, 100 three-quarter, 101-111 reserved
    let want = [(0, None, Status::Reserved), (1, Some("half"), Status::Optional), (2, None, Status::Reserved), (3, None, Status::Reserved),
        (4, Some("three-quarters"), Status::Required), (5, None, Status::Reserved), (6, None, Status::Reserved), (7, None, Status::Reserved)];
    for (c, n, s) in want {
        assert_eq!(mr::ds_code(c, true), (n, s), "1.2V DS {c}");
    }
    // the register fields
    let fields = parse("mode_registers.toml", "field");
    let get = |reg: &str, name: &str| fields.iter().find(|f| f["reg"] == reg && f["name"] == name).map(|f| (f["lsb"].parse::<u32>().unwrap(), f["width"].parse::<u32>().unwrap()));
    assert_eq!(get("MR", "BL"), Some((0, 3)));
    assert_eq!(get("MR", "BT"), Some((3, 1)));
    assert_eq!(get("MR", "CL"), Some((4, 3)));
    assert_eq!(get("EMR", "PASR"), Some((0, 3)));
    assert_eq!(get("EMR", "TCSR"), Some((3, 2)));
    assert_eq!(get("EMR", "DS"), Some((5, 3)));
    // register accessors
    let m = lpddr1::ModeRegisters { mr: Some(0b0011 | 3 << 4), emr: Some(0b1001_1101) };
    assert_eq!((m.bl(), m.cl(), m.interleave()), (Some(8), Some(3), false));
    assert_eq!((m.pasr(), m.tcsr(), m.ds()), (5, 3, 4));
    // SRR register 0 (Figure 8)
    for r in parse("mode_registers.toml", "srr_density") {
        let code: u32 = r["code"].parse().unwrap();
        let mbit: u32 = r["mbit"].parse().unwrap();
        let c = Config::new(Width::X16, Density::from_mbit(mbit).unwrap(), "LPDDR400", 5000).unwrap();
        let (v, _) = mr::srr_word(&c, 4);
        assert_eq!(v >> 13 & 7, code, "{mbit} Mb");
        assert_eq!(v >> 8 & 7, 4);
        assert_eq!(v >> 11 & 1, 0, "x16");
        assert_eq!(v >> 12 & 1, 0, "device type LPDDR");
        let c32 = Config::new(Width::X32, Density::from_mbit(mbit).unwrap(), "LPDDR400", 5000).unwrap();
        assert_eq!(mr::srr_word(&c32, 4).0 >> 11 & 1, 1, "x32");
    }
    for r in parse("mode_registers.toml", "srr_refresh") {
        let code: u32 = r["code"].parse().unwrap();
        assert_eq!(mr::srr_multiplier_x100(code), r["multiplier_x100"].parse::<u32>().unwrap());
    }
    // the temperature bands follow the TCSR table
    for (t, mult) in [(-10, 400), (15, 400), (16, 400), (45, 400), (46, 200), (70, 200), (71, 100), (85, 100), (86, 25)] {
        assert_eq!(mr::srr_multiplier_x100(mr::srr_rate_code(t)), mult, "{t} degC");
    }
}

#[test]
fn geometry_toml_equals_config_and_sizes_check() {
    let rows = parse("geometry.toml", "geometry");
    assert_eq!(rows.len(), GEOMETRY.len());
    for (r, g) in rows.iter().zip(GEOMETRY) {
        assert_eq!(r["density_mbit"].parse::<u32>().unwrap(), g.density_mbit);
        assert_eq!(r["width"].parse::<u32>().unwrap(), g.width);
        assert_eq!(r["row_bits"].parse::<u32>().unwrap(), g.row_bits);
        assert_eq!(r["col_bits"].parse::<u32>().unwrap(), g.col_bits);
        // size = 2^(rows + cols + 2 banks bits + log2 width) bits
        let bits = g.row_bits + g.col_bits + g.col_a11 as u32 + 2 + g.width.trailing_zeros();
        assert_eq!(1u64 << bits, g.density_mbit as u64 * 1024 * 1024, "{} Mb x{}", g.density_mbit, g.width);
        let w = if g.width == 16 { Width::X16 } else { Width::X32 };
        let o = Options { org_b: g.variant == "b", ..Options::default() };
        let c = Config::with_options(w, Density::from_mbit(g.density_mbit).unwrap(), "LPDDR400", 5000, o).unwrap();
        let geo = c.geometry();
        assert_eq!((geo.row_bits, geo.col_bits), (g.row_bits, g.col_bits + g.col_a11 as u32));
        assert_eq!(geo.trefi_ps, g.trefi_ps);
    }
    // column index: A10 is auto precharge and never a column bit; A11 is the top column bit of the 2 Gb x16
    let c = Config::new(Width::X16, Density::Gb2, "LPDDR400", 5000).unwrap();
    let g = c.geometry();
    assert_eq!(g.cols(), 2048);
    assert_eq!(g.col_of(0x7ff), 0x3ff, "A10 ignored");
    assert_eq!(g.col_of(0xfff), 0x7ff, "A11 on top");
    assert_eq!(g.col_of(1 << 11), 1 << 10);
    assert_eq!(g.col_of(1 << 10), 0);
    let g = Config::new(Width::X16, Density::Mb64, "LPDDR400", 5000).unwrap().geometry();
    assert_eq!(g.cols(), 256);
    assert_eq!(g.col_of(0x3ff), 0xff);
    // 1 Gb x32 organisation b
    assert!(Config::with_options(Width::X16, Density::Gb1, "LPDDR400", 5000, Options { org_b: true, ..Options::default() }).is_err());
}

#[test]
fn config_errors_and_option_gates() {
    assert!(Config::new(Width::X32, Density::Gb1, "LPDDR500", 5000).is_err());
    assert!(Config::new(Width::X32, Density::Gb1, "LPDDR400", 4999).is_err(), "faster than the grade");
    assert!(Config::new(Width::X32, Density::Gb1, "LPDDR400", 100_001).is_err(), "slower than tCK(max)");
    assert!(Config::new(Width::X32, Density::Gb1, "LPDDR400", 100_000).is_ok());
    let c = Config::new(Width::X32, Density::Gb1, "LPDDR333", 6000).unwrap();
    assert!(c.cl_legal(2) && c.cl_legal(3) && !c.cl_legal(4), "CL 4 has no LPDDR333 clock window");
    let c = Config::new(Width::X32, Density::Gb1, "LPDDR400", 5000).unwrap();
    assert!(c.cl_legal(4));
    let c = Config::with_options(Width::X32, Density::Gb1, "LPDDR400", 5000, Options { opt_cl2: false, ..Options::default() }).unwrap();
    assert!(!c.cl_legal(2));
    assert!(Grade::ALL.iter().all(|g| row("tRAS", g.name(), "").is_some()));
}
