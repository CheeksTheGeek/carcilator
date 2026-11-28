// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level ACE system (`ace_pin`): caching managers, an ACE-Lite I/O manager, the snoop-filter interconnect and the pin-to-event
//! monitor adapter, back to back. Clean runs must leave the checker and the golden / single-writer scoreboard clean; each injected fault
//! must be caught by its own rule or scoreboard line while the same seed without the fault is clean.

use amba::ace::Rule;
use amba::ace_pin::*;

fn bench(seed: u64, fault: Option<PinFault>, ops: u64) -> AceBench {
    bench_dir(seed, fault, ops, false)
}

fn bench_dir(seed: u64, fault: Option<PinFault>, ops: u64, reverse: bool) -> AceBench {
    let n_cached = 2 + (seed % 2) as usize;
    let n_lite = 1 + (seed / 2 % 2) as usize;
    let n_lines = 4 + (seed / 4 % 4) as usize;
    let mut b = AceBench::new(n_cached, n_lite, n_lines, n_lines * 2 / 3, seed, ops, 20 + (seed % 3) as u32 * 20, fault);
    b.reverse = reverse;
    b.run(ops * 400 + 50_000);
    b
}

fn report(b: &AceBench) -> String {
    let w = b.w.lock().unwrap();
    format!(
        "cycle {} done {} busy {}; errors {:?}; violations {:?}; ops {:?}",
        b.cycle,
        b.all_done(),
        b.ic.busy(),
        w.errors.iter().take(3).collect::<Vec<_>>(),
        b.mon.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
        w.ops
    )
}

#[test]
fn smoke_clean() {
    let b = bench(1, None, 600);
    assert!(b.all_done(), "{}", report(&b));
    assert_eq!(b.mon.violations(), 0, "{}", report(&b));
    assert!(b.mon.rtl_ops.iter().all(|n| *n > 0), "{:?}", b.mon.rtl_ops);
}

#[test]
fn many_seeds_clean() {
    let mut cov = std::collections::BTreeMap::new();
    for seed in 0..40u64 {
        let b = bench(seed, None, 20_000);
        assert!(b.all_done(), "seed {seed}: {}", report(&b));
        assert_eq!(b.mon.violations(), 0, "seed {seed}: {}", report(&b));
        for (k, v) in &b.mon.ck.counts {
            *cov.entry(*k).or_insert(0u64) += v;
        }
        for l in &b.lites {
            assert!(l.checked > 0, "seed {seed}: the Lite manager never read back a line it owns");
            assert!(l.errors.is_empty());
        }
    }
    eprintln!("ace pin coverage: {cov:?}");
    for k in ["ReadOnce", "ReadShared", "ReadUnique", "CleanUnique", "MakeUnique", "WriteUnique", "WriteLineUnique", "WriteBack", "Evict", "snp:ReadUnique", "snp:CleanInvalid"] {
        assert!(cov.get(k).copied().unwrap_or(0) > 0, "no {k}");
    }
}

fn faulty(f: PinFault, seed: u64) -> (AceBench, AceBench) {
    (bench(seed, Some(f), 3000), bench(seed, None, 3000))
}

#[test]
fn stale_data_is_caught_by_the_data_scoreboard() {
    let (bad, good) = faulty(PinFault::StaleData, 4);
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains("stale")), "{}", report(&bad));
}

#[test]
fn illegal_state_is_caught_by_st6() {
    let (bad, good) = faulty(PinFault::IllegalState, 5);
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::ReadEndState), "{}", report(&bad));
}

#[test]
fn missing_snoop_is_caught_by_single_writer_checks() {
    let (bad, good) = faulty(PinFault::MissingSnoop, 6);
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains("single-writer")), "{}", report(&bad));
    assert!(bad.mon.ck.fired(Rule::UniqueNotExclusive), "{}", report(&bad));
}

#[test]
fn missing_rack_is_caught_by_ack4() {
    let (bad, good) = faulty(PinFault::MissingRack, 7);
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::AckMissing), "{}", report(&bad));
}

/// The models of one edge evaluated in the opposite order (as another simulator may): same verdicts, clean and faulty.
#[test]
fn evaluation_order_does_not_matter() {
    for seed in 0..8u64 {
        let (a, b) = (bench_dir(seed, None, 5000, false), bench_dir(seed, None, 5000, true));
        assert!(b.all_done() && b.mon.violations() == 0, "seed {seed} reversed: {}", report(&b));
        assert_eq!(a.w.lock().unwrap().ops, b.w.lock().unwrap().ops, "seed {seed}: same traffic in both orders");
        // the whole bus history is the same, not just the operation counts: same cycle count, same number of events, same coverage
        assert_eq!((a.cycle, a.mon.n_events), (b.cycle, b.mon.n_events), "seed {seed}: the two evaluation orders diverged");
        assert_eq!(a.mon.ck.counts, b.mon.ck.counts, "seed {seed}: the two evaluation orders saw different transactions");
    }
    let bad = bench_dir(5, Some(PinFault::IllegalState), 3000, true);
    assert!(bad.mon.ck.fired(Rule::ReadEndState), "{}", report(&bad));
    let bad = bench_dir(6, Some(PinFault::MissingSnoop), 3000, true);
    assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains("single-writer")), "{}", report(&bad));
}
