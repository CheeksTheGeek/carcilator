// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The clean twin of every scenario: the reference target must produce no rule violation.

use riscv_debug::bench::Bench;
use riscv_debug::debugger::Debugger;
use riscv_debug::dm::DmCfg;
use riscv_debug::dtm::DtmCfg;
use riscv_debug::scenario::{self, Opts};

fn report(d: &Debugger<Bench>) -> String {
    d.j.chk.violations.iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

#[test]
fn full_scenario_is_clean_on_the_reference() {
    let mut d = Debugger::new(Bench::reference());
    scenario::full(&mut d, &Opts::default()).unwrap();
    assert!(d.j.chk.violations.is_empty(), "{}", report(&d));
    assert_eq!(d.j.pin_violations(), 0);
}

#[test]
fn busy_scenario_is_clean_with_slow_commands() {
    let mut cfg = DmCfg::reference();
    cfg.cmd_latency = 3000;
    cfg.sb.as_mut().unwrap().latency = 3000;
    let mut d = Debugger::new(Bench::new(cfg, DtmCfg::reference()));
    scenario::busy(&mut d, &Opts::default()).unwrap();
    assert!(d.j.chk.violations.is_empty(), "{}", report(&d));
}

#[test]
fn locked_scenario_is_clean() {
    let mut cfg = DmCfg::reference();
    cfg.auth_key = Some(0x7e57_0001);
    let mut d = Debugger::new(Bench::new(cfg, DtmCfg::reference()));
    scenario::locked(&mut d, 0x7e57_0001).unwrap();
    assert!(d.j.chk.violations.is_empty(), "{}", report(&d));
}
