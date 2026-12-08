// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller fault isolation: every controller-side fault knob (`lpddr4_mc::Fault`) must be reported by exactly its own device checker rule and by no other rule.
//! A run that reports nothing, or another rule too, fails.

mod common;
use std::collections::BTreeSet;

use common::*;
use lpddr4::Rule;
use lpddr4_mc::{Fault, Lim, Page, RefreshMode};

fn run(spec: &Spec, seed: u64, ops: usize, idle: u64) -> BTreeSet<Rule> {
    let mut rig = Rig::new(spec);
    let mut tr = Traffic::new(seed);
    tr.write_pct = if seed.is_multiple_of(3) { 10 } else { 45 };
    // odd seeds: little locality (many row misses: tRAS, tRP and the activation limits bind) over a small footprint, so reads (which need data written before) dominate
    // after the first writes; even seeds: mostly row hits
    tr.rows = if seed % 2 == 1 { 6 } else { 3 };
    tr.cols = if seed % 2 == 1 { 8 } else { 4 };
    run_traffic(&mut rig, &mut tr, ops, 8_000_000);
    for _ in 0..idle {
        rig.step();
    }
    rig.rules()
}

fn expect_only(label: &str, got: &BTreeSet<Rule>, rule: Rule) {
    let want: BTreeSet<Rule> = [rule].into();
    assert_eq!(got.iter().map(|r| r.name()).collect::<Vec<_>>(), want.iter().map(|r| r.name()).collect::<Vec<_>>(), "{label}");
}

/// The run configuration that makes a limit bind: per-bank refresh for the per-bank refresh limits and tFAW (which counts REFpb; it never binds on ACT alone, because
/// tFAW = 4 x tRRD or looser), no postponement for tRPab (PREab + REFab under load), a batch of owed REFpb for tpbR2pbR, auto-precharge for the auto-precharge limit.
fn spec_for(base: Spec, l: Lim) -> Spec {
    let mut s = Spec { fault: Fault::Short(l), ..base };
    match l {
        Lim::TrfcPb | Lim::Tfaw => s.refresh = RefreshMode::PerBank,
        Lim::Tpbr2pbr => {
            s.refresh = RefreshMode::PerBank;
            s.pb_batch = 4;
        }
        Lim::TrpAb => s.max_postpone = 0,
        Lim::ApPre => s.page = Page::AutoPre,
        _ => {}
    }
    s
}

/// Limits the device checks that the controller cannot violate alone: tRC = tRAS + tRP is implied (PRE is never earlier than tRAS after the ACT and the ACT never
/// earlier than tRP after the PRE), tFAW = 4 x tRRD in every column of Table 88 (a REFpb counts like an ACT and is spaced by tRRD too), and a tCCD violation overlaps two
/// data bursts (the write waveform, the strobe and the data of both are then rules of their own).
fn implied(l: Lim) -> bool {
    matches!(l, Lim::Trc | Lim::Tfaw)
}

#[test]
fn every_short_limit_is_caught_by_its_own_rule() {
    let mut missed = vec![];
    for base in configs() {
        short_limits(base, &mut missed);
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

fn short_limits(base: Spec, missed: &mut Vec<String>) {
    let mut caught = 0;
    for l in Lim::ALL {
        let s = spec_for(base, l);
        let lab = format!("{}Gb {}ps {l:?}", base.density, base.tck);
        let mut got = BTreeSet::new();
        for seed in 1..=6 {
            got = run(&s, seed, 1500, 0);
            if !got.is_empty() {
                break;
            }
        }
        let names: Vec<_> = got.iter().map(|r| r.name()).collect();
        let tp = lpddr4_mc::Params::new(&s.mc_config().cfg);
        if l == Lim::Trrd && tp.ck(tp.trrd_ps) <= 4 {
            // tRRD of 4 nCK or less is the four cycles an ACT occupies on the command bus: one cycle short would overlap two commands, which the controller cannot send
            assert!(got.is_empty(), "{lab}: {names:?}");
            caught += 1;
            continue;
        }
        if implied(l) {
            if !got.is_empty() {
                missed.push(format!("{lab}: implied by other limits but reported {names:?}"));
            }
            continue;
        }
        if l == Lim::Tccd {
            if !got.contains(&Rule::tCCD) {
                missed.push(format!("{lab}: tCCD not reported, got {names:?}"));
            }
            caught += 1;
            continue;
        }
        if l == Lim::Tmrd {
            // tMRD and tMRW are both 10 nCK at the low rates (the ns floors 14 / 10 ns are below it): one short MRW to command gap then violates both gates
            let p = lpddr4_mc::Params::new(&s.mc_config().cfg);
            let want: Vec<&str> = if p.tmrd_ps == p.tmrw_ps { vec!["tMRD", "tMRW"] } else { vec!["tMRD"] };
            if names != want {
                missed.push(format!("{lab}: want {want:?} got {names:?}"));
            } else {
                caught += 1;
            }
            continue;
        }
        if names != vec![l.rule().name()] {
            missed.push(format!("{lab}: want {} got {names:?}", l.rule().name()));
        } else {
            caught += 1;
        }
    }
    assert_eq!(caught, Lim::ALL.len() - 2, "{missed:#?}");
}

#[test]
fn control_runs_are_clean() {
    for base in [Spec::new(3200, 8, 625), Spec { refresh: RefreshMode::PerBank, ..Spec::new(3200, 8, 625) }] {
        assert!(run(&base, 1, 700, 0).is_empty());
    }
}

#[test]
fn protocol_faults() {
    let base = Spec::new(3200, 8, 625);
    let pb = Spec { refresh: RefreshMode::PerBank, ..base };
    let cases: Vec<(&str, Spec, Fault, u64)> = vec![
        ("ActGap", base, Fault::ActGap, 0),
        ("MrwGap", base, Fault::MrwGap, 0),
        ("RefOpen", base, Fault::RefOpen, 0),
        ("RdClosed", base, Fault::RdClosed, 0),
        ("ActOpen", base, Fault::ActOpen, 0),
        ("PbRepeat", pb, Fault::PbRepeat, 0),
        ("MrReserved", base, Fault::MrReserved, 0),
        ("MrBand", base, Fault::MrBand, 0),
        ("Rfu", base, Fault::Rfu, 0),
        ("InitEarly", base, Fault::InitEarly, 0),
        ("RefSkip", base, Fault::RefSkip { after: 2 }, 120_000),
        ("RefBurst", base, Fault::RefBurst { at: 1, extra: 17 }, 0),
    ];
    let mut bad = vec![];
    for (name, s, f, idle) in cases {
        let s = Spec { fault: f, ..s };
        let mut got = BTreeSet::new();
        for seed in 1..=4 {
            got = run(&s, seed, 700, idle);
            if !got.is_empty() {
                break;
            }
        }
        let names: Vec<_> = got.iter().map(|r| r.name()).collect();
        if names != vec![f.rule().unwrap().name()] {
            bad.push(format!("{name}: want {} got {names:?}", f.rule().unwrap().name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    let _ = expect_only;
}
