// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR4 backend of the Agilex 5 / Agilex 7 M-Series EMIF shell: the same front end over `lpddr4-mc` on its pin level link (x16, LPDDR4-3200 8 Gb),
//! LPDDR4 device checker on. Clean traffic gives no port violation and no device violation, every read is data-checked against the monitor's shadow, and the
//! shell faults and master faults of the DDR4 / DDR5 runs are still caught by exactly their own rule with the LPDDR4 controller behind the front end.
//! (The port-exact Agilex 5 LPDDR4 shell -- the LPDDR4 section of the guide, 238 ports -- and its Carcilator E2E are planned in docs/ref/lpddr4mc/wip/STATE.md; the M-Series has no LPDDR4.)
use agilex_emif::bench::*;
use agilex_emif::{Cfg, Family, Fault, MFault, Rule, traffic};

const BASE: u64 = 0x1000;

fn reserved_burst(f: Family) -> u8 {
    if f == Family::Agx5 { 3 } else { 0 }
}

fn tail(f: Family, fault: Fault) -> Vec<Op> {
    let mut v = vec![];
    match fault {
        Fault::ReservedExec | Fault::ReservedDecerr => {
            let mut w = WrSpec::new(1, BASE + 32, 1, 77);
            w.burst = reserved_burst(f);
            v.push(Op::Wr(w));
            let mut r = RdSpec::new(2, BASE + 32, 1);
            r.burst = reserved_burst(f);
            v.push(Op::Rd(vec![r]));
            v.push(Op::Rd(vec![RdSpec::new(3, BASE, 3)]));
        }
        Fault::OrdSwap => {
            for k in 0..3u64 {
                v.push(Op::Rd(vec![RdSpec::new(0, BASE + k * 256, 3), RdSpec::new(0, BASE + 128 + k * 256, 3), RdSpec::new(0, BASE + 64 + k * 256, 3)]));
            }
        }
        Fault::ExclAlways | Fault::ExclWritesAnyway => {
            let mut x = RdSpec::new(1, BASE + 256, 1);
            x.lock = 1;
            v.push(Op::Rd(vec![x]));
            v.push(Op::Wr(WrSpec::new(2, BASE + 256, 0, 91)));
            let mut w = WrSpec::new(1, BASE + 256, 1, 92);
            w.lock = 1;
            v.push(Op::Wr(w));
            v.push(Op::Rd(vec![RdSpec::new(1, BASE + 256, 1)]));
        }
        _ => {}
    }
    v
}

fn run_fault(f: Family, fault: Fault, seed: u64) -> (Vec<Rule>, String, Vec<String>, bool) {
    let mut script = traffic::script(f, seed, 80, BASE, 64, true);
    script.extend(tail(f, fault));
    script.push(Op::Rd(vec![RdSpec::new(0, BASE, 15), RdSpec::new(1, BASE + 512, 15), RdSpec::new(2, BASE + 1024, 15)]));
    let mut cfg = Cfg::new(f);
    cfg.fault = fault;
    let mut h = Harness::new(cfg, script, seed, true);
    if matches!(fault, Fault::ReservedExec | Fault::ReservedDecerr) {
        h.mon.allow.push(Rule::Btype);
    }
    let (r, dev) = run_lpddr4_h(h, 2_000_000);
    let mut seen = vec![];
    let why = r.h.mon.violations.iter().filter(|v| { let n = !seen.contains(&v.rule); seen.push(v.rule); n }).map(|v| format!("{:?}@{}: {}", v.rule, v.t_ps, v.what)).collect::<Vec<_>>().join(" | ");
    (r.h.mon.rules_hit(), why, dev, r.done)
}

#[test]
fn lpddr4_clean() {
    for f in [Family::Agx5, Family::Agx7M] {
        for seed in 1..=3 {
            let (r, dev) = run_lpddr4(Cfg::new(f), traffic::script(f, seed, 40, 0x1000, 64, true), seed, seed % 2 == 0, 2_000_000);
            assert!(dev.is_empty(), "{f:?} LPDDR4 seed {seed}: device violations {dev:?}");
            assert!(r.done, "{f:?} LPDDR4 seed {seed} not done at cycle {}", r.h.n);
            assert!(r.h.mon.violations.is_empty(), "{f:?} LPDDR4 seed {seed}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            assert!(r.h.mon.beats_checked > 150, "{}", r.h.mon.beats_checked);
        }
    }
}

#[test]
fn shell_faults_are_caught_by_exactly_their_rule_over_the_lpddr4_controller() {
    let mut n = 0;
    for f in [Family::Agx5, Family::Agx7M] {
        for &fault in Fault::ALL {
            if !fault.applies(f) {
                continue;
            }
            let mut got = vec![];
            let mut why = String::new();
            let mut dev = vec![];
            for seed in 1..=3 {
                let r = run_fault(f, fault, seed);
                (got, why, dev) = (r.0, r.1, r.2);
                if !got.is_empty() {
                    break;
                }
            }
            assert_eq!(got, vec![fault.rule().unwrap()], "{f:?} {fault:?}: {why}");
            assert!(dev.is_empty(), "{f:?} {fault:?}: LPDDR4 device violations {dev:?}");
            n += 1;
        }
    }
    assert!(n >= 26, "only {n} fault runs");
}

fn mscript(f: Family, m: MFault) -> Vec<Op> {
    let mut v = traffic::script(f, 5, 4, BASE, 64, false);
    match m {
        MFault::Unaligned => v.push(Op::Rd(vec![RdSpec::new(1, BASE + 4, 0)])),
        MFault::NarrowRead => {
            let mut r = RdSpec::new(1, BASE, 3);
            r.size = 3;
            v.push(Op::Rd(vec![r]));
        }
        MFault::ReservedBurst => {
            let mut w = WrSpec::new(1, BASE, 1, 3);
            w.burst = reserved_burst(f);
            v.push(Op::Wr(w));
        }
        MFault::WlastEarly => {
            let mut w = WrSpec::new(1, BASE, 3, 4);
            w.wlast_early = true;
            v.push(Op::Wr(w));
        }
        MFault::Cross4k => v.push(Op::Wr(WrSpec::new(1, 0x1fe0, 3, 5))),
        MFault::BadWrap => {
            let mut w = WrSpec::new(1, BASE, 2, 6);
            w.burst = 2;
            v.push(Op::Wr(w));
        }
        MFault::BadSize => {
            let mut w = WrSpec::new(1, BASE, 0, 7);
            w.size = if f == Family::Agx5 { 6 } else { 4 };
            v.push(Op::Wr(w));
        }
        MFault::QosHigh => {
            let mut w = WrSpec::new(1, BASE, 0, 8);
            w.qos = 4;
            v.push(Op::Wr(w));
        }
        MFault::UserBit => {
            let mut w = WrSpec::new(1, BASE, 0, 9);
            w.user = 4;
            v.push(Op::Wr(w));
        }
        MFault::ValidDrop => v.push(Op::Wr(WrSpec::new(1, BASE, 0, 10))),
        MFault::None => {}
    }
    v.push(Op::Rd(vec![RdSpec::new(2, BASE, 15)]));
    v
}

#[test]
fn master_faults_are_caught_by_exactly_their_rule_over_the_lpddr4_controller() {
    let mut n = 0;
    for f in [Family::Agx5, Family::Agx7M] {
        for &m in MFault::ALL {
            if !m.applies(f) {
                continue;
            }
            let mut cfg = Cfg::new(f);
            cfg.narrow_read = m != MFault::NarrowRead;
            let mut h = Harness::new(cfg, mscript(f, m), 1, false);
            if m == MFault::ValidDrop {
                h.m.drop_aw = true;
            }
            let (r, dev) = run_lpddr4_h(h, 2_000_000);
            assert_eq!(r.h.mon.rules_hit(), vec![m.rule().unwrap()], "{f:?} {m:?}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            assert!(dev.is_empty(), "{f:?} {m:?}: LPDDR4 device violations {dev:?}");
            n += 1;
        }
    }
    assert!(n >= 16, "only {n} master fault runs");
}
