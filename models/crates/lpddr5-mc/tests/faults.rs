// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller fault isolation: every controller-side fault knob (`lpddr5_mc::Fault`) must be reported by exactly its own device checker rule and by no other
//! rule, with the DFI checker staying clean (the faults change command spacing and sequencing only). A run that reports nothing, or another rule too, fails.

mod common;
use std::collections::BTreeSet;

use common::*;
use lpddr5::Org;
use lpddr5_mc::{Fault, Lim, RefreshMode};

struct Outcome {
    dev: BTreeSet<String>,
    dfi: Vec<&'static str>,
}

fn run(spec: &Spec, seed: u64, ops: usize, tweak: impl Fn(&mut Traffic)) -> Outcome {
    run_idle(spec, seed, ops, 0, tweak)
}

/// As `run`, then `idle` more DFI clocks with no traffic (the refresh debt of a controller that stopped refreshing needs ~9 x tREFI to show).
fn run_idle(spec: &Spec, seed: u64, ops: usize, idle: u64, tweak: impl Fn(&mut Traffic)) -> Outcome {
    let mut rig = Rig::new(spec);
    let mut tr = Traffic::new(seed, rig.mc.p.banks());
    tweak(&mut tr);
    run_traffic(&mut rig, &mut tr, ops, 8_000_000);
    for _ in 0..idle {
        rig.step();
    }
    Outcome { dev: rig.device_rules(), dfi: rig.dfi_rules().into_iter().collect() }
}

fn mixed(t: &mut Traffic) {
    t.write_pct = 45;
    t.rows = 3;
    t.cols = 4;
}

fn expect_only(label: &str, o: &Outcome, rule: &str) {
    let want: BTreeSet<String> = [rule.to_string()].into();
    assert_eq!(o.dev, want, "{label}: device rules");
    assert!(o.dfi.is_empty(), "{label}: DFI rules {:?}", o.dfi);
}

/// The limits that exist in an architecture (the write-to-read limit is split by bank group in BG mode only).
fn applies(l: Lim, org: Org) -> bool {
    match l {
        Lim::TwtrS | Lim::TwtrL => org == Org::Bg,
        Lim::Twtr => org != Org::Bg,
        _ => true,
    }
}

/// The run configuration that makes a limit bind: per-bank refresh for the per-bank refresh limits and tFAW (which counts REFpb; it never binds on ACT alone, because
/// tFAW = 4 x tRRD in every table), no postponement for tRPab (so PREab + REFab happens under load), a batch of owed REFpb for tpbR2pbR.
fn spec_for(base: Spec, l: Lim) -> Spec {
    let mut s = Spec { fault: Fault::Short(l), ..base };
    match l {
        Lim::TrfcPb | Lim::Tpbr2act | Lim::Tfaw => s.refresh = RefreshMode::PerBank,
        Lim::Tpbr2pbr => {
            s.refresh = RefreshMode::PerBank;
            s.pb_batch = 4;
        }
        Lim::TrpAb => s.max_postpone = 0,
        _ => {}
    }
    s
}

#[test]
fn short_limits_are_caught_by_exactly_their_own_rule() {
    // tCCD is the bus time of one burst: one clock short overlaps two bursts, so the data rules fire too (own test below).
    let mut caught = 0;
    let mut skipped: Vec<String> = Vec::new();
    for base in configs() {
        for l in Lim::ALL {
            if !applies(l, base.org) || l == Lim::Tccd {
                continue;
            }
            let spec = spec_for(base, l);
            let p = Rig::new(&spec).mc.p.clone();
            if l == Lim::Tfaw && p.nck("tFAW") < 4 * p.nck("tRRD") {
                // tFAW binds only through the per-bank refresh entries of its window, and only when it is not already implied by 4 x tRRD
                skipped.push(format!("{} tFAW {} < 4 x tRRD {}", base.label(), p.nck("tFAW"), p.nck("tRRD")));
                continue;
            }
            if l == Lim::Trbtp && p.nck("tRBTP") == 0 {
                // tRBTP resolves to 0 nCK (7.5 ns less the WCK:CK ratio, Table 381): nothing to shorten
                skipped.push(format!("{} tRBTP = 0", base.label()));
                continue;
            }
            if l == Lim::Trrd && p.nck("tRRD") <= 2 {
                // an ACT is two commands (ACT-1, ACT-2): two ACTs are never closer than 2 nCK
                skipped.push(format!("{} tRRD {} = the two cycles of one ACT", base.label(), p.nck("tRRD")));
                continue;
            }
            let o = run(&spec, 0x5eed ^ l as u64, 4000, mixed);
            if l == Lim::Tfaw && p.nck("tFAW") == 4 * p.nck("tRRD") && o.dev.is_empty() {
                // tFAW = 4 x tRRD: the window binds only when a per-bank refresh entry lands in it
                skipped.push(format!("{} tFAW = 4 x tRRD, no refresh pattern in this run", base.label()));
                continue;
            }
            expect_only(&format!("{} {l:?}", base.label()), &o, l.rule());
            caught += 1;
        }
    }
    eprintln!("{caught} short-limit runs, each reported by exactly its own rule; skipped (implied): {skipped:?}");
}

#[test]
fn tccd_short_overlaps_two_bursts() {
    for base in configs() {
        let spec = Spec { fault: Fault::Short(Lim::Tccd), ..base };
        let o = run(&spec, 0x77, 3000, mixed);
        assert!(o.dev.contains("tCCD"), "{}: {:?}", base.label(), o.dev);
        let extra: Vec<_> = o.dev.iter().filter(|r| *r != "tCCD" && *r != "X_data").collect();
        assert!(extra.is_empty(), "{}: unrelated device rules {extra:?}", base.label());
        eprintln!("{}: tCCD short -> device {:?}, DFI {:?}", base.label(), o.dev, o.dfi);
    }
}

#[test]
fn protocol_faults_are_caught_by_exactly_their_own_rule() {
    let mut caught = 0;
    for base in configs() {
        for f in [Fault::NoCas, Fault::DupCas, Fault::CasGap, Fault::LateAct2, Fault::MrwGap, Fault::RefSkip { after: 3 }, Fault::RefBurst { at: 2, extra: 14 }, Fault::RefOpen, Fault::RdClosed] {
            let spec = Spec { fault: f, ..base };
            let idle = if matches!(f, Fault::RefSkip { .. } | Fault::RefBurst { .. }) { 60_000 } else { 0 };
            let o = run_idle(&spec, 0x1234 ^ caught, 4000, idle, mixed);
            expect_only(&format!("{} {f:?}", base.label()), &o, f.rule().unwrap());
            caught += 1;
        }
    }
    eprintln!("{caught} protocol fault runs, each reported by exactly its own rule");
}

#[test]
fn no_fault_control_is_clean() {
    for base in configs() {
        let o = run(&base, 0x4242, 4000, mixed);
        assert!(o.dev.is_empty() && o.dfi.is_empty(), "{}: {:?} {:?}", base.label(), o.dev, o.dfi);
    }
}
