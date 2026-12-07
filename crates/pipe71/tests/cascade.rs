// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One fault, one rule: a PHY answers an illegal request of the MAC, and that answer is not a second violation (found by the Carcilator runs of the PCIe MAC faults, where
//! the first version of the checker reported the PHY's PhyStatus for a premature request as "PhyStatus without a request").
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::{Arch, Mode};

#[test]
fn a_second_power_change_before_the_status_is_answered_twice_without_a_second_violation() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.m.power_down = 3;
    tb.step();
    tb.m.power_down = 2;
    tb.step();
    // the PHY answers both requests
    tb.run(2);
    tb.pulse();
    tb.run(3);
    tb.pulse();
    tb.run(3);
    tb.only("P71-PWR-03");
}

#[test]
fn an_unrequested_status_after_the_owed_ones_is_still_reported() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.m.power_down = 3;
    tb.step();
    tb.m.power_down = 2;
    tb.step();
    tb.run(2);
    tb.pulse();
    tb.run(3);
    tb.pulse();
    tb.run(3);
    tb.pulse(); // a third one has nothing behind it
    tb.run(2);
    assert_eq!(tb.ids(), vec!["P71-PWR-03", "P71-PWR-07"]);
}

#[test]
fn an_operation_at_reset_release_is_answered_without_a_second_violation() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.m.tx_detect_rx = true; // a receiver detect at the release edge
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.tx_elec_idle = 1;
    tb.m.deep_pm_req_n = true;
    tb.run(2);
    tb.p.rx_status = 3;
    tb.pulse(); // the PHY answers the premature request
    tb.p.rx_status = 0;
    tb.step();
    tb.m.tx_detect_rx = false;
    tb.run(3);
    tb.only("P71-RST-02");
}

#[test]
fn a_detect_dropped_early_is_still_answered() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.run(2);
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.run(3);
    tb.only("P71-DET-02");
}

#[test]
fn a_second_rate_change_before_the_status_is_answered_with_its_own_handshake() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.m.rate = 0;
    tb.m.pclk_rate = 2;
    tb.step();
    // two complete handshakes
    for _ in 0..2 {
        tb.p.pclk_change_ok = true;
        tb.step();
        tb.m.pclk_change_ack = true;
        tb.step();
        tb.p.pclk_change_ok = false;
        tb.p.phy_status = true;
        tb.step();
        tb.p.phy_status = false;
        tb.step();
        tb.m.pclk_change_ack = false;
        tb.run(3);
    }
    tb.only("P71-RATE-03");
}

#[test]
fn a_detect_with_the_transmitter_active_is_one_violation() {
    // PowerDown P1 with TxElecIdle deasserted and TxDetectRx at once
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_elec_idle = 0;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-PWR-04");
}
