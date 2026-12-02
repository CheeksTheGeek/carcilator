// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Rules U4L-A1 .. U4L-A7 at the limit and one picosecond beyond: the event interface of the asymmetric transition checker (`Checker::asym_hook_*`), no Port.
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::sb::{LtKind, Txn};
use usb4_ll::t::*;

fn chk() -> Checker {
    let mut c = Checker::new(CheckCfg { tscale: 1000, tol: 0, ..CheckCfg::default() });
    c.assume_gen(0, Gen::G4);
    c.assume_gen(1, Gen::G4);
    c
}

fn has(c: &Checker, id: &str) -> bool {
    c.rule_ids().contains(id)
}

const T0: u64 = 10 * MS;

/// UNBOND block, CL_OFF run and LT_SwitchRx2Tx at `T0 + 1 ms`; the Checker is a Link of 2 lanes in direction 0 going to 1.
fn started() -> Checker {
    let mut c = chk();
    c.asym_hook_unbond(0, T0, 120, 2);
    c.asym_hook_cl_off(0, T0 + 200 * NS, 1, 126);
    c.asym_hook_txn(0, T0 + 1 * MS, &Txn::lt(LtKind::SwitchRx2Tx, 1));
    c
}

#[test]
fn a1_unbond_block_needs_120_unbond_sets() {
    for (n, bad) in [(120usize, false), (119, true), (121, true)] {
        let mut c = chk();
        c.asym_hook_unbond(0, T0, n, 2);
        assert_eq!(has(&c, "U4L-A1"), bad, "n {n}");
    }
}

#[test]
fn a2_cl_off_run_has_126_ordered_sets_and_state_1t() {
    for (n, st, bad) in [(126u32, 1u8, false), (125, 1, true), (127, 1, true), (126, 2, true)] {
        let mut c = chk();
        c.asym_hook_unbond(0, T0, 120, 2);
        c.asym_hook_cl_off(0, T0 + 200 * NS, st, n);
        assert_eq!(has(&c, "U4L-A2"), bad, "n {n} st {st}");
    }
}

#[test]
fn a3_lt_switch_ack_within_tswitchack() {
    let scaled = |p: u64| if p >= MS { p / 1000 } else { p };
    let (lo, hi) = (scaled(T_SWITCH_ACK_MIN), scaled(T_SWITCH_ACK_MAX));
    for (dt, bad) in [(lo - 1, true), (lo, false), (hi, false), (hi + 1, true)] {
        let mut c = started();
        c.asym_hook_txn(1, T0 + 1 * MS + dt, &Txn::lt(LtKind::SwitchAck, 1));
        assert_eq!(has(&c, "U4L-A3"), bad, "dt {dt}");
    }
}

#[test]
fn a3_lt_switch_rx2tx_needs_its_unbond_block() {
    let mut c = chk();
    c.asym_hook_txn(0, T0, &Txn::lt(LtKind::SwitchRx2Tx, 1));
    assert!(has(&c, "U4L-A1"));
}

#[test]
fn a4_new_transmitter_waits_tactivatenewtx() {
    let scaled = |p: u64| if p >= MS { p / 1000 } else { p };
    let lo = scaled(T_ACTIVATE_NEW_TX_MIN);
    let t_ack = T0 + 1 * MS + scaled(T_SWITCH_ACK_MIN);
    for (dt, bad) in [(lo - 1, true), (lo, false), (lo + 5 * US, false)] {
        let mut c = started();
        c.asym_hook_txn(1, t_ack, &Txn::lt(LtKind::SwitchAck, 1));
        c.asym_hook_lfps(1, 2, t_ack + dt);
        assert_eq!(has(&c, "U4L-A4"), bad, "dt {dt}");
    }
}

#[test]
fn a6_register_12_follows_the_negotiated_width() {
    // direction 0 has 1 lane and direction 1 has 3: the Port that drives direction 1 has 3 transmitters (Asymmetric Decision Tx) and 1 receiver
    for (b0, bad) in [(4u8, false), (8, true), (0, true), (12, true)] {
        let mut c = chk();
        c.asym_hook_reg12(1, T0, [1, 3], b0);
        assert_eq!(has(&c, "U4L-A6"), bad, "b0 {b0}");
    }
    for (b0, bad) in [(8u8, false), (4, true)] {
        let mut c = chk();
        c.asym_hook_reg12(0, T0, [1, 3], b0);
        assert_eq!(has(&c, "U4L-A6"), bad, "b0 {b0}");
    }
}

#[test]
fn a7_abort_not_before_ttrainingabort1() {
    let scaled = |p: u64| if p >= MS { p / 1000 } else { p };
    let min = scaled(T_TRAINING_ABORT1_MIN);
    for (dt, bad) in [(min - 1, true), (min, false)] {
        let mut c = started();
        c.asym_hook_disconnect(T0 + dt);
        assert_eq!(has(&c, "U4L-A7"), bad, "dt {dt}");
    }
}

#[test]
fn a7_a_transition_that_hangs_ends_in_a_disconnect() {
    let scaled = |p: u64| if p >= MS { p / 1000 } else { p };
    let min = scaled(T_TRAINING_ABORT1_MIN);
    let mut c = started();
    c.asym_hook_tick(T0 + min * 3 / 2);
    assert!(!has(&c, "U4L-A7"));
    c.asym_hook_tick(T0 + min * 3 / 2 + 1);
    assert!(has(&c, "U4L-A7"));
}

#[test]
fn a3_the_transactions_come_in_the_order_unbond_cl_off_switch_ack() {
    let sw = Txn::lt(LtKind::SwitchRx2Tx, 1);
    let ack = Txn::lt(LtKind::SwitchAck, 1);
    // LT_SwitchRx2Tx from the partner of the initiator
    let mut c = chk();
    c.asym_hook_unbond(0, T0, 120, 2);
    c.asym_hook_cl_off(0, T0 + 200 * NS, 1, 126);
    c.asym_hook_txn(1, T0 + 1 * MS, &sw);
    assert!(has(&c, "U4L-A3"), "wrong direction");
    // LT_SwitchRx2Tx before the CL_OFF run of the switching lane ended
    let mut c = chk();
    c.asym_hook_unbond(0, T0, 120, 2);
    c.asym_hook_txn(0, T0 + 1 * MS, &sw);
    assert!(has(&c, "U4L-A3"), "before the CL_OFF run");
    // LT_SwitchAck without LT_SwitchRx2Tx
    let mut c = chk();
    c.asym_hook_unbond(0, T0, 120, 2);
    c.asym_hook_cl_off(0, T0 + 200 * NS, 1, 126);
    // the time is inside tSwitchAck of time 0, so only the order can be wrong
    c.asym_hook_txn(1, 2 * US, &ack);
    assert!(has(&c, "U4L-A3"), "ack before the switch");
    // LT_SwitchAck from the initiator's direction
    let mut c = started();
    c.asym_hook_txn(0, T0 + 1 * MS + 2 * US, &ack);
    assert!(has(&c, "U4L-A3"), "ack from the initiator");
    // LT_SwitchAck with no transition at all
    let mut c = chk();
    c.asym_hook_txn(1, T0, &ack);
    assert!(has(&c, "U4L-A3"), "ack without a transition");
    // the right order is clean
    let mut c = started();
    c.asym_hook_txn(1, T0 + 1 * MS + 1_000_000, &ack);
    assert!(!has(&c, "U4L-A3"));
}
