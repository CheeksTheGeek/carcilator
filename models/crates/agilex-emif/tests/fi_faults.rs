// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Agilex 7 F/I-Series: fault isolation. Every shell fault is reported by exactly its own rule and no other, every master fault likewise, DataFlip and BeIgnored at all 20
//! seeds, and a clean run of the same script reports nothing. Flat memory behind the front end; the DDR4 controller is exercised in `fi_clean.rs` and for two faults below.
use agilex_emif::avl_bench::*;
use agilex_emif::avl_front::AvlCfg;
use agilex_emif::avl_rules::{AvlFault, AvlMFault, AvlRule};

const BASE: u32 = 0x400;

fn tail(fault: AvlFault) -> Vec<AOp> {
    let rd = |a: u32| ARd { addr: BASE + a, len: 4 };
    match fault {
        AvlFault::OrdSwap => (0..3).map(|k| AOp::Rd(vec![rd(k * 64), rd(32 + k * 64), rd(16 + k * 64)])).collect(),
        AvlFault::ExtraValid => vec![AOp::Rd(vec![rd(0)]), AOp::Idle(12), AOp::Rd(vec![rd(8)]), AOp::Idle(12)],
        _ => vec![],
    }
}

fn hit(h: &Harness) -> (Vec<AvlRule>, String) {
    let mut seen = vec![];
    let why = h.mon.violations.iter().filter(|v| {
        let n = !seen.contains(&v.rule);
        seen.push(v.rule);
        n
    }).map(|v| format!("{:?}@{}: {}", v.rule, v.t_ps, v.what)).collect::<Vec<_>>().join(" | ");
    (h.mon.rules_hit(), why)
}

fn run_fault(fault: AvlFault, seed: u64) -> (Vec<AvlRule>, String) {
    let mut s = script(true, seed, 80, BASE, 256);
    s.extend(tail(fault));
    s.push(AOp::Rd(vec![ARd { addr: BASE, len: 16 }, ARd { addr: BASE + 64, len: 16 }, ARd { addr: BASE + 128, len: 16 }]));
    let h = Harness::new(AvlCfg { dm: true, fault }, s, seed, true);
    let r = run_mem_h(h, 20, 400_000);
    hit(&r.h)
}

#[test]
fn shell_faults_are_caught_by_exactly_their_rule() {
    for &f in AvlFault::ALL {
        let want = f.rule().unwrap();
        for seed in 1..=3 {
            let (got, why) = run_fault(f, seed);
            assert_eq!(got, vec![want], "{f:?} seed {seed}: {why}");
        }
    }
}

#[test]
fn data_and_byteenable_faults_at_every_seed() {
    for f in [AvlFault::DataFlip, AvlFault::BeIgnored, AvlFault::AddrRelatch] {
        for seed in 1..=20 {
            let (got, why) = run_fault(f, seed);
            assert_eq!(got, vec![f.rule().unwrap()], "{f:?} seed {seed}: {why}");
        }
    }
}

fn run_master_fault(mf: AvlMFault, seed: u64) -> (Vec<AvlRule>, String) {
    let dm = !mf.needs_no_dm();
    let mut s = script(dm, seed, 40, BASE, 256);
    s.extend(mfault_ops(mf, BASE));
    s.push(AOp::Rd(vec![ARd { addr: BASE, len: 16 }, ARd { addr: BASE + 64, len: 16 }]));
    let mut h = Harness::new(AvlCfg { dm, fault: AvlFault::None }, s, seed, true);
    h.m.drop_first = mf == AvlMFault::HoldDrop;
    let r = run_mem_h(h, 20, 400_000);
    hit(&r.h)
}

#[test]
fn master_faults_are_caught_by_exactly_their_rule() {
    for &mf in AvlMFault::ALL {
        for seed in 1..=3 {
            let (got, why) = run_master_fault(mf, seed);
            assert_eq!(got, vec![mf.rule().unwrap()], "{mf:?} seed {seed}: {why}");
        }
    }
}

#[test]
fn clean_scripts_of_the_fault_runs_report_nothing() {
    for seed in 1..=3 {
        let (got, why) = run_fault(AvlFault::None, seed);
        assert!(got.is_empty(), "seed {seed}: {why}");
        let (got, why) = run_master_fault(AvlMFault::None, seed);
        assert!(got.is_empty(), "seed {seed}: {why}");
    }
}

#[test]
fn faults_on_the_ddr4_controller() {
    for f in [AvlFault::DataFlip, AvlFault::BeIgnored, AvlFault::EarlyLate] {
        let mut s = script(true, 5, 30, BASE, 128);
        s.push(AOp::Rd(vec![ARd { addr: BASE, len: 16 }, ARd { addr: BASE + 64, len: 16 }]));
        let r = run_ddr4(AvlCfg { dm: true, fault: f }, s, 5, true, 800_000);
        assert!(r.done, "{f:?} not done");
        assert_eq!(r.h.mon.rules_hit(), vec![f.rule().unwrap()], "{f:?}");
    }
}
