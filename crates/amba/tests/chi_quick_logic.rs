// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A short first screen of the CHI coherent models (`chi_coh_logic.rs` has the long runs): logic tests of the CHI coherent models (`chi_sys.rs`, `chi_nodes.rs`, `chi_link.rs`, `chi_pin.rs`, `chi.rs`) written against the survivors of
//! `tools/mutate/logic.py`.
//!
//! * independent oracles (IHI0050: the checker of every rule, the golden memory and single-writer / multiple-reader scoreboard, the RN-I
//!   read-backs; at the end every request is completed and every credit returned);
//! * pinned digests of every flit and every link control pin of every node, cycle by cycle, and of the event log of the transaction-level
//!   system, over seeded runs (a characterisation of the model, not an independent oracle).
#![allow(clippy::too_many_arguments, dead_code)]

use amba::chi_fabric::{ChiRni, RniCfg};
use amba::chi_link::{LinkIn, LinkOut};
use amba::chi_nodes::*;
use amba::chi_pin::{pack, unpack};
use amba::chi_sys::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("chi_quick_logic.pins").into_iter().collect()
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, v: &dyn std::fmt::Debug) {
        for b in format!("{v:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        // the mutation driver: the first digest that differs ends the process (the remaining tests need not run)
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

/// A checkpoint of the cumulative digest after one configuration of a test: pinned too, so that a run that diverges is judged at once.
fn cp(test: &str, h: &Fnv) {
    thread_local!(static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let n = N.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    pin(&format!("{test}/{n}"), h.0);
}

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
    h: Fnv,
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
    Bench { w, rnfs, rni, hn, sn, mon, cycle: 0, rev, x_at, h: Fnv::new() }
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
        self.h.feed(&(&rn_out, &hn_out, &sn_out));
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

    #[allow(dead_code)]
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
}

fn run_full(mut b: Bench, ops: u64) -> Bench {
    while b.cycle < ops * 4000 + 400_000 && !b.mon.done() {
        b.step();
    }
    b
}

/// A short first screen of the nodes: a few small seeded runs of every feature (direct transfers, Exclusive, atomics, DVM), each pinned at once.
#[test]
fn short_pin_level_runs_pin_every_cycle() {
    let mut h = Fnv::new();
    #[allow(clippy::type_complexity)]
    let combos: &[((u32, u32, u32), (u32, u32, u32))] = &[((0, 0, 0), (0, 0, 0)), ((60, 0, 0), (0, 0, 0)), ((0, 60, 0), (0, 0, 0)), ((0, 0, 60), (0, 0, 0)), ((0, 0, 0), (30, 0, 0)), ((0, 0, 0), (0, 30, 0)), ((0, 0, 0), (0, 0, 30)), ((40, 40, 40), (15, 15, 20))];
    for (i, &(direct, work)) in combos.iter().enumerate() {
        let b = run_full(build_w(1 + i as u64, 0, 100, 0, i % 2 == 1, 0, i == 3, direct, work), 100);
        assert!(b.clean(), "combo {i}: {}", b.report());
        h.feed(&(b.h.0, b.cycle, b.w.stats.ops, b.rni.ops_done));
        cp("quick_pin", &h);
    }
    pin("quick_pin", h.0);
}

#[test]
fn short_system_runs_pin_the_event_log() {
    let mut h = Fnv::new();
    for (i, &(nr, rni, lines, issue, retry)) in [(2usize, true, 2usize, 30u32, 4u32), (3, false, 3, 60, 10), (1, true, 1, 90, 0)].iter().enumerate() {
        let mut cfg = ChiSysCfg::new(nr, rni, lines, 500 + i as u64);
        cfg.issue_pct = issue;
        cfg.retry_pct = retry;
        let mut s = ChiSystem::new(cfg);
        s.trace = true;
        s.run(250, 250 * 600 + 100_000);
        assert!(s.errors.is_empty() && s.ck.violations.is_empty());
        h.feed(&s.log);
        h.feed(&s.stats);
        h.feed(&s.ck.counts);
        cp("quick_sys", &h);
    }
    pin("quick_sys", h.0);
}
