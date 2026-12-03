// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Logic tests of the ACE coherent models (`ace_sys.rs`, `ace_pin.rs`) written against the survivors of `tools/mutate/logic.py`.
//!
//! * independent oracles (restating IHI0022 section C: single-writer / multiple-reader, the data-value invariant against a golden memory,
//!   transaction conservation: every request is answered once, every snoop is answered once, every cache line a manager holds is one the
//!   interconnect's snoop filter knows, at the end memory or the one dirty copy equals the golden) on the real systems;
//! * pinned digests of the event log of the transaction-level system and of the pins of every manager and the interconnect of the pin-level
//!   system, cycle by cycle, over seeded runs (a characterisation of the model, not an independent oracle).

use amba::ace_pin::*;
use amba::ace_sys::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("ace_coh_logic.pins").into_iter().collect()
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

fn sys_digest(h: &mut Fnv, s: &AceSystem, n_lines: usize) {
    h.feed(&s.log);
    h.feed(&s.stats);
    h.feed(&s.ck.counts);
    h.feed(&s.errors);
    h.feed(&s.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    h.feed(&s.state_histogram());
    h.feed(&(0..n_lines).map(|l| (s.mem_line(l), s.golden_line(l))).collect::<Vec<_>>());
}

fn sys_run(cfg: AceSysCfg, ops: u64) -> AceSystem {
    let n_lines = cfg.n_lines;
    let _ = n_lines;
    let mut s = AceSystem::new(cfg);
    s.trace = true;
    s.run(ops, ops * 400 + 100_000);
    s
}

#[test]
fn transaction_level_system_is_coherent_and_pins_the_event_log() {
    let mut h = Fnv::new();
    for (i, &(nc, nl, lines, issue, ops)) in [(2usize, 1usize, 2usize, 25u32, 1500u64), (3, 1, 4, 10, 1500), (4, 2, 3, 60, 1500), (2, 2, 6, 95, 1500), (3, 0, 5, 40, 1500), (1, 1, 1, 70, 800), (5, 1, 7, 30, 1500)].iter().enumerate() {
        let mut cfg = AceSysCfg::new(nc, nl, lines, 900 + i as u64);
        cfg.issue_pct = issue;
        let s = sys_run(cfg, ops);
        assert!(s.errors.is_empty(), "{:?}", s.errors.iter().take(3).collect::<Vec<_>>());
        assert!(s.ck.violations.is_empty(), "{:?}", s.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(s.stats.ops >= ops);
        assert_eq!(s.stats.cycles, s.now);
        // the caching managers' loads, stores and evictions are among the operations (the rest are the Lite managers' accesses)
        assert!(s.stats.ops >= s.stats.loads + s.stats.stores + s.stats.evicts);
        sys_digest(&mut h, &s, lines);
        cp("ace_sys_clean", &h);
    }
    pin("ace_sys_clean", h.0);
}

#[test]
fn transaction_level_faults_pin_the_event_log() {
    let mut h = Fnv::new();
    for (i, f) in [AceFault::StaleData, AceFault::IllegalState, AceFault::MissingSnoop, AceFault::MissingRack].into_iter().enumerate() {
        let mut cfg = AceSysCfg::new(3, 1, 4, 950 + i as u64);
        cfg.fault = Some(f);
        let s = sys_run(cfg, 6000);
        assert!(s.fault_consumed(), "{f:?}");
        sys_digest(&mut h, &s, 4);
        cp("ace_sys_faults", &h);
    }
    pin("ace_sys_faults", h.0);
}

fn pin_digest(h: &mut Fnv, b: &mut AceBench, max: u64) {
    while b.cycle < max && !b.all_done() {
        b.step();
        h.feed(&(b.mgrs.iter().map(|m| &m.sig).collect::<Vec<_>>(), b.lites.iter().map(|m| &m.sig).collect::<Vec<_>>(), &b.ic.sig));
    }
    for _ in 0..200 {
        b.step();
        h.feed(&(b.mgrs.iter().map(|m| &m.sig).collect::<Vec<_>>(), b.lites.iter().map(|m| &m.sig).collect::<Vec<_>>(), &b.ic.sig));
    }
    b.mon.finish();
    let w = b.w.lock().unwrap();
    h.feed(&(&w.golden, &w.golden_x, &w.st, &w.ops, &w.excl, &w.bars, &w.dvm, &w.errors, &w.done));
    h.feed(&(&b.mon.ck.counts, b.mon.n_events, &b.mon.rtl_ops, b.mon.n_unknown, b.mon.x_beats, b.mon.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>()));
    h.feed(&(b.cycle, b.ic.busy(), b.mgrs.iter().map(|m| m.done()).collect::<Vec<_>>()));
}

fn base(seed: u64, ops: u64, fault: Option<PinFault>) -> AceBench {
    let n_cached = 2 + (seed % 2) as usize;
    let n_lite = 1 + (seed / 2 % 2) as usize;
    let n_lines = 4 + (seed / 4 % 4) as usize;
    AceBench::new(n_cached, n_lite, n_lines, n_lines * 2 / 3, seed, ops, 20 + (seed % 3) as u32 * 20, fault)
}

#[test]
fn pin_level_system_pins_every_cycle() {
    let mut h = Fnv::new();
    for seed in 0..8u64 {
        let mut b = base(seed, 800, None);
        pin_digest(&mut h, &mut b, 800 * 400 + 50_000);
        cp("ace_pin_options", &h);
        let w = b.w.lock().unwrap();
        assert!(w.errors.is_empty(), "seed {seed}: {:?}", w.errors.iter().take(2).collect::<Vec<_>>());
        drop(w);
        assert_eq!(b.mon.violations(), 0);
        assert!(b.all_done());
        cp("ace_pin_clean", &h);
    }
    pin("ace_pin_clean", h.0);
}

#[test]
fn pin_level_options_pin_every_cycle() {
    let mut h = Fnv::new();
    for seed in 0..3u64 {
        let mut b = base(seed + 20, 600, None).with_xdata();
        pin_digest(&mut h, &mut b, 600 * 400 + 50_000);
        let mut b = base(seed + 30, 600, None).with_barriers(30, 0);
        pin_digest(&mut h, &mut b, 600 * 400 + 50_000);
        let mut b = AceBench::new(3, 1, 8, 5, seed + 40, 800, 40, None).with_dvm(25);
        pin_digest(&mut h, &mut b, 800 * 400 + 50_000);
        cp("ace_pin_options", &h);
        let mut b = AceBench::new(3, 2, 8, 5, seed + 50, 800, 40, None).with_excl(35);
        pin_digest(&mut h, &mut b, 800 * 400 + 50_000);
        cp("ace_pin_options", &h);
        let mut b = AceBench::new(3, 2, 8, 5, seed + 60, 800, 40, None).with_excl(35);
        b.reverse = true;
        pin_digest(&mut h, &mut b, 800 * 400 + 50_000);
        cp("ace_pin_options", &h);
        let mut b = base(seed + 70, 600, None);
        b.reverse = true;
        pin_digest(&mut h, &mut b, 600 * 400 + 50_000);
        cp("ace_pin_options", &h);
    }
    pin("ace_pin_options", h.0);
}

#[test]
fn pin_level_faults_pin_every_cycle() {
    let mut h = Fnv::new();
    for (i, f) in [PinFault::StaleData, PinFault::IllegalState, PinFault::MissingSnoop, PinFault::MissingRack, PinFault::ExclNoSet, PinFault::ExclOkayNoLock, PinFault::DvmBadCache, PinFault::DvmSplitId, PinFault::DvmBadPayload, PinFault::DvmShortRound, PinFault::DvmEarlyComplete, PinFault::XLost].into_iter().enumerate() {
        let seed = 80 + i as u64;
        let mut b = match f {
            PinFault::ExclNoSet | PinFault::ExclOkayNoLock => AceBench::new(3, 2, 8, 5, seed, 1500, 40, Some(f)).with_excl(30),
            PinFault::DvmBadCache | PinFault::DvmSplitId | PinFault::DvmBadPayload | PinFault::DvmShortRound | PinFault::DvmEarlyComplete => AceBench::new(3, 1, 8, 5, seed, 1500, 40, Some(f)).with_dvm(25),
            PinFault::XLost => base(seed, 1500, Some(f)).with_xdata(),
            _ => base(seed, 1500, Some(f)),
        };
        pin_digest(&mut h, &mut b, 1500 * 400 + 50_000);
        cp("ace_pin_faults", &h);
    }
    pin("ace_pin_faults", h.0);
}
