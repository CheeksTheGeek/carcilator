// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The shell core with no fault: the directed ECC scenario and random data traffic, the monitor silent and its compares made.
use versal_ddr4::bench::run;
use versal_ddr4::scenario::{data_script, ecc_script};
use versal_ddr4::VersalCfg;

#[test]
fn ecc_scenario_fast_is_clean() {
    let r = run(ecc_script(300), VersalCfg::default(), false, 4_000_000, 1, 300);
    eprintln!("cycles {} compares {} skipped {} violations {:?}", r.cycles, r.mon.compares, r.mon.skipped, r.mon.violations);
    assert!(r.done, "the script did not finish");
    assert!(r.mon.violations.is_empty(), "{:?}", r.mon.violations);
    assert!(r.mon.compares > 50 && r.mon.skipped == 0);
    assert!(r.irq_seen);
}

#[test]
fn data_traffic_fast_is_clean() {
    let r = run(data_script(5, 300), VersalCfg::default(), false, 1_000_000, 2, 300);
    assert!(r.done);
    assert!(r.mon.violations.is_empty(), "{:?}", r.mon.violations);
}
