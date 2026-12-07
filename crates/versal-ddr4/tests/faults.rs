// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation: every fault of `fault::Fault::ALL` is caught by exactly its own rule at the pins, and by no other; a run that reports nothing, or
//! that does not finish, is a failure (a timeout never counts as a catch). One test function: the fault is process-wide.
use versal_ddr4::bench::run;
use versal_ddr4::fault::{self, Fault};
use versal_ddr4::scenario::{data_script, ecc_script};
use versal_ddr4::VersalCfg;

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = vec![];
    for &f in Fault::ALL {
        fault::set(f);
        let r = run(ecc_script(300), VersalCfg::default(), false, 4_000_000, 1, 300);
        let r2 = run(data_script(5, 120), VersalCfg::default(), false, 1_000_000, 2, 300);
        fault::set(Fault::None);
        let mut got = r.mon.ids();
        got.extend(r2.mon.ids());
        got.sort();
        got.dedup();
        eprintln!("{f:?}: {got:?} done={} {}", r.done, r2.done);
        if got != [f.rule_id()] || !r.done || !r2.done {
            bad.push(format!("{f:?}: want only {}, got {got:?} (finished {} / {}); violations: {:?}", f.rule_id(), r.done, r2.done, r.mon.violations.iter().chain(r2.mon.violations.iter()).take(12).map(|v| (v.id, v.cycle, v.what.as_str())).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
    // the catalogue: every rule of this crate has a fault
    for r in versal_ddr4::Rule::ALL {
        assert!(Fault::ALL.iter().any(|f| f.rule() == Some(*r)), "{r:?} has no fault");
    }
}
