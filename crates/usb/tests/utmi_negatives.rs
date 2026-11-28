// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One scenario per UTMI interface rule (clean twin and defect): the defect raises exactly that rule's ID. The exhaustive `match`
//! makes a rule without a negative test a compile error.

use usb::UtmiRule;
use usb::utmi::{UtmiChecker, UtmiIn, UtmiOut, X_TXVALID};

fn idle_in() -> UtmiIn {
    UtmiIn { xcvr: 1, term: true, suspend_m: true, ..Default::default() }
}

fn idle_out() -> UtmiOut {
    UtmiOut { tx_ready: true, line_state: 1, ..Default::default() }
}

fn scenario(rule: UtmiRule, bad: bool) -> UtmiChecker {
    use UtmiRule::*;
    let mut c = UtmiChecker::new();
    let mut feed = |i: UtmiIn, o: UtmiOut| c.sample(&i, &o);
    match rule {
        TxHold => {
            feed(UtmiIn { tx_valid: true, data_in: 1, ..idle_in() }, UtmiOut { tx_ready: false, ..idle_out() });
            feed(UtmiIn { tx_valid: true, data_in: if bad { 2 } else { 1 }, ..idle_in() }, idle_out());
        }
        TxUnknown => {
            feed(UtmiIn { x: if bad { X_TXVALID } else { 0 }, ..idle_in() }, idle_out());
        }
        TxWhileRx => {
            feed(idle_in(), UtmiOut { rx_active: true, ..idle_out() });
            feed(UtmiIn { tx_valid: true, ..idle_in() }, UtmiOut { rx_active: bad, ..idle_out() });
        }
        OpModeBusy => {
            feed(idle_in(), idle_out());
            feed(UtmiIn { opmode: 1, tx_valid: bad, ..idle_in() }, idle_out());
        }
        XcvrTermInvalid => {
            let i = UtmiIn { term: !bad, ..idle_in() };
            feed(i, idle_out());
            feed(i, idle_out());
        }
        TxWhileSuspend => {
            feed(UtmiIn { tx_valid: true, suspend_m: !bad, ..idle_in() }, idle_out());
        }
        RxActiveGap => {
            feed(idle_in(), UtmiOut { rx_active: true, ..idle_out() });
            feed(idle_in(), idle_out());
            for _ in 0..(if bad { 0 } else { 3 }) {
                feed(idle_in(), idle_out());
            }
            feed(idle_in(), UtmiOut { rx_active: true, ..idle_out() });
        }
        RxErrorValid => {
            feed(idle_in(), UtmiOut { rx_active: true, rx_error: true, ..idle_out() });
            feed(idle_in(), UtmiOut { rx_active: true, rx_valid: bad, ..idle_out() });
        }
        ValidHWithoutValid => {
            feed(UtmiIn { width16: true, tx_valid: !bad, tx_valid_h: true, ..idle_in() }, idle_out());
        }
        BusWidthChange => {
            feed(idle_in(), idle_out());
            feed(UtmiIn { width16: bad, ..idle_in() }, idle_out());
        }
        RxValidOutsidePacket => {
            feed(idle_in(), UtmiOut { rx_valid: true, rx_active: !bad, ..idle_out() });
        }
    }
    c
}

#[test]
fn every_utmi_rule_has_a_clean_twin_and_a_negative() {
    for &r in UtmiRule::ALL {
        let clean = scenario(r, false);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {:?}", r.id(), clean.violations());
        let bad = scenario(r, true);
        assert_eq!(bad.rules(), vec![r], "{}: the defective run raised {:?}", r.id(), bad.violations());
    }
}

#[test]
fn reset_suspends_checking_and_clears_state() {
    let mut c = UtmiChecker::new();
    let mut i = UtmiIn { reset: true, tx_valid: true, x: X_TXVALID, ..idle_in() };
    c.sample(&i, &idle_out());
    i.reset = false;
    i.tx_valid = false;
    i.x = 0;
    c.sample(&i, &idle_out());
    assert!(c.violations().is_empty());
}
