// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Negative tests of the asymmetric transition rules U4L-A1 .. U4L-A6 (USB4 4.2.2.5, 4.2.2.6): one faulty Port, exactly one rule. U4L-A7 is at the limit in `boundary_asym.rs`.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::sb::Txn;
use usb4_ll::t::*;

fn pair(fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.cable_asym = true;
        c.asym3tx = true;
        c.asym3rx = true;
    }
    a.fault = fa;
    b.fault = fb;
    let mut p = Pair::new(a, b);
    p.chk.cfg.cable_asym = true;
    p
}

/// Bring the Link up, start a Symmetric to 3 receivers transition on A and run until it is over or 800 us after the LT_SwitchRx2Tx; then read register 12 of B.
fn run(fa: u32, fb: u32) -> Vec<String> {
    run_with(fa, fb, true)
}

fn run_with(fa: u32, fb: u32, read12: bool) -> Vec<String> {
    let mut p = pair(fa, fb);
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && p.a.lane[1].st == AdapterState::Cl0 && p.b.lane[1].st == AdapterState::Cl0, 8 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    p.a.cfg.ll.target_asym = 2;
    p.b.cfg.ll.target_asym = 1;
    p.a.cfg.ll.start_asym_flow = true;
    let done = p.run_until(|p| p.a.asym_done > 0 && p.b.asym_done > 0, 600 * US);
    if !done {
        // a fault that stops the flow: let it run on a little for the rules that fire late
        p.run_until(|_| false, 100 * US);
    }
    p.run_until(|_| false, 30 * US);
    if read12 {
        p.b.sb.send(&Txn::at_read(12, 3));
        p.a.sb.send(&Txn::at_read(12, 3));
    }
    p.run_until(|_| false, 400 * US);
    p.chk.finish(p.t);
    p.chk.rule_ids().into_iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_clean_transition_has_no_violation() {
    assert_eq!(run(0, 0), Vec::<String>::new());
}

#[test]
fn a1_an_unbond_block_with_fewer_unbond_sets() {
    assert_eq!(run(fault::ASYM_NO_UNBOND, 0), ["U4L-A1"]);
}

#[test]
fn a2_a_short_cl_off_run_on_the_switching_lane() {
    assert_eq!(run(fault::ASYM_FEW_OFF, 0), ["U4L-A2"]);
}

#[test]
fn a3_lt_switch_ack_before_tswitchack() {
    assert_eq!(run(0, fault::ASYM_FAST_ACK), ["U4L-A3"]);
}

#[test]
fn a4_the_new_transmitter_starts_before_tactivatenewtx() {
    assert_eq!(run(0, fault::ASYM_FAST_ACTIVATE), ["U4L-A4"]);
}

#[test]
fn a5_the_de_skew_block_covers_the_new_lane_only() {
    assert_eq!(run_with(0, fault::ASYM_LONE_DESKEW, false), ["U4L-A5"]);
}

#[test]
fn a6_register_12_keeps_the_decision_bits_of_the_old_link() {
    assert_eq!(run(0, fault::ASYM_REG12_STALE), ["U4L-A6"]);
}

#[test]
fn a7_a_transition_that_never_ends_nor_disconnects() {
    use usb4_ll::checker::{CheckCfg, Checker};
    let mut c = Checker::new(CheckCfg { tscale: 20, ..CheckCfg::default() });
    c.assume_gen(0, Gen::G4);
    c.assume_gen(1, Gen::G4);
    c.asym_hook_unbond(0, 10 * MS, 120, 2);
    let min = c.cfg.scaled(T_TRAINING_ABORT1_MIN);
    c.asym_hook_tick(10 * MS + 2 * min);
    assert_eq!(c.rule_ids().into_iter().collect::<Vec<_>>(), ["U4L-A7"]);
}
