// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A short first screen of the ACE coherent models (`ace_coh_logic.rs` has the long runs): a few small seeded runs of the transaction-level system and of
//! the pin-level bench with every option (unknown data, barriers, DVM, Exclusive), each pinned at once so that a mutant that changes a run is judged in seconds.

use amba::ace_pin::*;
use amba::ace_sys::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("ace_quick_logic.pins").into_iter().collect()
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
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

fn cp(test: &str, h: &Fnv) {
    thread_local!(static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let n = N.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    pin(&format!("{test}/{n}"), h.0);
}

#[test]
fn short_system_runs_pin_the_event_log() {
    let mut h = Fnv::new();
    for (i, &(nc, nl, lines, issue)) in [(2usize, 1usize, 2usize, 40u32), (3, 2, 3, 80), (1, 1, 1, 60)].iter().enumerate() {
        let mut cfg = AceSysCfg::new(nc, nl, lines, 300 + i as u64);
        cfg.issue_pct = issue;
        let mut s = AceSystem::new(cfg);
        s.trace = true;
        s.run(250, 250 * 400 + 100_000);
        assert!(s.errors.is_empty() && s.ck.violations.is_empty());
        h.feed(&s.log);
        h.feed(&s.stats);
        h.feed(&s.ck.counts);
        cp("quick_sys", &h);
    }
    pin("quick_sys", h.0);
}

#[test]
fn short_pin_level_runs_pin_every_cycle() {
    let mut h = Fnv::new();
    let benches: Vec<AceBench> = vec![
        AceBench::new(2, 1, 4, 3, 1, 120, 40, None),
        AceBench::new(3, 2, 6, 4, 2, 120, 40, None).with_xdata(),
        AceBench::new(2, 2, 6, 4, 3, 120, 40, None).with_barriers(30, 0),
        AceBench::new(3, 1, 8, 5, 4, 120, 40, None).with_dvm(30),
        AceBench::new(3, 2, 8, 5, 5, 120, 40, None).with_excl(40),
    ];
    for (i, mut b) in benches.into_iter().enumerate() {
        b.reverse = i % 2 == 1;
        while b.cycle < 120 * 400 + 50_000 && !b.all_done() {
            b.step();
            h.feed(&(b.mgrs.iter().map(|m| &m.sig).collect::<Vec<_>>(), b.lites.iter().map(|m| &m.sig).collect::<Vec<_>>(), &b.ic.sig));
        }
        for _ in 0..200 {
            b.step();
            h.feed(&(b.mgrs.iter().map(|m| &m.sig).collect::<Vec<_>>(), b.lites.iter().map(|m| &m.sig).collect::<Vec<_>>(), &b.ic.sig));
        }
        b.mon.finish();
        assert_eq!(b.mon.violations(), 0, "bench {i}");
        h.feed(&(b.cycle, &b.mon.ck.counts, b.mon.n_events));
        cp("quick_pin", &h);
    }
    pin("quick_pin", h.0);
}
