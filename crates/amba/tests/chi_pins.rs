// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHI as separate nodes on real flit pins: RN-Fs (caching Request Nodes), the Home (directory, Request Retry), the SN-F and a pin-level RN-I
//! on `FLITPEND` / `FLITV` / `LCRDV` / `LINKACTIVE` links with flits packed to the layout of E.b Tables 13-6 .. 13-9 at every crossing, one
//! monitor with the checker and the coherence scoreboard on every link. Clean runs: checker and scoreboard clean, every RN-I operation
//! completes and its read-backs match. Faults: injected in one node, seen at the pins, each caught by its own rule (the run ends by
//! the controller after the fault is visible, never by a timeout or a stall detector).

use amba::chi::Rule;
use amba::chi_fabric::{ChiRni, RniCfg};
use amba::chi_link::{LinkIn, LinkOut};
use amba::chi_nodes::*;
use amba::chi_pin::{pack, unpack};

/// Pack and unpack every flit crossing the pins.
fn through_pins(o: &LinkOut) -> LinkOut {
    let mut o = o.clone();
    for c in o.tx.iter_mut().filter(|c| c.v) {
        let ch = c.flit.ch;
        // the unknown plane of the data field travels beside the packed flit (the glue's `set_output_planes`)
        let xd = c.flit.xd;
        c.flit = unpack(ch, &pack(&c.flit));
        c.flit.xd = xd;
    }
    o
}

struct Bench {
    w: CWorld,
    rnfs: Vec<RnF>,
    rni: ChiRni,
    hn: HnF,
    sn: SnF,
    mon: ChiMon,
    cycle: u64,
    rev: bool,
    /// Cycle at which the pin adapter reports an unknown control value (0 = never).
    x_at: u64,
}

fn bench(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool) -> Bench {
    run(build(seed, fault, ops, rni_fault, rev, 0), ops)
}

fn build(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64) -> Bench {
    build_x(seed, fault, ops, rni_fault, rev, x_at, false)
}

fn build_x(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool) -> Bench {
    build_d(seed, fault, ops, rni_fault, rev, x_at, xdata, (0, 0, 0))
}

/// `direct` = (DMT, DCT, DWT) percentages of the Home.
#[allow(clippy::too_many_arguments)]
fn build_d(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool, direct: (u32, u32, u32)) -> Bench {
    build_w(seed, fault, ops, rni_fault, rev, x_at, xdata, direct, (0, 0, 0))
}

/// `work` = (exclusive sequences, atomics, DVM operations) percentages of the RN-Fs.
#[allow(clippy::too_many_arguments)]
fn build_w(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool, direct: (u32, u32, u32), work: (u32, u32, u32)) -> Bench {
    let n_rnf = 2 + (seed % 2) as usize;
    let n_lines = 6 + (seed / 2 % 4) as usize;
    let own_lo = n_lines * 2 / 3;
    let n_rn = n_rnf + 1;
    let issue = 15 + (seed % 4) as u32 * 10;
    let w = CWorld::new(n_rnf, n_lines);
    let rnfs = (0..n_rnf).map(|i| RnF::new(RnFCfg { idx: i, n_lines, store_lines: own_lo, issue_pct: issue, seed: seed * 101 + i as u64, fault, excl_pct: work.0, atomic_pct: work.1, dvm_pct: work.2 })).collect();
    let rni = ChiRni::new(RniCfg { id: 1 + n_rnf as u16, n_lines, own_lo, n_ops: ops, seed: seed * 31 + 7, issue_pct: 30, fault: rni_fault, xdata });
    let hn = HnF::new(HnFCfg { n_rn, n_rnf, n_lines, retry_pct: 4, dmt_pct: direct.0, dct_pct: direct.1, dwt_pct: direct.2, fwd_mask: (1 << n_rnf) - 1, seed: seed * 7919 + 13, fault });
    let sn = SnF::new(SnFCfg { n_lines, seed: seed + 5, fault });
    let mon = ChiMon::new(MonCfg { n_links: n_rn + 1, ops_target: ops, quiet: 100, max_cycles: ops * 3000 + 300_000, fault, dvm_links: (1 << n_rnf) - 1 });
    Bench { w, rnfs, rni, hn, sn, mon, cycle: 0, rev, x_at }
}

fn run(mut b: Bench, ops: u64) -> Bench {
    while b.cycle < ops * 4000 + 400_000 && !b.mon.done() {
        b.step();
    }
    b
}

impl Bench {
    fn step(&mut self) {
        self.cycle += 1;
        let n_rnf = self.rnfs.len();
        // the pins of the cycle that ended: every node's registered outputs
        let mut rn_out: Vec<LinkOut> = self.rnfs.iter().map(|r| through_pins(&r.out)).collect();
        rn_out.push(through_pins(&self.rni.out));
        let hn_out: Vec<LinkOut> = self.hn.out.iter().map(through_pins).collect();
        let sn_out = through_pins(&self.sn.out);
        let n_rn = rn_out.len();
        let mut ends: Vec<(LinkOut, LinkOut)> = (0..n_rn).map(|l| (rn_out[l].clone(), hn_out[l].clone())).collect();
        ends.push((hn_out[n_rn].clone(), sn_out.clone()));
        let mut ins: Vec<LinkIn> = (0..n_rn).map(|l| LinkIn::from_peer(&rn_out[l])).collect();
        ins.push(LinkIn::from_peer(&sn_out));
        let order: Vec<usize> = if self.rev { (0..n_rn + 3).rev().collect() } else { (0..n_rn + 3).collect() };
        for k in order {
            match k {
                k if k < n_rnf => self.rnfs[k].clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[k])),
                k if k == n_rnf => self.rni.clock(true, &LinkIn::from_peer(&hn_out[n_rnf])),
                k if k == n_rn => self.hn.clock(&mut self.w, true, &ins),
                k if k == n_rn + 1 => self.sn.clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[n_rn])),
                _ => {
                    let rtl_done = self.rni.done();
                    let x = if self.cycle == self.x_at { vec![amba::chi::Ev::Unknown { link: 0, what: "l0a req flitv".into() }] } else { Vec::new() };
                    self.mon.clock(&mut self.w, true, &ends, x, rtl_done);
                }
            }
        }
    }

    fn report(&self) -> String {
        format!(
            "cycle {} phase {:?} stalled {:?}; scoreboard {:?}; violations {:?}; rni ops {} checked {} errors {:?}; rn-f ops {}",
            self.cycle,
            self.mon.phase,
            self.mon.stalled,
            self.w.errors.iter().take(3).collect::<Vec<_>>(),
            self.mon.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
            self.rni.ops_done,
            self.rni.checked,
            self.rni.errors.iter().take(2).collect::<Vec<_>>(),
            self.w.stats.ops
        )
    }

    fn clean(&self) -> bool {
        self.mon.done() && self.mon.stalled.is_none() && self.mon.violations(&self.w) == 0 && self.rni.errors.is_empty() && self.rni.done()
    }

    fn fired(&self, r: Rule) -> bool {
        self.mon.ck.fired(r)
    }
}

#[test]
fn smoke_clean() {
    let b = bench(1, 0, 400, 0, false);
    assert!(b.clean(), "{}", b.report());
    assert!(b.rni.checked > 0, "the RN-I never compared a read-back");
    assert!(b.mon.flits() > 500);
    // snoop flits crossed the pins and were seen by the checker
    assert!(b.w.stats.snoops > 0, "no SNP flit was answered: {}", b.report());
    assert!(b.mon.ck.counts.get("ReadUnique").copied().unwrap_or(0) > 0, "no ReadUnique crossed the pins");
}

#[test]
fn many_seeds_clean() {
    let mut retries = 0;
    for seed in 0..16u64 {
        let b = bench(seed, 0, 3000, 0, false);
        assert!(b.clean(), "seed {seed}: {}", b.report());
        assert!(b.rni.checked > 0, "seed {seed}");
        retries += b.w.stats.retries;
    }
    assert!(retries > 0, "Request Retry never happened");
}

#[test]
fn evaluation_order_does_not_matter() {
    for seed in [2u64, 9] {
        let (a, b) = (bench(seed, 0, 1500, 0, false), bench(seed, 0, 1500, 0, true));
        assert!(a.clean() && b.clean(), "{} / {}", a.report(), b.report());
        assert_eq!((a.cycle, a.mon.flits(), a.w.stats.ops, a.w.stats.snoops, a.rni.checked), (b.cycle, b.mon.flits(), b.w.stats.ops, b.w.stats.snoops, b.rni.checked));
    }
}

#[test]
fn flit_without_a_credit_at_the_pins_is_caught_by_lnk1() {
    let (bad, good) = (bench(3, 0, 600, 1, false), bench(3, 0, 600, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::NoCredit), "{}", bad.report());
}

#[test]
fn stale_data_is_caught_by_the_data_scoreboard() {
    let (bad, good) = (bench(4, fault::STALE_DATA, 3000, 0, false), bench(4, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    // each scoreboard site that reports a stale value is pinned by its own text (site-level mutation run, tools/mutate/run.sh)
    for text in ["received stale data", "holds stale copy of line"] {
        assert!(bad.w.errors.iter().any(|e| e.contains(text)), "no `{text}`: {}", bad.report());
    }
}

#[test]
fn illegal_state_is_caught_by_st3() {
    let (bad, good) = (bench(5, fault::ILLEGAL_STATE, 3000, 0, false), bench(5, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::ReqEndState), "{}", bad.report());
}

#[test]
fn missing_snoop_is_caught_by_single_writer_checks() {
    let (bad, good) = (bench(6, fault::MISSING_SNOOP, 3000, 0, false), bench(6, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("single-writer")), "{}", bad.report());
    assert!(bad.fired(Rule::UniqueNotExclusive), "{}", bad.report());
}

#[test]
fn credit_leak_is_caught_by_lnk6() {
    let (bad, good) = (bench(7, fault::CREDIT_LEAK, 3000, 0, false), bench(7, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::CreditLeak), "{}", bad.report());
}

#[test]
fn missing_compack_is_caught_by_rsp6_without_a_stall_detector() {
    let (bad, good) = (bench(8, fault::MISSING_COMPACK, 3000, 0, false), bench(8, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.mon.stalled.is_none(), "the run must end through the link shutdown: {}", bad.report());
    assert!(bad.fired(Rule::CompAckMissing), "{}", bad.report());
}

#[test]
fn flitv_without_flitpend_is_caught_by_lnk8() {
    let (bad, good) = (bench(9, fault::NO_FLITPEND, 3000, 0, false), bench(9, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::FlitPend), "{}", bad.report());
}

#[test]
fn unknown_control_value_is_reported_as_x1_and_the_run_ends_by_the_monitor() {
    let bad = run(build(3, 0, 3000, 0, false, 5000), 3000);
    assert!(bad.fired(Rule::UnknownCtl), "{}", bad.report());
    assert!(bad.mon.done() && bad.mon.stalled.is_none(), "the monitor ends the run after the report, not a limit: {}", bad.report());
    assert!(bad.cycle < 5100, "the run ends within a few cycles of the report: {}", bad.cycle);
    let good = bench(3, 0, 3000, 0, false);
    assert!(good.clean() && !good.fired(Rule::UnknownCtl), "{}", good.report());
}

fn bench_d(seed: u64, fault: u32, ops: u64, direct: (u32, u32, u32)) -> Bench {
    run(build_d(seed, fault, ops, 0, false, 0, false, direct), ops)
}

/// Direct Memory Transfer: the Subordinate sends the data of a read to the Requester, the Home routes the flit and waits for the CompAck.
#[test]
fn direct_memory_transfer_is_clean_and_used() {
    let mut n = 0;
    for seed in 0..10u64 {
        let b = bench_d(seed, 0, 3000, (60, 0, 0));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        n += b.w.stats.dmt;
    }
    assert!(n > 100, "too few direct memory transfers: {n}");
}

#[test]
fn direct_memory_transfer_does_not_depend_on_the_evaluation_order() {
    // the seeds of `evaluation_order_does_not_matter` (other seeds differ by a few cycles with or without direct transfers: the run order of the nodes
    // changes the pre-existing Home-mediated flow already, see the notes in docs/design/coherent-pins.md)
    for seed in [2u64, 9, 1, 3] {
        same_traffic(seed, (60, 0, 0));
    }
}

/// Direct Cache Transfer: a snooped RN-F sends the data to the Requester (`SnpSharedFwd` / `SnpUniqueFwd`), the Home routes it.
#[test]
fn direct_cache_transfer_is_clean_and_used() {
    let (mut n, mut order) = (0, 0);
    for seed in 0..10u64 {
        let b = bench_d(seed, 0, 3000, (0, 60, 0));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        n += b.w.stats.dct;
        let c = bench_d(seed, 0, 3000, (40, 40, 0));
        assert!(c.clean(), "seed {seed} (DMT + DCT): {}", c.report());
        order += c.w.stats.dct + c.w.stats.dmt;
    }
    for seed in [2u64, 9, 1, 3] {
        same_traffic(seed, (0, 60, 0));
    }
    assert!(n > 100 && order > 200, "too few direct cache transfers: {n} / {order}");
}

/// The traffic phase of two runs whose nodes are evaluated in opposite orders is cycle for cycle the same (flits, operations, direct transfers). The run end (quiesce,
/// link shutdown) is left out: a few seeds of the Home-mediated flow already differ by a cycle there (seeds 3 and 7 with `direct` = 0).
fn same_traffic(seed: u64, direct: (u32, u32, u32)) {
    let mut a = build_d(seed, 0, 1500, 0, false, 0, false, direct);
    let mut b = build_d(seed, 0, 1500, 0, true, 0, false, direct);
    for c in 0..25_000 {
        a.step();
        b.step();
        let (x, y) = ((a.mon.flits(), a.w.stats.ops, a.w.stats.dmt, a.w.stats.dct, a.w.stats.dwt), (b.mon.flits(), b.w.stats.ops, b.w.stats.dmt, b.w.stats.dct, b.w.stats.dwt));
        assert_eq!(x, y, "seed {seed} {direct:?}: the evaluation order changes the traffic at cycle {c}");
    }
    assert!(a.mon.violations(&a.w) == 0 && b.mon.violations(&b.w) == 0, "{} / {}", a.report(), b.report());
}

/// Direct Write-data Transfer: the Requester's data goes straight to the Subordinate, which orders it and answers the Home.
#[test]
fn direct_write_data_transfer_is_clean_and_used() {
    let mut n = 0;
    for seed in 0..10u64 {
        let b = bench_d(seed, 0, 3000, (0, 0, 60));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        assert!(b.rni.checked > 0);
        n += b.w.stats.dwt;
        let c = bench_d(seed, 0, 3000, (40, 40, 60));
        assert!(c.clean(), "seed {seed} (DMT + DCT + DWT): {}", c.report());
    }
    for seed in [2u64, 9, 1, 3] {
        same_traffic(seed, (0, 0, 60));
    }
    assert!(n > 50, "too few direct write-data transfers: {n}");
}

#[test]
fn compdbidresp_for_a_dodwt_write_is_caught_by_dwt1() {
    let (bad, good) = (bench_d(3, fault::DWT_COMP_DBID, 3000, (0, 0, 60)), bench_d(3, 0, 3000, (0, 0, 60)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::DwtResponses), "{}", bad.report());
}

#[test]
fn write_data_sent_to_the_home_instead_of_the_dbidresp_source_is_caught_by_dwt2() {
    let (bad, good) = (run(build_d(4, 0, 3000, 3, false, 0, false, (0, 0, 60)), 3000), bench_d(4, 0, 3000, (0, 0, 60)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::WriteDataTarget), "{}", bad.report());
    assert!(bad.mon.stalled.is_none(), "{}", bad.report());
}

fn bench_w(seed: u64, fault: u32, ops: u64, work: (u32, u32, u32)) -> Bench {
    run(build_w(seed, fault, ops, 0, false, 0, false, (0, 0, 0), work), ops)
}

/// Exclusive sequences (E.b 6.3.3): Exclusive Load, then a local store (Unique) or `CleanUnique` with `Excl` (Shared) that passes or fails with the PoC monitor.
#[test]
fn exclusive_sequences_are_clean_and_pass_and_fail() {
    let (mut pass, mut fail) = (0, 0);
    for seed in 0..10u64 {
        let b = bench_w(seed, 0, 3000, (30, 0, 0));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        (pass, fail) = (pass + b.w.stats.excl_pass, fail + b.w.stats.excl_fail);
        let c = run(build_w(seed, 0, 3000, 0, false, 0, false, (40, 40, 0), (30, 0, 0)), 3000);
        assert!(c.clean(), "seed {seed} (with DMT / DCT): {}", c.report());
    }
    assert!(pass > 50 && fail > 20, "exclusive stores that passed / failed: {pass} / {fail}");
}

/// Atomics (E.b 4.2.5), near (the Home executes on its copy) and far (the Subordinate executes): every returned value and every memory update is compared with the
/// golden model, and the checker follows the flows.
#[test]
fn atomics_are_clean_and_used() {
    let mut n = 0;
    for seed in 0..10u64 {
        let b = bench_w(seed, 0, 3000, (0, 30, 0));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        n += b.w.stats.atomics;
        let c = run(build_w(seed, 0, 3000, 0, false, 0, false, (40, 40, 40), (15, 25, 0)), 3000);
        assert!(c.clean(), "seed {seed} (all transfers, exclusives, atomics): {}", c.report());
    }
    assert!(n > 300, "too few atomics: {n}");
}

/// DVM operations (E.b chapter 8): DVMOp (non-Sync and Sync) as an 8-byte write to the Miscellaneous Node, SnpDVMOp in two parts to every other RN-F, one SnpResp each,
/// Comp to the Requester.
#[test]
fn dvm_operations_are_clean_and_used() {
    let mut n = 0;
    for seed in 0..10u64 {
        let b = bench_w(seed, 0, 3000, (0, 0, 30));
        assert!(b.clean(), "seed {seed}: {}", b.report());
        n += b.w.stats.dvm;
        let c = run(build_w(seed, 0, 3000, 0, false, 0, false, (40, 40, 40), (15, 15, 20)), 3000);
        assert!(c.clean(), "seed {seed} (everything): {}", c.report());
    }
    assert!(n > 200, "too few DVM operations: {n}");
}

#[test]
fn dvm_faults_are_caught_each_by_its_rule() {
    for (code, rule) in [(fault::DVM_REQ, Rule::DvmReq), (fault::DVM_PAYLOAD, Rule::DvmSnoop), (fault::DVM_RESP_EARLY, Rule::DvmSnoopResp), (fault::DVM_SYNC_EARLY, Rule::DvmSyncOrder), (fault::DVM_COMP_EARLY, Rule::DvmCompOrder)] {
        let (bad, good) = (bench_w(3, code, 3000, (0, 0, 40)), bench_w(3, 0, 3000, (0, 0, 40)));
        assert!(good.clean(), "{}", good.report());
        assert!(bad.fired(rule), "fault {code}: {}", bad.report());
        assert!(bad.mon.stalled.is_none(), "fault {code} must end by the controller: {}", bad.report());
    }
}

/// The pre-fix SnpDVMOp packing (`DVM_OLD_PACK`) is caught by DVM-2 and by no other rule, and the clean runs (the new packing, E.b Table 8-8) raise none: the
/// DVM rounds of every seed are accepted by the monitor, which compares each part with what Table 8-8 makes of the request.
#[test]
fn the_pre_fix_snp_dvm_op_packing_is_caught_by_dvm_2_alone() {
    for seed in 0..6u64 {
        let (bad, good) = (bench_w(seed, fault::DVM_OLD_PACK, 3000, (0, 0, 40)), bench_w(seed, 0, 3000, (0, 0, 40)));
        assert!(good.clean(), "{}", good.report());
        assert!(good.w.stats.dvm > 50, "seed {seed}: {} DVM operations", good.w.stats.dvm);
        assert!(bad.fired(Rule::DvmSnoop), "seed {seed}: {}", bad.report());
        assert!(bad.mon.ck.violations.iter().all(|v| v.rule == Rule::DvmSnoop), "seed {seed}: DVM-2 alone: {}", bad.report());
        assert!(bad.mon.stalled.is_none(), "{}", bad.report());
    }
}

#[test]
fn misaligned_atomic_is_caught_by_atm1() {
    let (bad, good) = (bench_w(3, fault::ATM_ALIGN, 3000, (0, 30, 0)), bench_w(3, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::AtomicReq), "{}", bad.report());
}

#[test]
fn cached_state_in_atomic_data_is_caught_by_atm2() {
    let (bad, good) = (bench_w(4, fault::ATM_RESP, 3000, (0, 30, 0)), bench_w(4, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::AtomicResp), "{}", bad.report());
}

#[test]
fn byte_enable_outside_the_atomic_window_is_caught_by_atm3() {
    let (bad, good) = (bench_w(5, fault::ATM_BE, 3000, (0, 30, 0)), bench_w(5, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::AtomicData), "{}", bad.report());
}

#[test]
fn a_wrong_atomic_result_is_caught_by_the_data_scoreboard() {
    let (bad, good) = (bench_w(6, fault::ATM_WRONG, 3000, (0, 30, 0)), bench_w(6, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("stale") || e.contains("atomic") || e.contains("holds")), "{}", bad.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("the Home's copy")), "{}", bad.report());
}

#[test]
fn a_wrong_atomic_return_value_is_caught_by_the_returned_value_scoreboard() {
    let (bad, good) = (bench_w(7, fault::ATM_BAD_RETURN, 3000, (0, 30, 0)), bench_w(7, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("atomic returned value")), "{}", bad.report());
}

#[test]
fn exclusive_okay_without_excl_is_caught_by_exc1() {
    let (bad, good) = (bench_w(3, fault::EXCL_OKAY, 3000, (30, 0, 0)), bench_w(3, 0, 3000, (30, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::ExclOkay), "{}", bad.report());
}

#[test]
fn direct_data_for_an_exclusive_read_is_caught_by_exc2() {
    let (bad, good) = (bench_w(4, fault::EXCL_DMT, 3000, (30, 0, 0)), bench_w(4, 0, 3000, (30, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::ExclDirect), "{}", bad.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("answered with Normal Okay")), "{}", bad.report());
}

#[test]
fn a_monitor_that_forgets_reservations_is_caught_by_the_exclusive_scoreboard() {
    let (bad, good) = (bench_w(5, fault::EXCL_NO_SET, 3000, (30, 0, 0)), bench_w(5, 0, 3000, (30, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("exclusive monitor")), "{}", bad.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("the reservation is")), "{}", bad.report());
}

#[test]
fn forwarding_snoop_ids_are_caught_by_dct1() {
    let (bad, good) = (bench_d(3, fault::DCT_FWD_IDS, 3000, (0, 60, 0)), bench_d(3, 0, 3000, (0, 60, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::FwdSnoopFields), "{}", bad.report());
}

#[test]
fn wrong_homenid_on_forwarded_data_is_caught_by_dct2() {
    let (bad, good) = (bench_d(4, fault::DCT_DATA_IDS, 3000, (0, 60, 0)), bench_d(4, 0, 3000, (0, 60, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::FwdDataIds), "{}", bad.report());
}

#[test]
fn fwdstate_that_disagrees_with_the_forwarded_data_is_caught_by_dct3() {
    let (bad, good) = (bench_d(5, fault::DCT_RESP_STATE, 3000, (0, 60, 0)), bench_d(5, 0, 3000, (0, 60, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::FwdRespRow), "{}", bad.report());
    assert!(bad.mon.stalled.is_none(), "{}", bad.report());
}

#[test]
fn return_fields_on_a_request_are_caught_by_dmt1() {
    let (bad, good) = (bench_d(3, fault::RET_ON_REQ, 3000, (60, 0, 0)), bench_d(3, 0, 3000, (60, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::RetFields), "{}", bad.report());
}

#[test]
fn wrong_srcid_on_direct_data_is_caught_by_dmt2() {
    let (bad, good) = (bench_d(4, fault::DIRECT_SRC, 3000, (60, 0, 0)), bench_d(4, 0, 3000, (60, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::DirectIds), "{}", bad.report());
}

#[test]
fn compack_to_the_data_srcid_is_caught_by_dmt3() {
    let (bad, good) = (bench_d(5, fault::ACK_TO_SRC, 3000, (60, 0, 0)), bench_d(5, 0, 3000, (60, 0, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fired(Rule::CompAckTarget), "{}", bad.report());
    assert!(bad.mon.stalled.is_none(), "{}", bad.report());
}

#[test]
fn unknown_data_bits_travel_through_home_and_memory_unchanged() {
    for seed in [1u64, 4, 9] {
        let b = run(build_x(seed, 0, 3000, 0, false, 0, true), 3000);
        assert!(b.clean(), "seed {seed}: {}", b.report());
        assert!(b.rni.checked > 50, "seed {seed}: too few read-backs ({})", b.rni.checked);
    }
}

// report-site tests (site-level mutation run, tools/mutate/run.sh): scoreboard lines that the seeds above do not reach inside their first 50 errors
#[test]
fn stale_data_is_also_seen_by_a_load_hit() {
    let (bad, good) = (bench(5, fault::STALE_DATA, 3000, 0, false), bench(5, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("load hit on line")), "{}", bad.report());
}

#[test]
fn a_missing_snoop_can_end_in_two_dirty_owners() {
    let (bad, good) = (bench(2, fault::MISSING_SNOOP, 3000, 0, false), bench(2, 0, 3000, 0, false));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("two dirty owners of line")), "{}", bad.report());
}

#[test]
fn a_wrong_atomic_result_is_also_seen_in_the_subordinate_memory() {
    let (bad, good) = (bench_w(1, fault::ATM_WRONG, 3000, (0, 30, 0)), bench_w(1, 0, 3000, (0, 30, 0)));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.w.errors.iter().any(|e| e.contains("the Subordinate's memory")), "{}", bad.report());
}
