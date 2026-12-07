// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation: every injected fault is caught by exactly its own rule and no other, at the picosecond the trace dictates;
//! a run without a fault reports nothing. One test: the fault is process-wide.
use axipcie3::conformance::{expected_t_ps, run};
use axipcie3::fault::{set, Fault};

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    set(Fault::None);
    let v = run();
    assert!(v.is_empty(), "violations without a fault: {v:#?}");
    let mut bad = Vec::new();
    let mut report = Vec::new();
    for &f in Fault::ALL {
        set(f);
        let v = run();
        set(Fault::None);
        let rule = f.rule().unwrap();
        let other: Vec<_> = v.iter().filter(|x| x.rule != rule).map(|x| format!("{} at {}", x.rule.info().id, x.t_ps)).collect();
        if !other.is_empty() {
            bad.push(format!("{f:?} (rule {}) also reported {other:?}", rule.info().id));
        }
        if v.is_empty() {
            bad.push(format!("{f:?} (rule {}) was not caught", rule.info().id));
        } else if !v.iter().any(|x| x.t_ps == expected_t_ps(f)) {
            bad.push(format!("{f:?}: no report at the expected picosecond {}: got {:?}", expected_t_ps(f), v.iter().map(|x| x.t_ps).collect::<Vec<_>>()));
        }
        report.push(format!("{f:?} -> {} x{}", rule.info().id, v.len()));
    }
    eprintln!("{}", report.join("\n"));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
