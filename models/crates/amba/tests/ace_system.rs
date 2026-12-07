// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Random coherent traffic through the ACE system model: the checker (every rule) and the golden data / single-writer scoreboard must
//! stay clean over many operations and seeds; each injected protocol bug must be caught by its expected rule or scoreboard line.

use amba::ace::Rule;
use amba::ace_sys::*;
use std::collections::BTreeMap;

fn run(cfg: AceSysCfg, ops: u64) -> AceSystem {
    let mut s = AceSystem::new(cfg);
    s.run(ops, ops * 400 + 100_000);
    s
}

fn report(s: &AceSystem) -> String {
    format!(
        "errors {:?}; violations {:?}; stats {:?}",
        s.errors.iter().take(3).collect::<Vec<_>>(),
        s.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
        s.stats
    )
}

fn cfg_for(seed: u64) -> AceSysCfg {
    let n_cached = 2 + (seed % 3) as usize;
    let n_lite = 1 + (seed / 3 % 2) as usize;
    let n_lines = 2 + (seed / 6 % 6) as usize;
    let mut c = AceSysCfg::new(n_cached, n_lite, n_lines, seed * 7919 + 13);
    c.issue_pct = 10 + (seed % 5) as u32 * 15;
    c
}

#[test]
fn smoke_clean() {
    let s = run(AceSysCfg::new(3, 1, 4, 1), 5_000);
    assert!(s.errors.is_empty() && s.ck.violations.is_empty(), "{}", report(&s));
    assert!(s.stats.ops >= 5_000);
}

/// 40 seeds x 100k operations, varied topology and contention: checker clean, scoreboard clean, every transaction and snoop type seen.
#[test]
fn many_seeds_clean() {
    let mut total = 0u64;
    let mut cov: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut st = AceStats::default();
    for seed in 0..40u64 {
        let s = run(cfg_for(seed), 100_000);
        assert!(s.errors.is_empty() && s.ck.violations.is_empty(), "seed {seed}: {}", report(&s));
        assert!(s.stats.ops >= 100_000, "seed {seed}: only {} ops in {} cycles", s.stats.ops, s.now);
        total += s.stats.ops;
        for (k, v) in &s.ck.counts {
            *cov.entry(k).or_insert(0) += v;
        }
        st.loads += s.stats.loads;
        st.stores += s.stats.stores;
        st.evicts += s.stats.evicts;
        st.snoops += s.stats.snoops;
        st.lost_cleanunique += s.stats.lost_cleanunique;
    }
    eprintln!("ace system: {total} operations over 40 seeds, checker + scoreboard clean; {st:?}");
    eprintln!("ace coverage (events): {cov:?}");
    assert!(total >= 4_000_000);
    for k in [
        "ReadOnce",
        "ReadClean",
        "ReadNotSharedDirty",
        "ReadShared",
        "ReadUnique",
        "CleanUnique",
        "MakeUnique",
        "CleanShared",
        "CleanInvalid",
        "WriteUnique",
        "WriteLineUnique",
        "WriteClean",
        "WriteBack",
        "Evict",
        "WriteEvict",
        "snp:ReadOnce",
        "snp:ReadShared",
        "snp:ReadClean",
        "snp:ReadNotSharedDirty",
        "snp:ReadUnique",
        "snp:CleanShared",
        "snp:CleanInvalid",
        "snp:MakeInvalid",
    ] {
        assert!(cov.get(k).copied().unwrap_or(0) > 0, "no {k} in the clean runs");
    }
    assert!(st.lost_cleanunique > 0, "the lost-copy CleanUnique path was never exercised");
}

fn faulty(f: AceFault, seed: u64) -> (AceSystem, AceSystem) {
    let mut c = cfg_for(seed);
    c.fault = Some(f);
    let bad = run(c.clone(), 30_000);
    c.fault = None;
    let good = run(c, 30_000);
    (bad, good)
}

#[test]
fn injected_stale_data_is_caught_by_the_data_scoreboard() {
    let (bad, good) = faulty(AceFault::StaleData, 4);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    // each scoreboard site that reports a stale value is pinned by its own text (site-level mutation run, tools/mutate/run.sh)
    for text in ["received stale data", "holds stale copy of line"] {
        assert!(bad.errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", report(&bad));
    }
}

#[test]
fn injected_illegal_state_is_caught_by_st6() {
    let (bad, good) = faulty(AceFault::IllegalState, 5);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.ck.fired(Rule::ReadEndState), "{}", report(&bad));
}

#[test]
fn injected_missing_snoop_is_caught_by_single_writer_checks() {
    let (bad, good) = faulty(AceFault::MissingSnoop, 6);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.errors.iter().any(|e| e.contains("single-writer")), "{}", report(&bad));
    assert!(bad.ck.fired(Rule::UniqueNotExclusive), "{}", report(&bad));
}

#[test]
fn injected_missing_rack_is_caught_by_ack4() {
    let (bad, good) = faulty(AceFault::MissingRack, 7);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.ck.fired(Rule::AckMissing), "{}", report(&bad));
}

// report-site tests (site-level mutation run, tools/mutate/run.sh): scoreboard lines that the seeds above do not reach inside their first 50 errors
#[test]
fn injected_stale_data_is_also_seen_by_a_load_hit_and_a_lite_read_once() {
    let (bad, good) = faulty(AceFault::StaleData, 1);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    for text in ["load hit on line", "lite mgr", "received stale data"] {
        assert!(bad.errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", report(&bad));
    }
}

#[test]
fn injected_illegal_state_ends_in_two_dirty_owners() {
    let (bad, good) = faulty(AceFault::IllegalState, 7);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.errors.iter().any(|e| e.contains("two dirty owners of line")), "{}", report(&bad));
}
