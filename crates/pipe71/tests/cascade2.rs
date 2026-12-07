// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Wrong reset values (found by the PCIe Carcilator fault run `+PIPE_MAC_FAULT=11`, a MAC that drives PowerDown P0 during reset).
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::{Arch, Mode};

fn run(mode: Mode, pd_in_reset: u8) -> Tb {
    let mut tb = Tb::new(mode, Arch::SerDes);
    tb.m.power_down = pd_in_reset;
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.tx_elec_idle = 1;
    tb.m.deep_pm_req_n = true;
    tb.run(3);
    tb.pulse();
    tb.run(3);
    tb
}

#[test]
fn wrong_reset_values_are_two_findings_and_the_phys_answer_is_not_a_third() {
    // PowerDown P0 during reset (PCIe asks P1): RST-01; the PHY holds P1, so P0 at the release is a request before PhyStatus (RST-02) that the PHY answers
    assert_eq!(run(Mode::Pcie, 0).ids(), vec!["P71-RST-01", "P71-RST-02"]);
    // USB asks P2
    assert_eq!(run(Mode::Usb, 0).ids(), vec!["P71-RST-01", "P71-RST-02"]);
}

#[test]
fn the_reset_power_state_is_not_a_request() {
    // PCIe P1 / USB P2 at the release and nothing else: the PhyStatus after it has no request behind it, which is the PHY's fault
    assert_eq!(run(Mode::Pcie, 2).ids(), vec!["P71-PWR-07"]);
    assert_eq!(run(Mode::Usb, 2).ids(), vec!["P71-PWR-07"]);
}
