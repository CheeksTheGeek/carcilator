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
    // each scoreboard site that reports a stale value is pinned by its own text (site-level mutation run, tools/mutate/run.sh)
    for text in ["received stale data", "holds stale copy of line", "load hit on line", "interconnect: ReadOnce of line"] {
        assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", report(&bad));
    }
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

fn xbench(seed: u64, fault: Option<PinFault>, ops: u64, reverse: bool) -> AceBench {
    let mut b = AceBench::new(3, 2, 8, 5, seed, ops, 40, fault).with_xdata();
    b.reverse = reverse;
    b.run(ops * 400 + 50_000);
    b
}

/// Unknown data bits written by the ACE-Lite managers travel through the interconnect and the caching managers' caches (ReadShared fills,
/// snoop data) and come back to the writer unchanged; the golden line carries the mask too.
#[test]
fn unknown_data_bits_are_carried() {
    let mut cached_x = 0;
    let mut b_x = [0u64; 3];
    for seed in 0..6u64 {
        let b = xbench(seed, None, 4000, false);
        assert!(b.all_done(), "seed {seed}: {}", report(&b));
        assert_eq!(b.mon.violations(), 0, "seed {seed}: {}", report(&b));
        assert!(b.lites.iter().all(|l| l.checked > 0 && l.errors.is_empty()));
        let w = b.w.lock().unwrap();
        assert!(w.golden_x.iter().any(|l| l.iter().any(|x| *x != 0)), "seed {seed}: no unknown bits reached the golden lines");
        for (acc, n) in b_x.iter_mut().zip(b.mon.x_beats) {
            *acc += n;
        }
        cached_x += w.xd.iter().flatten().filter(|l| l.iter().any(|x| *x != 0)).count();
        // order independence with unknown data
        let r = xbench(seed, None, 4000, true);
        assert_eq!((b.cycle, b.mon.n_events), (r.cycle, r.mon.n_events), "seed {seed}");
    }
    assert!(b_x.iter().all(|n| *n > 0), "unknown data beats (w, r, cd) {b_x:?}");
    assert!(cached_x > 0, "no caching manager ever held a line with unknown bits");
}

#[test]
fn lost_unknown_bits_are_caught_by_the_data_scoreboard() {
    let (bad, good) = (xbench(3, Some(PinFault::XLost), 3000, false), xbench(3, None, 3000, false));
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains("X-MASK MISMATCH")), "{}", report(&bad));
    for text in ["X-MASK MISMATCH: interconnect: ReadOnce", "X-MASK MISMATCH: lite mgr"] {
        assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", report(&bad));
    }
}

fn dvm_bench(seed: u64, fault: Option<PinFault>, ops: u64) -> AceBench {
    dvm_bench_pct(seed, fault, ops, 20)
}

fn dvm_bench_pct(seed: u64, fault: Option<PinFault>, ops: u64, pct: u32) -> AceBench {
    let mut b = AceBench::new(3, 1, 8, 5, seed, ops, 40, fault).with_dvm(pct);
    b.run(ops * 400 + 50_000);
    b
}

/// DVM (H D13): messages (one or two parts) and Syncs on AR, distributed on AC to every other ACE manager, answered on CR, completed on R; the recipients of a Sync issue
/// DVM Complete on AR and the initiator gets a DVM Complete on AC. Every rule of the family stays quiet and the model keeps its data coherent meanwhile.
#[test]
fn dvm_messages_and_syncs_are_clean_and_used() {
    let (mut msgs, mut syncs) = (0, 0);
    for seed in 0..8u64 {
        let b = dvm_bench(seed, None, 3000);
        assert!(b.all_done(), "seed {seed}: {}", report(&b));
        assert_eq!(b.mon.violations(), 0, "seed {seed}: {}", report(&b));
        let w = b.w.lock().unwrap();
        (msgs, syncs) = (msgs + w.dvm[0], syncs + w.dvm[1]);
        drop(w);
        let mut r = AceBench::new(3, 1, 8, 5, seed, 3000, 40, None).with_dvm(20);
        r.reverse = true;
        r.run(3000 * 400 + 50_000);
        assert_eq!((b.cycle, b.mon.n_events), (r.cycle, r.mon.n_events), "seed {seed}: evaluation order");
    }
    assert!(msgs > 200 && syncs > 30, "DVM messages / Syncs: {msgs} / {syncs}");
}

#[test]
fn dvm_faults_are_caught_each_by_its_rule() {
    for (f, rule) in [
        (PinFault::DvmBadCache, Rule::DvmFields),
        (PinFault::DvmSplitId, Rule::DvmTwoPart),
        (PinFault::DvmBadPayload, Rule::DvmDistribution),
        (PinFault::DvmShortRound, Rule::DvmCollect),
        (PinFault::DvmEarlyComplete, Rule::DvmSyncComplete),
    ] {
        for seed in 0..6u64 {
            let (bad, good) = (dvm_bench_pct(seed, Some(f), 3000, 4), dvm_bench_pct(seed, None, 3000, 4));
            assert_eq!(good.mon.violations(), 0, "{}", report(&good));
            assert!(bad.mon.ck.fired(rule), "{f:?} seed {seed}: {}", report(&bad));
        }
    }
}

fn bar_bench(seed: u64, bar_fault: u8, ops: u64) -> AceBench {
    let mut b = AceBench::new(2, 2, 8, 5, seed, ops, 40, None).with_barriers(25, bar_fault);
    b.run(ops * 400 + 50_000);
    b
}

/// Barrier pairs (H D8): the ACE-Lite managers issue a read barrier on AR and a write barrier on AW with one ID, the interconnect answers each without data or
/// snoops once the earlier transactions of the port are done; BAR-1 .. BAR-3 and RSP-3 / ACK rules stay clean.
#[test]
fn barrier_pairs_are_clean_and_used() {
    let mut n = 0;
    for seed in 0..8u64 {
        let b = bar_bench(seed, 0, 3000);
        assert!(b.all_done(), "seed {seed}: {}", report(&b));
        assert_eq!(b.mon.violations(), 0, "seed {seed}: {}", report(&b));
        n += b.w.lock().unwrap().bars;
    }
    assert!(n > 100, "too few barrier pairs: {n}");
}

#[test]
fn barrier_pair_with_two_domains_is_caught_by_bar2() {
    let (bad, good) = (bar_bench(2, 1, 3000), bar_bench(2, 0, 3000));
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::PairFields), "{}", report(&bad));
}

#[test]
fn barrier_id_of_a_transaction_in_flight_is_caught_by_bar3() {
    let (bad, good) = (bar_bench(3, 2, 3000), bar_bench(3, 0, 3000));
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::IdReuse), "{}", report(&bad));
}

fn xl_bench(seed: u64, fault: Option<PinFault>, ops: u64, reverse: bool) -> AceBench {
    let mut b = AceBench::new(3, 2, 8, 5, seed, ops, 40, fault).with_excl(30);
    b.reverse = reverse;
    b.run(ops * 400 + 50_000);
    b
}

/// Exclusive accesses (H D9): Exclusive Loads (ReadClean / ReadShared with ARLOCK) set the Manager exclusive monitor and register at the PoS exclusive monitor,
/// Exclusive Stores are local (Unique) or CleanUnique with ARLOCK (Shared) that pass with EXOKAY or fail with OKAY; the checker follows the minimum PoS monitor.
#[test]
fn exclusive_sequences_pass_and_fail_cleanly() {
    let (mut pass, mut fail) = (0, 0);
    for seed in 0..8u64 {
        let b = xl_bench(seed, None, 4000, false);
        assert!(b.all_done(), "seed {seed}: {}", report(&b));
        assert_eq!(b.mon.violations(), 0, "seed {seed}: {}", report(&b));
        let w = b.w.lock().unwrap();
        (pass, fail) = (pass + w.excl[0], fail + w.excl[1]);
        let r = xl_bench(seed, None, 4000, true);
        assert_eq!((b.cycle, b.mon.n_events), (r.cycle, r.mon.n_events), "seed {seed}: evaluation order");
    }
    assert!(pass > 50 && fail > 5, "exclusive stores that passed / failed: {pass} / {fail}");
}

#[test]
fn an_unregistered_exclusive_store_is_caught_by_the_pos_monitor_rule() {
    let (bad, good) = (xl_bench(2, Some(PinFault::ExclNoSet), 3000, false), xl_bench(2, None, 3000, false));
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::PosMonitor), "{}", report(&bad));
}

#[test]
fn exokay_without_arlock_is_caught_by_exc1() {
    let (bad, good) = (xl_bench(3, Some(PinFault::ExclOkayNoLock), 3000, false), xl_bench(3, None, 3000, false));
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.mon.ck.fired(Rule::ExokayNeedsLock), "{}", report(&bad));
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

// report-site test (site-level mutation run, tools/mutate/run.sh): the scoreboard's two-dirty-owners line, which the seed above does not reach
#[test]
fn a_missing_snoop_can_end_in_two_dirty_owners() {
    let (bad, good) = faulty(PinFault::MissingSnoop, 8);
    assert_eq!(good.mon.violations(), 0, "{}", report(&good));
    assert!(bad.w.lock().unwrap().errors.iter().any(|e| e.contains("two dirty owners of line")), "{}", report(&bad));
}
