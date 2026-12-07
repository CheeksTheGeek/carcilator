// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5CKD01: every rule has a defect / script caught by exactly that rule and a clean twin.

use ddr5mod::ckd::{CkdFault, CkdRule, run};

#[test]
fn host_rules_negative_and_limit() {
    for r in [CkdRule::I1, CkdRule::I2] {
        assert_eq!(run(r, None, true), vec![r], "{} negative", r.id());
        assert!(run(r, None, false).is_empty(), "{} at the limit", r.id());
    }
}

#[test]
fn output_rules_clean_and_faulted() {
    for &(f, name, r) in &CkdFault::ALL {
        assert!(run(r, None, false).is_empty(), "{} clean: {:?}", r.id(), run(r, None, false));
        assert_eq!(run(r, Some(f), false), vec![r], "{} with {name}", r.id());
    }
}

#[test]
fn clock_period_limits_are_ps_exact() {
    use ddr5::Bits;
    use ddr5mod::ckd::{Ckd, CkdIn};
    let run = |per: i64| {
        let mut c = Ckd::new(416);
        let hi = |a: bool| CkdIn { dck: [Bits::bit(a), Bits::bit(false), Bits::bit(false), Bits::bit(false)], drst_n: Bits::bit(true) };
        for k in 0..4 {
            c.eval(1000 + k * per, &hi(true));
            c.eval(1000 + k * per + per / 2, &hi(false));
        }
        c.take_findings().len()
    };
    // 1000 MHz (1000 ps) and 4600 MHz (217.39 ps -> 218 ps is the first period at or below 4600 MHz)
    assert_eq!(run(1000), 0);
    assert_eq!(run(1001), 3);
    assert_eq!(run(218), 0);
    assert_eq!(run(217), 3);
}
