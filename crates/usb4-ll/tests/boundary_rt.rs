// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Re-timer checker against every Index, both ports, on-board and cable Re-timers, and hand-made wrong behaviours (rules U4L-X1, U4L-X2).
use usb4_ll::retimer::*;
use usb4_ll::sb::*;

fn assigned(on_board: bool, rf: u8, cf: u8) -> (Retimer, RetimerChecker) {
    let mut rt = Retimer::new(on_board);
    let mut chk = RetimerChecker::default();
    for (side, idx) in [(Side::Router, rf), (Side::Cable, cf)] {
        let tx = Txn::Rt { stx: 0x61 | (idx << 1), data: vec![0x01, 0x42] };
        let outs = rt.on_txn(side, &tx);
        chk.check(on_board, side, &tx, &outs);
    }
    assert!(chk.violations.is_empty(), "{:?}", chk.violations);
    (rt, chk)
}

#[test]
fn the_reference_retimer_is_clean_for_every_index_on_both_ports() {
    for on_board in [false, true] {
        for (rf, cf) in [(0u8, 0u8), (1, 2), (2, 1), (14, 3), (3, 14)] {
            let (mut rt, mut chk) = assigned(on_board, rf, cf);
            for side in [Side::Router, Side::Cable] {
                for stx in 0x40..0x60u8 {
                    let tx = Txn::Rt { stx, data: vec![0, 4, 1, 2, 3, 4] };
                    let outs = rt.on_txn(side, &tx);
                    chk.check(on_board, side, &tx, &outs);
                }
            }
            assert!(chk.violations.is_empty(), "on_board {on_board} rf {rf} cf {cf}: {:?}", chk.violations);
            // the stored Indexes are the incremented ones, modulo the 4-bit field
            assert_eq!(rt.rf_index, Some(rf + 1));
            assert_eq!(rt.cf_index, Some(cf + 1));
        }
    }
}

fn cmd(idx: u8) -> Txn {
    Txn::Rt { stx: stx_rt(idx, true), data: vec![0, 4] }
}

fn resp(idx: u8) -> Txn {
    Txn::Rt { stx: stx_rt(idx, false), data: vec![0, 4, 1, 2, 3, 4] }
}

fn ids(chk: &RetimerChecker) -> Vec<&'static str> {
    chk.ids().into_iter().collect()
}

fn once(on_board: bool, side: Side, tx: &Txn, outs: Vec<Out>) -> Vec<&'static str> {
    let (_, mut chk) = assigned(on_board, 1, 2);
    chk.check(on_board, side, tx, &outs);
    ids(&chk)
}

fn answer(to: Side, idx: u8) -> Out {
    Out { to, txn: resp(idx) }
}

fn fwd(to: Side, tx: &Txn) -> Out {
    Out { to, txn: tx.clone() }
}

#[test]
fn x2_commands_for_this_retimer() {
    // Router-Facing Index 2 (assigned 1 + 1) and Cable-Facing Index 3: a command of Index 0 or the port's own Index is answered, never forwarded
    for on_board in [false, true] {
        for (side, idx) in [(Side::Router, 0u8), (Side::Router, 2), (Side::Cable, 0), (Side::Cable, 3)] {
            let c = cmd(idx);
            assert!(once(on_board, side, &c, vec![answer(side, idx)]).is_empty(), "answered: {side:?} idx {idx}");
            assert_eq!(once(on_board, side, &c, vec![answer(side, idx), fwd(side.other(), &c)]), vec!["U4L-X2"], "also forwarded");
            assert_eq!(once(on_board, side, &c, vec![fwd(side.other(), &c)]), vec!["U4L-X2"], "forwarded instead of answered");
            // no answer: only an on-board Re-timer may skip it, and only for the Cable-Facing Index
            let skip_ok = on_board && side == Side::Cable && idx != 0;
            assert_eq!(once(on_board, side, &c, vec![]).is_empty(), skip_ok, "silent: on_board {on_board} {side:?} idx {idx}");
        }
    }
}

#[test]
fn x2_commands_for_another_retimer_are_forwarded_unchanged_and_not_answered() {
    for on_board in [false, true] {
        for side in [Side::Router, Side::Cable] {
            let own = if side == Side::Router { 2 } else { 3 };
            for idx in 1..16u8 {
                if idx == own {
                    continue;
                }
                let c = cmd(idx);
                assert!(once(on_board, side, &c, vec![fwd(side.other(), &c)]).is_empty(), "{side:?} idx {idx}");
                assert_eq!(once(on_board, side, &c, vec![]), vec!["U4L-X2"], "dropped: {side:?} idx {idx}");
                assert_eq!(once(on_board, side, &c, vec![fwd(side.other(), &c), answer(side, idx)]), vec!["U4L-X2"], "answered as well");
                assert_eq!(once(on_board, side, &c, vec![fwd(side, &c)]), vec!["U4L-X2"], "sent back to the same port");
                assert_eq!(once(on_board, side, &c, vec![fwd(side.other(), &cmd(idx ^ 1))]), vec!["U4L-X2"], "forwarded with another Index");
                assert_eq!(once(on_board, side, &c, vec![fwd(side.other(), &Txn::Rt { stx: c_stx(idx), data: vec![0, 5] })]), vec!["U4L-X2"], "forwarded with other data");
            }
        }
    }
}

fn c_stx(idx: u8) -> u8 {
    stx_rt(idx, true)
}

#[test]
fn x2_responses_index_0_is_consumed_every_other_index_is_forwarded() {
    for on_board in [false, true] {
        for side in [Side::Router, Side::Cable] {
            let r0 = resp(0);
            assert!(once(on_board, side, &r0, vec![]).is_empty());
            assert_eq!(once(on_board, side, &r0, vec![fwd(side.other(), &r0)]), vec!["U4L-X2"]);
            for idx in 1..16u8 {
                let r = resp(idx);
                assert!(once(on_board, side, &r, vec![fwd(side.other(), &r)]).is_empty(), "idx {idx}");
                assert_eq!(once(on_board, side, &r, vec![]), vec!["U4L-X2"], "consumed: idx {idx}");
                assert_eq!(once(on_board, side, &r, vec![fwd(side, &r)]), vec!["U4L-X2"], "wrong port: idx {idx}");
                assert_eq!(once(on_board, side, &r, vec![fwd(side.other(), &resp(idx ^ 1))]), vec!["U4L-X2"], "changed: idx {idx}");
            }
        }
    }
}

#[test]
fn x1_broadcast_forwarding_every_index() {
    for idx in 0..16u8 {
        let tx = Txn::Rt { stx: 0x61 | (idx << 1), data: vec![0x01, 0x42] };
        let good = Txn::Rt { stx: 0x61 | (((idx + 1) & 0xF) << 1), data: vec![0x01, 0x42] };
        for side in [Side::Router, Side::Cable] {
            let mut chk = RetimerChecker::default();
            chk.check(true, side, &tx, &[fwd(side.other(), &good)]);
            assert!(chk.violations.is_empty(), "idx {idx}: {:?}", chk.violations);
            // wrong Index, other parameters, other port, nothing forwarded, two copies
            for (bad, why) in [
                (vec![fwd(side.other(), &tx)], "not incremented"),
                (vec![fwd(side.other(), &Txn::Rt { stx: 0x61 | (((idx + 2) & 0xF) << 1), data: vec![0x01, 0x42] })], "incremented twice"),
                (vec![fwd(side.other(), &Txn::Rt { stx: 0x61 | (((idx + 1) & 0xF) << 1), data: vec![0x01, 0x43] })], "parameters changed"),
                (vec![fwd(side.other(), &Txn::Rt { stx: 0x41 | (((idx + 1) & 0xF) << 1), data: vec![0x01, 0x42] })], "Broadcast bit lost"),
                (vec![fwd(side, &good)], "sent back"),
                (vec![], "dropped"),
                (vec![fwd(side.other(), &good), fwd(side.other(), &good)], "twice"),
            ] {
                let mut chk = RetimerChecker::default();
                chk.check(true, side, &tx, &bad);
                assert_eq!(ids(&chk), vec!["U4L-X1"], "idx {idx} {side:?}: {why}");
            }
        }
    }
}
