// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 block header errors in the Rust models (USB 3.2 7.3.12, 7.3.13): a channel corrupts one block's header(s), `Item::Sym2Bh`; the Mac counts a corrected header
//! (Soft Error Count) or goes to Recovery; with BH0 / BH1 association one invalid header next to a valid one is a valid header. The checker (`U3-W6`) judges the receiver.

mod bhneg;

use usb3::mac::*;
use usb3::Rule;

fn show(r: &bhneg::Run) {
    for v in r.chk.v.iter().take(4) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
}

/// (x2, mask, assoc, recovery expected)
const CASES: &[(bool, u8, bool, bool)] = &[
    // Gen 2x1 (7.3.12): a single-bit error is corrected, a two-bit error is Recovery
    (false, 1, false, false),
    (false, 2, false, true),
    // Gen 2x2 (7.3.13): both valid and identical (a corrected single-bit error counts); both invalid = Recovery; one invalid: valid with association, Recovery without
    (true, 1, false, false),
    (true, 1 << 2, false, false),
    (true, 1 | 1 << 2, false, false),
    (true, 2 | 2 << 2, false, true),
    (true, 2 | 2 << 2, true, true),
    (true, 2, false, true),
    (true, 2 << 2, false, true),
    (true, 2, true, false),
    (true, 2 << 2, true, false),
    (true, 2 | 1 << 2, true, false),
    (true, 2 | 1 << 2, false, true),
];

#[test]
fn block_header_errors_are_corrected_or_end_in_recovery() {
    for &(x2, mask, assoc, recover) in CASES {
        let r = bhneg::run(x2, mask, assoc, Fault::None);
        show(&r);
        let d = &r.link.dev;
        assert_eq!(d.stats.bh_recoveries, u32::from(recover), "x2 {x2} mask {mask:#x} assoc {assoc}");
        assert_eq!(d.stats.bh_soft, u32::from(!recover), "x2 {x2} mask {mask:#x} assoc {assoc}");
        assert!(r.chk.v.is_empty(), "x2 {x2} mask {mask:#x} assoc {assoc}: {:?}", r.chk.rule_set());
        // the link is back in U0 after a Recovery
        assert_eq!((r.link.host.st, d.st), (L::U0, L::U0), "x2 {x2} mask {mask:#x} assoc {assoc}");
    }
}

#[test]
fn a_port_that_ignores_an_uncorrectable_header_ends_with_u3_w6_alone() {
    for (x2, mask) in [(false, 2u8), (true, 2 | 2 << 2), (true, 2)] {
        let r = bhneg::run(x2, mask, false, Fault::BhIgnore);
        show(&r);
        assert_eq!(r.chk.rule_set(), vec![Rule::BhRecovery.id()], "x2 {x2} mask {mask:#x}");
    }
}

#[test]
fn a_port_that_recovers_after_a_corrected_header_ends_with_u3_w6_alone() {
    for (x2, mask, assoc) in [(false, 1u8, false), (true, 1, false), (true, 2, true)] {
        let r = bhneg::run(x2, mask, assoc, Fault::BhOverreact);
        show(&r);
        assert_eq!(r.chk.rule_set(), vec![Rule::BhRecovery.id()], "x2 {x2} mask {mask:#x}");
    }
}
