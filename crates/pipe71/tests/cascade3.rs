// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More cascades the PCIe Carcilator fault runs showed (`+PIPE_MAC_FAULT=1` reserved Rate, `=7` receiver detect with TxElecIdle deasserted), and the original-architecture
//! EncodeDecodeBypass capacity.
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::{Arch, Mode};

#[test]
fn a_reserved_rate_is_one_finding_the_phy_ignores_it() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.rate = 7; // reserved: no PhyStatus, no PclkChangeOk
    tb.step();
    tb.run(5);
    tb.m.tx_elec_idle = 0; // the MAC goes on: not an operation during a request, there is none
    tb.step();
    tb.run(3);
    tb.only("P71-CFG-03");
}

#[test]
fn a_detect_started_with_the_transmitter_active_is_not_judged_by_its_answer() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_elec_idle = 0;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.run(2);
    tb.p.rx_status = 0; // the PHY answers "absent" although the far end is there: undefined behaviour after the MAC's violation (Table 8-5)
    tb.pulse();
    tb.run(2);
    tb.only("P71-PWR-04");
}

#[test]
fn a_detect_started_with_the_transmitter_active_owes_no_answer_at_all() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.phy_wait_max = pipe71::time::us(1));
    let t0 = tb.t;
    tb.m.tx_elec_idle = 0;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(t0 + pipe71::time::us(2));
    tb.step();
    tb.only("P71-PWR-04");
    // with TxElecIdle asserted the answer is owed: the same wait is a DET-01 timeout
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.phy_wait_max = pipe71::time::us(1));
    let t0 = tb.t;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(t0 + pipe71::time::us(1));
    tb.step();
    tb.clean();
    tb.at(t0 + pipe71::time::us(1) + 1);
    tb.step();
    tb.only("P71-DET-01");
}

#[test]
fn encode_decode_bypass_carries_the_rate_when_the_words_are_line_bits() {
    // PCIe original architecture with EncodeDecodeBypass: 10 / 20 / 40-bit words of line bits (Table 6-5 sheet 11, Table 7-23): 250 MHz x 10 = 2.5 GT/s exactly
    let go = |pclk_rate: u8, hz: u64| {
        let mut tb = Tb::up_cfg(Mode::Pcie, Arch::Original, |tb| {
            tb.m.pclk_rate = 2;
            tb.e.pclk_hz = 250_000_000;
        });
        tb.write(0x800, 0x01);
        tb.m.pclk_rate = pclk_rate;
        tb.e.pclk_hz = hz;
        tb.step();
        tb
    };
    // 250 MHz is the line rate; 500 MHz carries it twice over; 125 MHz does not (and a PCLK Rate change alone has a handshake to run: only CFG-06 is asked about here)
    assert!(!go(2, 250_000_000).ids().contains(&"P71-CFG-06"));
    assert!(!go(3, 500_000_000).ids().contains(&"P71-CFG-06"));
    assert!(go(1, 125_000_000).ids().contains(&"P71-CFG-06"));
}
