// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Re-timer sideband behaviour (Re-Timer Specification 2.0, 4.1.1.4): Index assignment and Addressed RT handling; rules U4L-X1, U4L-X2.
use usb4_ll::retimer::*;
use usb4_ll::sb::Txn;

fn run(fault: u32, script: &[(Side, Txn)]) -> RetimerChecker {
    let mut rt = Retimer::new(true);
    rt.fault = fault;
    let mut chk = RetimerChecker::default();
    for (side, tx) in script {
        let outs = rt.on_txn(*side, tx);
        chk.check(rt.on_board, *side, tx, &outs);
    }
    chk
}

fn script() -> Vec<(Side, Txn)> {
    vec![
        (Side::Router, Txn::rt_broadcast(0x01, 0x42)),
        (Side::Cable, Txn::rt_broadcast(0x01, 0x42)),
        (Side::Router, Txn::rt_read(0, 0, 4)),
        (Side::Router, Txn::rt_read(1, 0, 4)),  // this Re-timer's Router-Facing Index is 1
        (Side::Router, Txn::rt_read(2, 0, 4)),  // another Re-timer
        (Side::Cable, Txn::rt_read(3, 0, 4)),   // foreign at the Cable-Facing Port
        (Side::Router, Txn::Rt { stx: usb4_ll::sb::stx_rt(0, false), data: vec![0, 4, 1, 2, 3, 4] }),
        (Side::Router, Txn::Rt { stx: usb4_ll::sb::stx_rt(2, false), data: vec![0, 4, 1, 2, 3, 4] }),
    ]
}

#[test]
fn a_reference_retimer_is_clean_and_assigns_indexes() {
    let mut rt = Retimer::new(true);
    let outs = rt.on_txn(Side::Router, &Txn::rt_broadcast(0x01, 0x42));
    assert_eq!(rt.rf_index, Some(1));
    assert_eq!(outs.len(), 1);
    assert_eq!(outs[0].to, Side::Cable);
    // the Index of a Broadcast RT that already went through one Re-timer is 1: the next Re-timer makes it 2
    let mut rt2 = Retimer::new(false);
    let Txn::Rt { stx, data } = outs[0].txn.clone() else { panic!() };
    assert_eq!((stx >> 1) & 0xF, 1);
    let o2 = rt2.on_txn(Side::Router, &Txn::Rt { stx, data });
    assert_eq!(rt2.rf_index, Some(2));
    let Txn::Rt { stx, .. } = &o2[0].txn else { panic!() };
    assert_eq!((stx >> 1) & 0xF, 2);
    let c = run(0, &script());
    assert!(c.violations.is_empty(), "{:?}", c.violations);
}

#[test]
fn x1_broadcast_index_not_incremented() {
    assert_eq!(run(fault::NO_INC, &script()).ids().into_iter().collect::<Vec<_>>(), vec!["U4L-X1"]);
}

#[test]
fn x1_broadcast_index_incremented_twice() {
    assert_eq!(run(fault::INC2, &script()).ids().into_iter().collect::<Vec<_>>(), vec!["U4L-X1"]);
}

#[test]
fn x2_foreign_command_not_forwarded() {
    assert_eq!(run(fault::NO_FWD, &script()).ids().into_iter().collect::<Vec<_>>(), vec!["U4L-X2"]);
}

#[test]
fn x2_own_command_also_forwarded() {
    assert_eq!(run(fault::FWD_OWN, &script()).ids().into_iter().collect::<Vec<_>>(), vec!["U4L-X2"]);
}

#[test]
fn x2_index_0_response_not_consumed() {
    assert_eq!(run(fault::FWD_RESP0, &script()).ids().into_iter().collect::<Vec<_>>(), vec!["U4L-X2"]);
}
