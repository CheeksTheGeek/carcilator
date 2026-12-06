// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDR rules that are levels / four-state conditions rather than gaps: ONFI-X1 (unknown control pin), ONFI-X2 (unknown DQ at a
//! latch), ONFI-C14 (bus contention), ONFI-C1 (busy), each with a legal twin.

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};

fn start() -> Host {
    let mut h = Host::new(Cfg::new(), ChkCfg::default(), Knobs::default());
    h.ce_low();
    h.reset(0xFF);
    h.idle(1_000_000);
    h
}

#[test]
fn x1_unknown_control_pin_while_selected() {
    let mut h = start();
    h.inj_ctl_x = 0x08; // WE_n unknown
    h.cmd(0x70);
    h.settle();
    assert_eq!(h.rules_seen(), vec![Rule::CtlX]);
    // twin: nothing unknown
    let mut h = start();
    h.cmd(0x70);
    h.settle();
    assert!(h.rules_seen().is_empty());
}

#[test]
fn x1_not_while_deselected() {
    let mut h = start();
    h.ce_high();
    h.sim.set(h.sim.now + 1000, |p| p.ctl_x = 0x08);
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.violations());
}

#[test]
fn x2_unknown_dq_at_latch() {
    let mut h = start();
    h.inj_dq_x = 0x01;
    h.cmd(0x70);
    h.settle();
    assert_eq!(h.rules_seen(), vec![Rule::DqX]);
    let mut h = start();
    h.cmd(0x70);
    h.settle();
    assert!(h.rules_seen().is_empty());
}

#[test]
fn c14_bus_contention() {
    let mut h = start();
    h.no_release = true;
    h.cmd(0x70);
    h.dout(2);
    h.settle();
    assert_eq!(h.rules_seen(), vec![Rule::Bus]);
    let mut h = start();
    h.cmd(0x70);
    h.dout(2);
    h.settle();
    assert!(h.rules_seen().is_empty());
}

#[test]
fn c1_status_and_reset_are_legal_while_busy() {
    let mut h = start();
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    // wait until R/B_n is low, then read status (legal) and reset (legal)
    h.idle(1_000_000);
    h.cmd(0x70);
    h.cmd(0xFF);
    h.wait_ready();
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.violations());
}

#[test]
fn c1_address_and_data_cycles_while_busy() {
    let mut h = start();
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.idle(1_000_000);
    h.addr(0x11);
    h.settle();
    assert_eq!(h.rules_seen(), vec![Rule::BusyCmd]);
}
