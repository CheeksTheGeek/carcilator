// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation: every shell fault is reported by exactly its own rule and no other; every master fault likewise. (Flat memory behind the front end: the rules are about
//! the user port; the controllers are exercised in `controllers.rs`.)
use agilex_emif::bench::*;
use agilex_emif::{Cfg, Family, Fault, MFault, Rule, traffic};

const BASE: u64 = 0x1000;

fn reserved_burst(f: Family) -> u8 {
    if f == Family::Agx5 { 3 } else { 0 }
}

/// The directed tail of a shell-fault script.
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
            // exclusive read, a foreign write to the range, the exclusive write (fails), read back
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

fn run_fault(f: Family, fault: Fault, seed: u64) -> (Vec<Rule>, String) {
    let mut script = traffic::script(f, seed, 80, BASE, 64, true);
    script.extend(tail(f, fault));
    // the checks of the last region read-back come after the tail
    script.push(Op::Rd(vec![RdSpec::new(0, BASE, 15), RdSpec::new(1, BASE + 512, 15), RdSpec::new(2, BASE + 1024, 15)]));
    let mut cfg = Cfg::new(f);
    cfg.fault = fault;
    let mut h = Harness::new(cfg, script, seed, true);
    if matches!(fault, Fault::ReservedExec | Fault::ReservedDecerr) {
        h.mon.allow.push(Rule::Btype);
    }
    let r = run_mem_h(h, 20, 300_000);
    let mut seen = vec![];
    let why = r.h.mon.violations.iter().filter(|v| { let n = !seen.contains(&v.rule); seen.push(v.rule); n }).map(|v| format!("{:?}@{}: {}", v.rule, v.t_ps, v.what)).collect::<Vec<_>>().join(" | ");
    (r.h.mon.rules_hit(), why)
}

#[test]
fn shell_faults_are_caught_by_exactly_their_rule() {
    let mut n = 0;
    for f in [Family::Agx5, Family::Agx7M] {
        for &fault in Fault::ALL {
            if !fault.applies(f) {
                continue;
            }
            // several seeds: some faults need the random traffic to contain the construct
            let mut got = vec![];
            let mut why = String::new();
            for seed in 1..=3 {
                (got, why) = run_fault(f, fault, seed);
                if !got.is_empty() {
                    break;
                }
            }
            assert_eq!(got, vec![fault.rule().unwrap()], "{f:?} {fault:?}: {why}");
            n += 1;
        }
    }
    assert!(n >= 26, "only {n} fault runs");
}

/// The monitor attributes a mismatch to a rule other than plain data only on evidence the pins carry: DataFlip (one lane of every read beat flipped) must be reported
/// as DATA-1 and nothing else at every seed of the traffic, however the flipped value relates to what a masked write or another burst would have left.
#[test]
fn data_flip_is_data_at_every_seed() {
    for f in [Family::Agx5, Family::Agx7M] {
        for seed in 1..=20 {
            let (got, why) = run_fault(f, Fault::DataFlip, seed);
            assert_eq!(got, vec![Rule::Data], "{f:?} seed {seed}: {why}");
        }
    }
}

fn legal_prefix(f: Family) -> Vec<Op> {
    traffic::script(f, 5, 4, BASE, 64, false)
}

/// A script with the master fault: legal fill, the faulty burst, a legal read-back.
fn mscript(f: Family, m: MFault) -> Vec<Op> {
    let mut v = legal_prefix(f);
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
fn master_faults_are_caught_by_exactly_their_rule() {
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
                // withdrawn before the shell is ready: during calibration
                h.m.drop_aw = true;
            }
            let r = run_mem_h(h, if m == MFault::ValidDrop { 40 } else { 20 }, 100_000);
            assert_eq!(r.h.mon.rules_hit(), vec![m.rule().unwrap()], "{f:?} {m:?}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            n += 1;
        }
    }
    assert!(n >= 16, "only {n} master fault runs");
}
