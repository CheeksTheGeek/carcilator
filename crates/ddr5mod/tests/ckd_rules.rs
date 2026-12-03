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
