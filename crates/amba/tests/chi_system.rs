// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Random coherent traffic through the CHI system model (RN-F caches, RN-I, HN-F with directory and Request Retry, SN-F memory, real
//! L-credit links): the checker (every rule) and the golden data / single-writer scoreboard must stay clean over many operations and
//! seeds; each injected protocol bug must be caught by its expected rule or scoreboard line.

use amba::chi::Rule;
use amba::chi_sys::*;
use std::collections::BTreeMap;

fn run(cfg: ChiSysCfg, ops: u64) -> ChiSystem {
    let mut s = ChiSystem::new(cfg);
    s.run(ops, ops * 600 + 100_000);
    s
}

fn report(s: &ChiSystem) -> String {
    format!(
        "errors {:?}; violations {:?}; stats {:?}",
        s.errors.iter().take(3).collect::<Vec<_>>(),
        s.ck.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>(),
        s.stats
    )
}

fn cfg_for(seed: u64) -> ChiSysCfg {
    let n_rnf = 2 + (seed % 3) as usize;
    let n_lines = 2 + (seed / 3 % 6) as usize;
    let mut c = ChiSysCfg::new(n_rnf, seed % 4 != 3, n_lines, seed * 104_729 + 7);
    c.issue_pct = 10 + (seed % 5) as u32 * 15;
    c.retry_pct = (seed % 3) as u32 * 4;
    c
}

#[test]
fn smoke_clean() {
    let s = run(ChiSysCfg::new(3, true, 4, 1), 3_000);
    assert!(s.errors.is_empty() && s.ck.violations.is_empty(), "{}", report(&s));
    assert!(s.stats.ops >= 3_000, "{}", report(&s));
}

#[test]
fn many_seeds_clean() {
    let mut total = 0u64;
    let mut cov: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut st = ChiStats::default();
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
        st.retries += s.stats.retries;
        st.flits += s.stats.flits;
    }
    eprintln!("chi system: {total} operations over 40 seeds, checker + scoreboard clean; {st:?}");
    eprintln!("chi coverage (flits): {cov:?}");
    assert!(total >= 4_000_000);
    for k in [
        "ReadShared",
        "ReadClean",
        "ReadNotSharedDirty",
        "ReadUnique",
        "ReadOnce",
        "ReadNoSnp",
        "CleanUnique",
        "MakeUnique",
        "CleanShared",
        "CleanInvalid",
        "Evict",
        "WriteBackFull",
        "WriteCleanFull",
        "WriteEvictFull",
        "WriteUniqueFull",
        "WriteUniquePtl",
        "WriteNoSnpFull",
        "SnpShared",
        "SnpClean",
        "SnpOnce",
        "SnpNotSharedDirty",
        "SnpUnique",
        "SnpCleanShared",
        "SnpCleanInvalid",
        "SnpMakeInvalid",
    ] {
        assert!(cov.get(k).copied().unwrap_or(0) > 0, "no {k} in the clean runs");
    }
    assert!(st.retries > 0, "Request Retry never exercised");
}

fn faulty(f: ChiFault, seed: u64) -> (ChiSystem, ChiSystem) {
    let mut c = cfg_for(seed);
    c.fault = Some(f);
    let bad = run(c.clone(), 20_000);
    c.fault = None;
    let good = run(c, 20_000);
    (bad, good)
}

#[test]
fn injected_stale_data_is_caught_by_the_data_scoreboard() {
    let (bad, good) = faulty(ChiFault::StaleData, 4);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    // each scoreboard site that reports a stale value is pinned by its own text (site-level mutation run, tools/mutate/run.sh)
    for text in ["received stale data", "holds stale copy of line", "load hit on line"] {
        assert!(bad.errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", report(&bad));
    }
}

#[test]
fn injected_illegal_state_is_caught_by_st3() {
    let (bad, good) = faulty(ChiFault::IllegalState, 5);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.ck.fired(Rule::ReqEndState), "{}", report(&bad));
}

#[test]
fn injected_missing_snoop_is_caught_by_single_writer_checks() {
    let (bad, good) = faulty(ChiFault::MissingSnoop, 6);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.errors.iter().any(|e| e.contains("single-writer")), "{}", report(&bad));
    assert!(bad.ck.fired(Rule::UniqueNotExclusive), "{}", report(&bad));
}

#[test]
fn injected_credit_leak_is_caught_by_lnk6() {
    let (bad, good) = faulty(ChiFault::CreditLeak, 7);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.ck.fired(Rule::CreditLeak), "{}", report(&bad));
}

#[test]
fn injected_missing_compack_is_caught_by_rsp6() {
    let (bad, good) = faulty(ChiFault::MissingCompAck, 8);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.fault_consumed(), "the fault never triggered");
    assert!(bad.ck.fired(Rule::CompAckMissing), "{}", report(&bad));
}



// report-site test (site-level mutation run, tools/mutate/run.sh): the scoreboard's two-dirty-owners line, which the seeds above do not reach
#[test]
fn injected_illegal_state_ends_in_two_dirty_owners() {
    let (bad, good) = faulty(ChiFault::IllegalState, 15);
    assert!(good.errors.is_empty() && good.ck.violations.is_empty(), "{}", report(&good));
    assert!(bad.errors.iter().any(|e| e.contains("two dirty owners of line")), "{}", report(&bad));
}
