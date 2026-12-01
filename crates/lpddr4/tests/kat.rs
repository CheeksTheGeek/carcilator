// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests: the model's tables against the machine-readable references in docs/ref/lpddr4, the command encodings of the test bench
//! against the truth table, the rule registry.

mod common;
use common::*;
use lpddr4::spec::{LAT_X8, LAT_X16, PARAMS_COUNT, param_names};
use lpddr4::{Rule, rules};
use std::collections::BTreeSet;

fn doc(name: &str) -> String {
    let p = format!("{}/../../docs/ref/lpddr4/{name}", env!("CARGO_MANIFEST_DIR"));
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
        } else if l.starts_with("[[") {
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

#[test]
fn timing_rows_equal_timing_toml() {
    let t = doc("timing.toml");
    let rows = blocks(&t, "param");
    assert_eq!(rows.len(), PARAMS_COUNT, "row count of timing.toml and generated.rs");
    let names: BTreeSet<String> = rows.iter().map(|r| get(r, "name").unwrap().trim_matches('"').to_string()).collect();
    let have: BTreeSet<String> = param_names().iter().map(|s| s.to_string()).collect();
    assert_eq!(names, have);
}

#[test]
fn latency_tables_equal_latency_toml() {
    let t = doc("latency.toml");
    for (tab, name) in [(&LAT_X16, "x16"), (&LAT_X8, "x8")] {
        let rows = blocks(&t, name);
        assert_eq!(rows.len(), tab.len(), "{name}");
        for (r, l) in rows.iter().zip(tab.iter()) {
            let n = |k: &str| get(r, k).unwrap().parse::<u32>().unwrap();
            assert_eq!((n("lower"), n("upper"), n("rl"), n("rl_dbi"), n("wl_a"), n("wl_b"), n("nwr"), n("nrtp")), (l.lower, l.upper, l.rl, l.rl_dbi, l.wl_a, l.wl_b, l.nwr, l.nrtp), "{name} {}", l.lower);
        }
    }
}

#[test]
fn command_encodings_follow_the_truth_table() {
    let t = doc("commands.toml");
    let pick = |abbr: &str| -> Option<(Seq, usize)> {
        Some(match abbr {
            "PRE" => (pre(0), 0),
            "REF" => (refpb(0), 0),
            "SRE" => (sre(), 0),
            "SRX" => (srx(), 0),
            "WR-1" => (wr(0, 0, false, false), 0),
            "MWR-1" => (mwr(0, 0, false), 0),
            "RD-1" => (rd(0, 0, false, false), 0),
            "CAS-2" => (rd(0, 0, false, false), 2),
            "MRW-1" => (mrw(0, 0), 0),
            "MRW-2" => (mrw(0, 0), 2),
            "MRR-1" => (mrr(0), 0),
            "ACT-1" => (act(0, 0), 0),
            "ACT-2" => (act(0, 0), 2),
            "MPC" => (mpc(0), 0),
            _ => return None,
        })
    };
    let mut checked = 0;
    for c in blocks(&t, "cmd") {
        let abbr = get(&c, "abbr").unwrap().trim_matches('"').to_string();
        let Some((seq, i)) = pick(&abbr) else { continue };
        let parse = |k: &str| -> Vec<String> {
            get(&c, k).unwrap().trim_matches(|ch| ch == '[' || ch == ']').split(',').map(|x| x.trim().trim_matches('"').to_string()).collect()
        };
        for (cycle, key) in [(i, "r1"), (i + 1, "r2")] {
            if abbr == "CAS-2" && cycle == 1 {
                continue;
            }
            let (cs, ca) = seq[cycle];
            let want_cs = key == "r1";
            assert_eq!(cs, want_cs, "{abbr} {key} CS");
            for (bit, v) in parse(key).iter().enumerate() {
                match v.as_str() {
                    "H" => assert_eq!((ca >> bit) & 1, 1, "{abbr} {key} CA{bit}"),
                    "L" => assert_eq!((ca >> bit) & 1, 0, "{abbr} {key} CA{bit}"),
                    _ => {}
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 20, "{checked}");
}

#[test]
fn every_rule_is_cited_and_named_once() {
    let mut names = BTreeSet::new();
    for r in Rule::ALL {
        assert!(r.src().starts_with("JESD209-4E"), "{}", r.name());
        assert!(names.insert(r.name()), "duplicate rule name {}", r.name());
        assert_eq!(Rule::by_name(r.name()), Some(*r));
    }
    assert!(Rule::ALL.len() >= 80, "{}", Rule::ALL.len());
}

#[test]
fn every_timing_row_is_a_rule_or_a_documented_non_check() {
    let non_checks = [
        "TdIPW", "tDQS2DQ", "tDQ2DQ", "tADR", "tMRZ", "tSDO", "tWLO", "tCKEHDQS", "tCKELODTon", "tCKELODToff", "tODTon", "tODToff", "tAD2DQ7", "tADSPW", "tDQ7SH", "tADVW", "tODToffCBT", "tODTonCBT", "tCKELODTon_m2", "tCKELODToff_m2", "tCKEHODToff", "tINIT0", "tCKb", "tWLWPRE",
        "tCKPRDQS", "tCKPSTDQS", "tPGM", "tPGM_Exit", "tPGMPST", "tCKPGM", "tCH(avg)", "tCL(avg)", "tRPRE", "tRPST", "tRPSTE", "tDQSQ", "tDQSCK", "tDQSCK_rank2rank",
        "tRCD_derate", "tRC_derate", "tRAS_derate", "tRP_derate", "tRRD_derate",
    ];
    for n in param_names() {
        let mapped = rules::for_param(n).is_some();
        let listed = non_checks.contains(&n);
        assert!(mapped ^ listed, "row {n}: mapped = {mapped}, listed as non-check = {listed}");
    }
}

#[test]
fn mode_register_reset_values_follow_table_7() {
    let m = lpddr4::ModeRegisters::reset();
    assert_eq!(m.fsp_op(), 0);
    assert_eq!(m.fsp_wr(), 0);
    assert_eq!(m.of(12, 0), 0x4D);
    assert_eq!(m.of(14, 1), 0x4D);
    assert_eq!(m.shared[4], 0x03);
    assert_eq!(m.shared[32], 0x5A);
    assert_eq!(m.shared[40], 0x3C);
    assert_eq!(m.shared[15], 0x55);
    assert_eq!(m.shared[20], 0x55);
}

/// Every timing row the checker looks up by a literal name exists for every data rate, width and density (a missing row panics the model
/// at run time: tWLH had no row for 533, 1066 and 3733).
#[test]
fn every_looked_up_timing_row_exists_for_every_configuration() {
    let dir = format!("{}/src", env!("CARGO_MANIFEST_DIR"));
    let mut looked: BTreeSet<(String, bool)> = BTreeSet::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "rs") || p.ends_with("generated.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for (pat, max) in [("min_ps(", false), ("max_ps(", true)] {
            for (i, _) in text.match_indices(pat) {
                let rest = &text[i + pat.len()..];
                let arg = rest.split(')').next().unwrap();
                if let Some(q) = arg.split('"').nth(1).filter(|q| q.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') && arg.matches('"').count() == 2) {
                    looked.insert((q.to_string(), max));
                }
            }
        }
    }
    assert!(looked.len() > 40, "the scan found only {} names", looked.len());
    for (name, max) in &looked {
        // Table 176 is TBD for densities other than 8, 12, 16 Gb: the checker looks the row up only where it exists (Device::cycle_ab / cycle_pb)
        if name == "tRFMab" || name == "tRFMpb" {
            continue;
        }
        for rate in [533, 1066, 1600, 2133, 2667, 3200, 3733, 4267] {
            for width in [16, 8] {
                for density in [1, 2, 3, 4, 6, 8, 12, 16] {
                    let t = lpddr4::spec::Timings::new(rate, width, density);
                    assert!(t.row(name, *max).is_some(), "no timing row {name} (max = {max}) for rate {rate} x{width} {density} Gb");
                }
            }
        }
    }
}
