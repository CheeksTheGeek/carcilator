// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Multi-master Wishbone interconnect (`wishbone::intercon`): three Masters with `LOCK_O`, two Slaves, a shared bus and a crossbar, the per-link
//! checkers on every master and slave link plus the interconnect checker (`ARB-*`), and one run per interconnect defect caught by its rule.

use wishbone::check::{Checker, IcSample, Rule};
use wishbone::intercon::{IcCfg, IcFault, Intercon};
use wishbone::master::{Master, MasterCfg};
use wishbone::slave::{Slave, SlaveCfg};
use wishbone::*;

struct Out {
    ic: Checker,
    links: Vec<Checker>,
    done: bool,
    stats: wishbone::intercon::IcStats,
    errors: Vec<String>,
    lock_cycles: u64,
}

fn run(shared: bool, round_robin: bool, slice: u32, fault: IcFault, seed: u64, lock_pct: u32) -> Out {
    let wc = WbCfg { rty: false, ..WbCfg::new(4) };
    // master 0 -> slave 0 (words 0..0x100), master 1 -> slave 1 (0x200..0x300), master 2 -> slave 0 (0x100..0x1f0)
    let ranges = [(0u64, 0x100u64), (0x200, 0x300), (0x100, 0x1f0)];
    let mut masters: Vec<Master> = ranges
        .iter()
        .enumerate()
        .map(|(i, &(lo, hi))| {
            let mut c = MasterCfg::new(wc.clone());
            c.seed = seed + i as u64;
            c.n_cycles = 150;
            c.adr_lo = lo;
            c.adr_hi = hi;
            c.lock_pct = lock_pct;
            c.block_pct = 40;
            c.idle_max = 1;
            Master::new(c)
        })
        .collect();
    let mut slaves: Vec<Slave> = (0..2)
        .map(|j| {
            let mut c = SlaveCfg::new(wc.clone());
            c.seed = seed ^ (0x77 + j);
            Slave::new(c)
        })
        .collect();
    let mut ic = Intercon::new(IcCfg { masters: 3, windows: vec![(0, 0x200), (0x200, 0x400)], shared, round_robin, slice });
    ic.fault = fault;
    let mut out = Out { ic: Checker::new(wc.clone()), links: (0..5).map(|_| Checker::new(wc.clone())).collect(), done: false, stats: Default::default(), errors: Vec::new(), lock_cycles: 0 };
    for cyc in 0..amba::trace::limit(2_000_000) {
        let rst = cyc < 3;
        let ms: Vec<WbM> = masters.iter().map(|m| m.sig.clone()).collect();
        let ss: Vec<WbS> = slaves.iter().map(|s| s.sig.clone()).collect();
        let (to_m, to_s) = ic.route(&ms, &ss);
        let grants = ic.grants(&ms);
        if !rst {
            for i in 0..3 {
                out.links[i].sample(false, &ms[i], &to_m[i], &WbXf::default());
            }
            for j in 0..2 {
                out.links[3 + j].sample(false, &to_s[j], &ss[j], &WbXf::default());
            }
            out.ic.sample_ic(&IcSample { masters: &ms, to_masters: &to_m, slaves: &to_s, grant: &grants, shared });
            out.lock_cycles += ms.iter().filter(|m| m.lock && m.cyc).count() as u64;
        } else {
            for l in &mut out.links {
                l.sample(true, &WbM::default(), &WbS::default(), &WbXf::default());
            }
        }
        for (i, m) in masters.iter_mut().enumerate() {
            m.clock(rst, &to_m[i]);
        }
        for (j, s) in slaves.iter_mut().enumerate() {
            s.clock(rst, &to_s[j]);
        }
        ic.clock(amba::trace::br_rst_hi(cyc, rst), &ms, &ss);
        if !rst && masters.iter().all(|m| m.done()) {
            out.done = true;
            break;
        }
    }
    for l in &mut out.links {
        l.finish();
    }
    amba::trace::note(&ic.stats);
    out.stats = ic.stats.clone();
    for (i, m) in masters.iter().enumerate() {
        out.errors.extend(m.errors.iter().map(|e| format!("master {i}: {e}")));
    }
    out
}

fn assert_clean(o: &Out, what: &str) {
    assert!(o.done, "{what}: not finished");
    assert!(o.errors.is_empty(), "{what}: {:?}", o.errors.iter().take(3).collect::<Vec<_>>());
    for (k, l) in o.links.iter().enumerate() {
        assert!(l.violations.is_empty(), "{what}: link {k}: {:?}", l.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    }
    assert!(o.ic.violations.is_empty(), "{what}: interconnect: {:?}", o.ic.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
}

#[test]
fn shared_bus_priority_and_round_robin_clean() {
    amba::trace::enable();
    for (rr, seed) in [(false, 1u64), (true, 2)] {
        let o = run(true, rr, 0, IcFault::None, seed, 50);
        assert_clean(&o, &format!("shared rr={rr}"));
        assert!(o.stats.grants > 100 && o.lock_cycles > 50, "grants {} lock cycles {}", o.stats.grants, o.lock_cycles);
    }
    amba::trace::check(0x4f0bd6bb51ff56e1);
}

/// With a slice the unlocked block cycles are interrupted between beats; locked cycles never are (ARB-1 stays quiet, `locked_while_waiting`
/// counts the beats a waiting master was kept out).
#[test]
fn unlocked_cycles_are_interrupted_locked_ones_are_not() {
    amba::trace::enable();
    let o = run(true, true, 1, IcFault::None, 5, 50);
    assert_clean(&o, "shared slice 1");
    assert!(o.stats.preemptions > 5, "no unlocked cycle was interrupted: {}", o.stats.preemptions);
    assert!(o.stats.locked_while_waiting > 3, "a locked cycle never kept a waiting master out: {}", o.stats.locked_while_waiting);
    let o = run(false, true, 1, IcFault::None, 6, 100);
    assert_clean(&o, "crossbar slice 1");
    amba::trace::check(0x04ffd8991a6a10b2);
}

#[test]
fn crossbar_runs_two_slaves_in_parallel() {
    amba::trace::enable();
    let o = run(false, true, 0, IcFault::None, 3, 30);
    assert_clean(&o, "crossbar");
    assert!(o.stats.parallel_cycles > 50, "the two slaves were never busy together: {}", o.stats.parallel_cycles);
    let s = run(true, true, 0, IcFault::None, 3, 30);
    assert_clean(&s, "shared");
    assert_eq!(s.stats.parallel_cycles, 0, "a shared bus served two slaves at once");
    amba::trace::check(0xa7b2ce213ffd6994);
}

fn caught(fault: IcFault, rule: Rule, shared: bool, slice: u32) {
    let o = run(shared, true, slice, fault, 9, 100);
    let any = o.ic.fired(rule);
    assert!(any, "{fault:?} was not caught by {} ({}); ic violations: {:?}", rule.id(), rule.cite(), o.ic.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
}

#[test]
fn every_interconnect_defect_is_caught_by_its_own_rule() {
    amba::trace::enable();
    caught(IcFault::StealDuringLock, Rule::LockInterrupted, true, 0);
    caught(IcFault::TermToWaiter, Rule::TermToNonOwner, true, 0);
    caught(IcFault::CorruptRoute, Rule::RouteMismatch, false, 0);
    caught(IcFault::DoubleGrant, Rule::GrantNotExclusive, true, 0);
    amba::trace::check(0x3216c2625d47c149);
}

fn quiet<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

#[test]
fn reset_in_flight_intercon() {
    amba::trace::enable();
    for at in [300u64, 650, 1000, 1700] {
        amba::trace::reset_bridge_at(at);
        quiet(|| {
            run(true, true, 1, IcFault::None, 5, 50);
        });
        quiet(|| {
            run(false, false, 2, IcFault::None, 6, 100);
        });
    }
    amba::trace::check(0x15487783e2505341);
}

#[test]
fn sweep_intercon() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    for seed in 1..=4u64 {
        for shared in [false, true] {
            for rr in [false, true] {
                for (slice, lock) in [(0u32, 0u32), (1, 50), (3, 100)] {
                    quiet(|| {
                        run(shared, rr, slice, IcFault::None, seed, lock);
                    });
                }
            }
        }
    }
    amba::trace::check(0xa560a919002c9875);
}
