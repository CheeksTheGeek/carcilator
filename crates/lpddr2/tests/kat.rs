// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LPDDR2: the model's tables against the machine-readable references in docs/ref/lpddr2 (timing resolution per bin with `RU`
//! rounding, command truth table, mode registers, burst orders Tables 21 / 22, geometry Table 3, refresh Tables 101 / 102) and the
//! catalogue gate (every `timing.toml` parameter is a rule or a classified output / statistic / unobservable; every rule is
//! cited and named once).

mod common;
use common::*;
use lpddr2::command::Cmd;
use lpddr2::spec::{Cell, rows};
use lpddr2::{Config, Density, Kind, ParamUse, Rule, SpeedGrade, Width, burst, classify_param};
use std::collections::{BTreeMap, BTreeSet};

fn doc(name: &str) -> String {
    let p = format!("{}/../../docs/ref/lpddr2/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// The `key = value` pairs of every `[[table]]` block.
fn blocks(text: &str, table: &str) -> Vec<Vec<(String, String)>> {
    let mut out: Vec<Vec<(String, String)>> = Vec::new();
    let head = format!("[[{table}]]");
    let mut cur: Option<Vec<(String, String)>> = None;
    for l in text.lines() {
        let l = l.trim();
        if l == head {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            cur = Some(Vec::new());
        } else if l.starts_with("[[") || l.starts_with('[') {
            if let Some(c) = cur.take() {
                out.push(c);
            }
        } else if let (Some(c), Some((k, v))) = (cur.as_mut(), l.split_once('=')) {
            c.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out
}

fn get<'a>(b: &'a [(String, String)], k: &str) -> Option<&'a str> {
    b.iter().find(|x| x.0 == k).map(|x| x.1.as_str())
}

/// The `{ key = n, ... }` form of a toml cell, parsed into the model's `Cell`.
fn cell_of(s: &str) -> Cell {
    let inner = s.trim().trim_start_matches('{').trim_end_matches('}').trim();
    if inner.starts_with("expr") {
        return Cell::Expr;
    }
    let mut nck = None;
    let mut ps = None;
    let mut ppm = None;
    for kv in inner.split(',') {
        let (k, v) = kv.split_once('=').unwrap();
        let v: i64 = v.trim().parse().unwrap();
        match k.trim() {
            "nck" => nck = Some(v as u32),
            "ps" => ps = Some(v),
            "tck_ppm" => ppm = Some(v),
            k => panic!("cell key {k}"),
        }
    }
    match (nck, ps, ppm) {
        (Some(n), Some(p), None) => Cell::Max(n, p),
        (Some(n), None, None) => Cell::Nck(n),
        (None, Some(p), None) => Cell::Ps(p),
        (None, None, Some(p)) => Cell::Tck(p),
        x => panic!("cell {x:?}"),
    }
}

const BINS: [u32; 10] = [1066, 933, 800, 667, 533, 466, 400, 333, 266, 200];

fn bin_of(s: &str) -> usize {
    let r: u32 = s.trim_matches('"').trim_start_matches("LPDDR2-").parse().unwrap();
    BINS.iter().position(|&b| b == r).unwrap()
}

/// (name, bin) -> (min, max) of timing.toml.
fn toml_params() -> BTreeMap<(String, usize), (Option<Cell>, Option<Cell>)> {
    let t = doc("timing.toml");
    let mut m = BTreeMap::new();
    for b in blocks(&t, "param") {
        let name = get(&b, "name").unwrap().trim_matches('"').to_string();
        let bin = bin_of(get(&b, "bin").unwrap());
        let e = m.entry((name, bin)).or_insert((None, None));
        if let Some(v) = get(&b, "min") {
            e.0 = Some(cell_of(v));
        }
        if let Some(v) = get(&b, "max") {
            e.1 = Some(cell_of(v));
        }
    }
    m
}

#[test]
fn generated_rows_equal_timing_toml() {
    let toml = toml_params();
    let mut seen = 0;
    for r in rows() {
        for bin in 0..10 {
            let (mn, mx) = (r.min[bin], r.max[bin]);
            let t = toml.get(&(r.name.to_string(), bin));
            if mn.is_none() && mx.is_none() {
                assert!(t.is_none(), "{} bin {bin} is in timing.toml but not in the model", r.name);
                continue;
            }
            let t = t.unwrap_or_else(|| panic!("{} bin {bin} missing from timing.toml", r.name));
            assert_eq!(t.0.unwrap_or(Cell::None), mn, "{} bin {bin} min", r.name);
            assert_eq!(t.1.unwrap_or(Cell::None), mx, "{} bin {bin} max", r.name);
            seen += 1;
        }
    }
    assert_eq!(seen, toml.len(), "parameter / bin pairs");
}

/// RU(ps / tck) floored at `nck`.
fn ru(ps: i64, tck: i64, nck: i64) -> u32 {
    ((ps + tck - 1).div_euclid(tck)).max(nck) as u32
}

/// An independent resolution of the core limits straight from timing.toml (12.2.1: nCK = RU(ps / tCK), at least the printed nCK).
#[test]
fn timing_resolution_per_bin_matches_toml() {
    let toml = toml_params();
    let get_min = |name: &str, bin: usize| -> Cell { toml[&(name.to_string(), bin)].0.unwrap() };
    let mut checked = 0;
    for (bin, &rate) in BINS.iter().enumerate() {
        let tck = tck_of(rate) as i64;
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            if kind != Kind::Nvm && matches!(rate, 466 | 266 | 200) {
                continue;
            }
            let c = cfg(kind, Width::X16, Density::Gb1, rate, tck as u32);
            let tm = lpddr2::Timings::resolve(&c, false, false);
            let res = |name: &str| -> u32 {
                match get_min(name, bin) {
                    Cell::Max(n, p) => ru(p, tck, n as i64),
                    Cell::Ps(p) => ru(p, tck, 0),
                    Cell::Nck(n) => n,
                    x => panic!("{name}: {x:?}"),
                }
            };
            assert_eq!(tm.tck_ps as i64, tck);
            if kind == Kind::Nvm {
                for (n, v) in [("tRP(NVM)", tm.trp_nvm), ("tWRA", tm.twra), ("tCCD(NVM)", tm.tccd), ("tWTR(NVM)", tm.twtr), ("tXP(NVM)", tm.txp)] {
                    assert_eq!(res(n), v, "{n} bin {rate}");
                    checked += 1;
                }
                continue;
            }
            // Typ grade rows: tRCD(Typ), tRPpb(Typ), tRPab (4-bank or 8-bank per the geometry)
            let ab = if c.geo.banks == 8 { "tRPab8(Typ)" } else { "tRPab4(Typ)" };
            for (n, v) in [("tRCD(Typ)", tm.trcd), ("tRPpb(Typ)", tm.trppb), (ab, tm.trpab), ("tRAS", tm.tras), ("tRRD", tm.trrd), ("tFAW", tm.tfaw), ("tWR", tm.twr), ("tWTR", tm.twtr), ("tRTP", tm.trtp), ("tXP", tm.txp)] {
                assert_eq!(res(n), v, "{n} bin {rate} {kind:?}");
                checked += 1;
            }
            let ccd = if kind == Kind::S4 { "tCCD(S4)" } else { "tCCD(S2)" };
            assert_eq!(res(ccd), tm.tccd, "{ccd} bin {rate}");
            // tRC = tRAS + tRP, summed in ps before the rounding
            let sum = |a: &str, b: &str| -> u32 {
                let ps = |n: &str| match get_min(n, bin) {
                    Cell::Max(_, p) | Cell::Ps(p) => p,
                    x => panic!("{n} {x:?}"),
                };
                ru(ps(a) + ps(b), tck, 0)
            };
            assert_eq!(sum("tRAS", "tRPpb(Typ)"), tm.trc_pb, "tRC pb bin {rate}");
            assert_eq!(sum("tRAS", ab), tm.trc_ab, "tRC ab bin {rate}");
        }
    }
    assert!(checked > 150, "{checked}");
}

/// Spot values written down from JESD209-2F Table 103 / Table 53 for LPDDR2-800 S4 (Typ): tCK 2.5 ns.
#[test]
fn lpddr2_800_s4_known_values() {
    let c = cfg(Kind::S4, Width::X16, Density::Gb4, 800, 2500);
    let tm = lpddr2::Timings::resolve(&c, false, false);
    assert_eq!((tm.trcd, tm.trppb, tm.trpab, tm.tras), (8, 8, 9, 17), "18 / 18 / 21 / 42 ns at 2.5 ns");
    assert_eq!((tm.twr, tm.trrd, tm.tfaw, tm.tccd, tm.twtr, tm.trtp), (6, 4, 20, 2, 3, 3), "15 ns, 10 ns, 50 ns, 2 nCK, 7.5 ns, 7.5 ns");
    assert_eq!((tm.rl_min, tm.wl_min), (6, 3));
    assert_eq!((tm.trfcab_ps, tm.trefi_ps), (130_000, 3_900_000), "4 Gb S4 tRFCab 130 ns, tREFI 3.9 us (Table 102)");
}

#[test]
fn command_encodings_follow_the_truth_table() {
    let t = doc("commands.toml");
    let mut checked = 0;
    for c in blocks(&t, "command") {
        let name = get(&c, "name").unwrap().trim_matches('"').to_string();
        let rise = get(&c, "rise").unwrap().trim_matches('"').to_string();
        let kinds = get(&c, "kinds").unwrap().to_string();
        let first: Vec<&str> = rise.split_whitespace().take(4).collect();
        if first.iter().any(|b| !matches!(*b, "L" | "H" | "X")) {
            continue;
        }
        let sample = match name.as_str() {
            "MRW" => Cmd::Mrw { ma: 0, op: 0 },
            "MRR" => Cmd::Mrr { ma: 0 },
            "REFpb" => Cmd::RefPb,
            "REFab" => Cmd::RefAb,
            "ACT" => Cmd::Act { ba: 0, row: 0 },
            "WR" => Cmd::Wr { ba: 0, col: 0, ap: false },
            "RD" => Cmd::Rd { ba: 0, col: 0, ap: false },
            "BST" => Cmd::Bst,
            "NOP" => Cmd::Nop,
            "PRE" | "PREab" => Cmd::Pre { ba: 0, all: name == "PREab" },
            "PREACT" => Cmd::Preact { ba: 0, upper: 0 },
            _ => continue,
        };
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            let tag = match kind {
                Kind::S4 => "S4",
                Kind::S2 => "S2",
                Kind::Nvm => "NVM",
            };
            if !kinds.contains(tag) {
                continue;
            }
            let (r, _) = sample.encode(kind);
            for (i, b) in first.iter().enumerate() {
                match *b {
                    "H" => assert_eq!((r >> i) & 1, 1, "{name} {tag} CA{i}"),
                    "L" => assert_eq!((r >> i) & 1, 0, "{name} {tag} CA{i}"),
                    _ => {}
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 12, "{checked}");
}

#[test]
fn command_encode_decode_round_trip() {
    let mut n = 0;
    for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
        let mut cmds = vec![
            Cmd::Mrw { ma: 0xA5, op: 0x5A },
            Cmd::Mrw { ma: 63, op: 0xFF },
            Cmd::Mrr { ma: 0xC3 },
            Cmd::Act { ba: 5, row: if kind == Kind::Nvm { 0x7ABC } else { 0x3ABC } },
            Cmd::Wr { ba: 6, col: 0x7F8, ap: true },
            Cmd::Rd { ba: 3, col: 0x3F0, ap: false },
            Cmd::Bst,
            Cmd::Nop,
        ];
        if kind != Kind::Nvm {
            cmds.extend([Cmd::RefPb, Cmd::RefAb, Cmd::Pre { ba: 4, all: false }, Cmd::Pre { ba: 0, all: true }]);
        } else {
            cmds.push(Cmd::Preact { ba: 2, upper: 0x1ABC });
        }
        for c in cmds {
            let (r, f) = c.encode(kind);
            let d = Cmd::decode(kind, r, f).unwrap();
            // Pre with `all` ignores BA; RefPb / RefAb / Bst / Nop carry nothing
            let want = match c {
                Cmd::Pre { all: true, .. } => Cmd::Pre { ba: ((r >> 7) & 7) as u8, all: true },
                x => x,
            };
            assert_eq!(d, want, "{kind:?} {c:?}");
            n += 1;
        }
    }
    assert!(n > 30);
}

#[test]
fn burst_orders_follow_tables_21_and_22() {
    let seq = |start: u32, bl: u32, inter: bool, wrap: bool| -> Vec<u32> { (0..bl).map(|i| burst::column(start, bl, inter, wrap, i)).collect() };
    // Table 21: sequential wrap
    assert_eq!(seq(2, 4, false, true), [2, 3, 0, 1]);
    assert_eq!(seq(6, 8, false, true), [6, 7, 0, 1, 2, 3, 4, 5]);
    assert_eq!(seq(12, 16, false, true), [12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    // interleaved BL8
    assert_eq!(seq(2, 8, true, true), [2, 3, 0, 1, 6, 7, 4, 5]);
    assert_eq!(seq(6, 8, true, true), [6, 7, 4, 5, 2, 3, 0, 1]);
    // BL4 no-wrap
    assert_eq!(seq(6, 4, false, false), [6, 7, 8, 9]);
    // Table 22: no-wrap BL4 may not cross the page or the sub page boundary
    assert!(burst::nowrap_legal(0x1F8, 0x200, Some(0x200)));
    assert!(!burst::nowrap_legal(0x1FE, 0x200, Some(0x200)));
    assert!(!burst::nowrap_legal(0xFE, 0x400, Some(0x100)));
    assert!(burst::nowrap_legal(0xFE, 0x400, None));
    assert_eq!(burst::subpage_cols(4096, 16), Some(0x400));
    assert_eq!(burst::subpage_cols(4096, 32), None);
}

#[test]
fn geometry_follows_table_3() {
    // (kind, density, banks, rows R0-Rn, columns C0-Cn for x8)
    let t = [
        (Kind::S4, Density::Mb64, 4, 11, 8),
        (Kind::S2, Density::Mb128, 4, 11, 9),
        (Kind::S4, Density::Mb256, 4, 12, 9),
        (Kind::S2, Density::Mb512, 4, 12, 10),
        (Kind::S2, Density::Gb1, 4, 13, 10),
        (Kind::S4, Density::Gb1, 8, 12, 10),
        (Kind::S2, Density::Gb2, 4, 14, 10),
        (Kind::S4, Density::Gb2, 8, 13, 10),
        (Kind::S4, Density::Gb4, 8, 13, 11),
        (Kind::S4, Density::Gb8, 8, 14, 11),
    ];
    for (k, d, banks, rmax, cmax) in t {
        for (w, dc) in [(Width::X8, 0), (Width::X16, 1), (Width::X32, 2)] {
            let c = Config::new(k, w, d, 800, 2500).unwrap();
            assert_eq!((c.geo.banks, c.geo.row_bits, c.geo.col_bits), (banks, rmax + 1, cmax + 1 - dc), "{k:?} {d:?} {w:?}");
        }
    }
}

#[test]
fn refresh_tables_101_102() {
    // Table 102 (S4) and 101 (S2): tREFI at Tc <= 85 C and the all-bank refresh time
    for (k, d, refi_us, rfc_ns) in [(Kind::S4, Density::Gb4, 3.9, 130.0), (Kind::S4, Density::Gb1, 7.8, 130.0), (Kind::S4, Density::Gb8, 3.9, 210.0), (Kind::S2, Density::Mb64, 15.6, 90.0), (Kind::S2, Density::Gb1, 7.8, 130.0)] {
        let c = Config::new(k, Width::X16, d, 800, 2500).unwrap();
        let r = c.refresh().unwrap();
        assert_eq!((r.trefi_ps as f64 / 1e6, r.trfcab_ps as f64 / 1e3), (refi_us, rfc_ns), "{k:?} {d:?}");
    }
}

#[test]
fn mode_register_rules() {
    use lpddr2::mr::{MrCheck, check_write};
    let s4 = Config::new(Kind::S4, Width::X16, Density::Gb4, 800, 2500).unwrap();
    let nvm = Config::new(Kind::Nvm, Width::X16, Density::Gb1, 800, 2500).unwrap();
    // MR1: BL code 011 (BL8) with nWR 6 (code 100 = 6): legal; BL code 000 and 111 reserved; nWR 0 / 7 reserved
    assert_eq!(check_write(&s4, 1, 0b1000_0011), MrCheck::Ok);
    assert!(matches!(check_write(&s4, 1, 0b1000_0000), MrCheck::Bad(_)));
    assert!(matches!(check_write(&s4, 1, 0b1000_0111), MrCheck::Bad(_)));
    assert!(matches!(check_write(&s4, 1, 0b0000_0011), MrCheck::Bad(_)));
    // MR2: RL / WL codes 1..6
    for code in 1..=6 {
        assert_eq!(check_write(&s4, 2, code), MrCheck::Ok);
    }
    assert!(matches!(check_write(&s4, 2, 0), MrCheck::Bad(_)));
    assert!(matches!(check_write(&s4, 2, 7), MrCheck::Bad(_)));
    // MR3 drive strength: 1 2 3 4 6 7 (the others reserved)
    for (code, ok) in [(0, false), (1, true), (2, true), (3, true), (4, true), (5, false), (6, true), (7, true), (8, false)] {
        assert_eq!(matches!(check_write(&s4, 3, code), MrCheck::Ok), ok, "MR3 {code}");
    }
    // MR4 / MR5..8 are read only: no effect; MR11..15 reserved
    assert_eq!(check_write(&s4, 4, 0), MrCheck::Ignored);
    assert_eq!(check_write(&s4, 8, 0), MrCheck::Ignored);
    assert!(matches!(check_write(&s4, 12, 0), MrCheck::Bad(_)));
    // NVM only registers
    assert_eq!(check_write(&nvm, 24, 1), MrCheck::Ok);
    assert!(matches!(check_write(&nvm, 24, 3), MrCheck::Bad(_)));
    assert_eq!(check_write(&s4, 24, 1), MrCheck::Ignored);
}

#[test]
fn every_timing_parameter_is_classified() {
    let mut unknown = Vec::new();
    let mut used = BTreeSet::new();
    for r in rows() {
        match classify_param(r.name) {
            None => unknown.push(r.name),
            Some(ParamUse::Rule(x)) => {
                used.insert(x);
            }
            Some(_) => {}
        }
    }
    assert!(unknown.is_empty(), "unclassified timing.toml parameters: {unknown:?}");
    // the parameters that are rules cover the rule registry's timing rules named like a parameter
    for r in Rule::ALL {
        if let Some(row) = rows().iter().find(|x| x.name == r.name()) {
            assert!(matches!(classify_param(row.name), Some(ParamUse::Rule(x)) if x == *r), "{}", r.name());
        }
    }
    assert!(used.len() > 40, "{}", used.len());
}

#[test]
fn every_rule_is_cited_and_named_once() {
    let mut names = BTreeSet::new();
    for r in Rule::ALL {
        assert!(names.insert(r.name()), "rule name {} twice", r.name());
        assert!(r.src().contains("JESD209-2F") || r.src().contains("docs/design/lpddr2.md"), "{}: no citation", r.name());
        assert_eq!(Rule::by_name(r.name()), Some(*r));
    }
    assert!(Rule::ALL.len() > 80);
}

#[test]
fn a_bogus_rule_id_is_rejected() {
    assert_eq!(Rule::by_name("tBOGUS"), None);
    assert_eq!(classify_param("tBOGUS"), None);
}

#[test]
fn speed_grade_variants_exist() {
    for g in [SpeedGrade::Fast, SpeedGrade::Typ, SpeedGrade::Slow] {
        let c = Config::with_options(Kind::S4, Width::X16, Density::Gb4, 800, 2500, g, Default::default()).unwrap();
        let tm = lpddr2::Timings::resolve(&c, false, false);
        assert!(tm.trcd >= 6);
    }
}
