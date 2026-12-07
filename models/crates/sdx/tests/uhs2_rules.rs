// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UHS-II link rules end to end on the symbol bench: the clean scenario reports nothing and passes its scoreboard, every one-step fault is
//! reported by exactly its own rule.

use sdx::fault::UFault;
use sdx::uhs2::bench;
use sdx::uhs2_chk::UhsChecker;

fn run(f: UFault) -> (Vec<String>, Vec<&'static str>) {
    let (hf, df) = if f.side() == "host" { (f, UFault::None) } else { (UFault::None, f) };
    let mut ck = UhsChecker::new();
    let (errs, _) = bench(hf, df, |t, h, d| ck.slot(t, h, d));
    for v in &ck.v {
        eprintln!("  {} t={} {}", v.rule.id(), v.t, v.msg);
    }
    (errs, ck.ids())
}

#[test]
fn clean_scenario() {
    let (errs, ids) = run(UFault::None);
    assert!(errs.is_empty(), "scoreboard: {errs:?}");
    assert!(ids.is_empty(), "rules: {ids:?}");
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in UFault::ALL {
        let (_, ids) = run(f);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn seeds_move_the_end_time_and_stay_clean() {
    let mut ends = std::collections::BTreeSet::new();
    for seed in 0..6u64 {
        let mut ck = UhsChecker::new();
        let (errs, t) = sdx::uhs2::bench_seeded(UFault::None, UFault::None, seed, |t, h, d| ck.slot(t, h, d));
        assert!(errs.is_empty(), "seed {seed}: {errs:?}");
        assert!(ck.ids().is_empty(), "seed {seed}: {:?}", ck.ids());
        ends.insert(t);
    }
    assert!(ends.len() >= 5, "the seeds must perturb the run: {ends:?}");
}
