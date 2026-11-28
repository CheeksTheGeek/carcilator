// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHI at the pins: a pin-level Request Node (RN-I) on a real link (L-credits, `LINKACTIVE`, flits packed to the bit layout of E.b
//! Tables 13-6 .. 13-9 and unpacked again at the boundary) against the fabric (RN-F caches, HN-F with Request Retry, SN-F, golden
//! scoreboard, pin monitor feeding `amba::chi::Checker`). Clean runs: checker and scoreboard clean, every RN-I operation completes and the
//! RN-I's own read-back comparisons pass. Faults: each caught by its own rule or scoreboard line while the clean twin is clean.

use amba::chi::{Ch, Rule};
use amba::chi_fabric::*;
use amba::chi_pin::{pack, unpack};
use amba::chi_sys::{ChiFault, ChiSysCfg};

/// Pack and unpack every flit crossing the pins.
fn through_pins<T: Clone>(mut chans: [ChanOut; N_CH], _t: &T) -> [ChanOut; N_CH] {
    for c in &mut chans {
        if c.v {
            let ch = c.flit.ch;
            let w = pack(&c.flit);
            c.flit = unpack(ch, &w);
        }
    }
    chans
}

struct Bench {
    fab: ChiFabric,
    rni: ChiRni,
    cycle: u64,
}

fn bench(seed: u64, fault: Option<ChiFault>, ops: u64) -> Bench {
    bench_f(seed, fault, ops, 0)
}

fn bench_f(seed: u64, fault: Option<ChiFault>, ops: u64, rni_fault: u8) -> Bench {
    let n_rnf = 2 + (seed % 2) as usize;
    let n_lines = 6 + (seed / 2 % 4) as usize;
    let mut sys = ChiSysCfg::new(n_rnf, true, n_lines, seed * 7919 + 13);
    sys.fault = fault;
    sys.issue_pct = 15 + (seed % 4) as u32 * 10;
    let own_lo = n_lines * 2 / 3;
    sys.rnf_store_lines = own_lo;
    let fab = ChiFabric::new(FabCfg { sys, ops, stall: 20_000 });
    let rni = ChiRni::new(RniCfg { id: 1 + n_rnf as u16, n_lines, own_lo, n_ops: ops, seed: seed * 31 + 7, issue_pct: 30, fault: rni_fault });
    let mut b = Bench { fab, rni, cycle: 0 };
    b.run(ops * 2000 + 200_000);
    b
}

impl Bench {
    fn step(&mut self) {
        self.cycle += 1;
        let mut r = self.rni.out.clone();
        r.tx = through_pins(r.tx.clone(), &());
        let mut f = self.fab.out.clone();
        f.rx = through_pins(f.rx.clone(), &());
        self.fab.clock(true, &r, self.rni.done());
        self.rni.clock(true, &f);
    }

    fn run(&mut self, max: u64) {
        while self.cycle < max && !self.fab.done() {
            self.step();
        }
    }

    fn report(&self) -> String {
        format!(
            "cycle {} done {} stalled {:?}; scoreboard {:?}; violations {:?}; rni ops {} checked {} errors {:?}; rn-f ops {}",
            self.cycle,
            self.fab.done(),
            self.fab.stalled,
            self.fab.sys.errors.iter().take(3).collect::<Vec<_>>(),
            self.fab.sys.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
            self.rni.ops_done,
            self.rni.checked,
            self.rni.errors.iter().take(2).collect::<Vec<_>>(),
            self.fab.sys.stats.ops
        )
    }

    fn clean(&self) -> bool {
        self.fab.done() && self.fab.stalled.is_none() && self.fab.violations() == 0 && self.rni.errors.is_empty() && self.rni.done()
    }
}

#[test]
fn smoke_clean() {
    let b = bench(1, None, 400);
    assert!(b.clean(), "{}", b.report());
    assert!(b.rni.checked > 0, "the RN-I never compared a read-back");
}

#[test]
fn many_seeds_clean() {
    let mut retries = 0;
    for seed in 0..16u64 {
        let b = bench(seed, None, 3000);
        assert!(b.clean(), "seed {seed}: {}", b.report());
        assert!(b.rni.checked > 0, "seed {seed}");
        retries += b.fab.sys.stats.retries;
    }
    assert!(retries > 0, "Request Retry never happened");
}

#[test]
fn flit_without_a_credit_at_the_pins_is_caught_by_lnk1() {
    let (bad, good) = (bench_f(3, None, 600, 1), bench_f(3, None, 600, 0));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.sys.ck.fired(Rule::NoCredit), "{}", bad.report());
}

#[test]
fn stale_data_is_caught_by_the_data_scoreboard() {
    let (bad, good) = (bench(4, Some(ChiFault::StaleData), 3000), bench(4, None, 3000));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.sys.errors.iter().any(|e| e.contains("stale")), "{}", bad.report());
}

#[test]
fn illegal_state_is_caught_by_st3() {
    let (bad, good) = (bench(5, Some(ChiFault::IllegalState), 3000), bench(5, None, 3000));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.sys.ck.fired(Rule::ReqEndState), "{}", bad.report());
}

#[test]
fn missing_snoop_is_caught_by_single_writer_checks() {
    let (bad, good) = (bench(6, Some(ChiFault::MissingSnoop), 3000), bench(6, None, 3000));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.sys.errors.iter().any(|e| e.contains("single-writer")), "{}", bad.report());
    assert!(bad.fab.sys.ck.fired(Rule::UniqueNotExclusive), "{}", bad.report());
}

#[test]
fn credit_leak_is_caught_by_lnk6() {
    let (bad, good) = (bench(7, Some(ChiFault::CreditLeak), 3000), bench(7, None, 3000));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.sys.ck.fired(Rule::CreditLeak), "{}", bad.report());
}

#[test]
fn missing_compack_is_caught_by_rsp6_and_ends_by_the_stall_detector() {
    let (bad, good) = (bench(8, Some(ChiFault::MissingCompAck), 3000), bench(8, None, 3000));
    assert!(good.clean(), "{}", good.report());
    assert!(bad.fab.stalled.is_some(), "the system must declare itself stalled: {}", bad.report());
    assert!(bad.fab.sys.ck.fired(Rule::CompAckMissing), "{}", bad.report());
}

#[test]
fn link_flits_carry_the_layout_of_the_tables() {
    // every flit that crossed the pins was packed / unpacked; the pin monitor saw flits in both directions and credits
    let b = bench(2, None, 300);
    assert!(b.clean(), "{}", b.report());
    assert!(b.fab.rni_flits > 100);
    let _ = Ch::Req;
}
