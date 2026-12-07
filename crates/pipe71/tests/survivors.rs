// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that close the survivors of the first mutation run of `checker.rs` (81 of 649 mutants survived): each pins a behaviour the rule tests did not, with the clause that
//! asks for it. Where a survivor was equivalent the argument is in `docs/ref/pipe/mutation-report71.md`.
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::mbus::Txn;
use pipe71::time::{ns, us};
use pipe71::{Arch, Mode};

// ---------------------------------------------------------------- configuration (Table 6-5 sheet 11: RxWidth is the SerDes architecture's)
#[test]
fn rx_width_is_not_judged_on_the_original_architecture() {
    let tb = Tb::up_cfg(Mode::Pcie, Arch::Original, |tb| {
        tb.m.pclk_rate = 3;
        tb.e.pclk_hz = 500_000_000;
        tb.m.rx_width = 7;
    });
    tb.clean();
}

#[test]
fn a_bandwidth_mismatch_is_found_whichever_of_rate_width_pclk_rate_changed() {
    // SATA SerDes at 1.5 GT/s, 10-bit words, 150 MHz: legal; each single change below breaks the match
    let go = |f: fn(&mut Tb)| {
        let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
        tb.power(0, 1);
        f(&mut tb);
        tb.step();
        tb
    };
    go(|tb| tb.m.pclk_rate = 1).only("P71-CFG-06"); // 75 MHz
    go(|tb| {
        tb.m.width = 1; // 20 bits at 150 MHz
        tb.m.rx_width = 1;
    })
    .only("P71-CFG-06");
    go(|tb| tb.m.rate = 1).only("P71-CFG-06"); // 3.0 GT/s at 150 MHz x 10 bit
}

// ---------------------------------------------------------------- PCLK (section 8.4.4 / 8.2)
#[test]
fn a_pclk_stop_is_free_in_reset_and_without_a_configured_bound() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.chk.cfg.pclk_stop_max = us(2);
    tb.e.pclk_hz = 0;
    let t0 = tb.t;
    tb.step();
    tb.e.pclk_hz = 250_000_000;
    tb.at(t0 + us(1000));
    tb.step();
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.pclk_hz = 0;
    let t0 = tb.t;
    tb.step();
    tb.e.pclk_hz = 250_000_000;
    tb.at(t0 + us(1000));
    tb.step();
    tb.clean();
}

// ---------------------------------------------------------------- MacCLK (section 8.1.2, Tables 6-17, 6-18)
fn mclk() -> Tb {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_reset_n = false;
    tb.step();
    tb.m.mac_clk_reset_n = true;
    tb.m.mac_clk_rate = 3;
    tb.step();
    tb.clean();
    tb
}

#[test]
fn mac_clk_modes_and_rates_at_the_edges() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_phy_mode = 3; // DisplayPort
    tb.m.mac_clk_rate = 0;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_rate = 32;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.only("P71-MCLK-01");
}

#[test]
fn mac_clk_ack_high_at_reset_release_and_without_a_running_clock() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.p.mac_clk_ack = true;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.only("P71-MCLK-03");
    // an acknowledge with MacCLK not running (Table 6-18: Ack = valid and running)
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.step();
    tb.only("P71-MCLK-04");
}

#[test]
fn mac_clk_rate_changes_with_any_one_of_req_ack_in_force() {
    // MacCLKReq now
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.m.mac_clk_rate = 4;
    tb.step();
    tb.only("P71-MCLK-02");
    // MacCLKReq a cycle ago, released now, no Ack
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.m.mac_clk_req = false;
    tb.m.mac_clk_rate = 4;
    tb.step();
    tb.only("P71-MCLK-02");
    // MacCLKAck now (the missing request is a second finding of its own)
    let mut tb = mclk();
    tb.e.mac_clk_hz = 125_000_000;
    tb.p.mac_clk_ack = true;
    tb.m.mac_clk_rate = 4;
    tb.step();
    assert!(tb.ids().contains(&"P71-MCLK-02"), "{:?}", tb.ids());
    // MacCLKAck a cycle ago, gone now
    let mut tb = mclk();
    tb.e.mac_clk_hz = 125_000_000;
    tb.p.mac_clk_ack = true;
    tb.step();
    tb.p.mac_clk_ack = false;
    tb.m.mac_clk_rate = 4;
    tb.step();
    assert!(tb.ids().contains(&"P71-MCLK-02"), "{:?}", tb.ids());
}

// ---------------------------------------------------------------- message bus (Table 6-10: no write between a write_committed and its write_ack)
#[test]
fn only_a_write_started_before_the_ack_is_a_framing_error() {
    // M2P: a read may follow, a write_uncommitted and a write_committed may not
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m2p(Txn::WriteCommitted { addr: 0x123, data: 0x10 });
    tb.m2p(Txn::Read { addr: 0x110 }); // second byte 0x10: not a command
    tb.p2m(Txn::WriteAck);
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m2p(Txn::WriteCommitted { addr: 0x123, data: 0 });
    tb.m2p(Txn::WriteUncommitted { addr: 0x123, data: 0 });
    tb.only("P71-MB-01");
    // P2M, same three cases
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.p2m(Txn::WriteCommitted { addr: 0x123, data: 0x10 });
    tb.p2m(Txn::Read { addr: 0x110 });
    tb.m2p(Txn::WriteAck);
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.p2m(Txn::WriteCommitted { addr: 0x123, data: 0 });
    tb.p2m(Txn::WriteUncommitted { addr: 0x123, data: 0 });
    tb.only("P71-MB-01");
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.p2m(Txn::WriteCommitted { addr: 0x123, data: 0 });
    tb.p2m(Txn::WriteCommitted { addr: 0x123, data: 0 });
    tb.only("P71-MB-01");
}

// ---------------------------------------------------------------- power (section 8.3, Table 6-5 sheets 3..6)
#[test]
fn a_state_the_phy_does_not_implement_is_one_finding_in_both_directions() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.power(4, 1);
    tb.power(0, 1);
    tb.only("P71-PWR-01");
}

#[test]
fn sata_may_change_rate_in_a_low_power_state_with_pclk_whatever_txelecidle_says() {
    // section 8.4.3: POWER_STATE_0 with TxElecIdle and RxStandby, or a low-power state where PCLK is provided
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(2, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.clean();
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.only("P71-RATE-01");
}

#[test]
fn a_detect_started_while_a_power_change_is_open_is_a_handshake_error() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.power_down = 3;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-DET-02");
}

#[test]
fn without_a_pclk_handshake_when_pclk_is_the_phys_output() {
    // PCLK as PHY output (USB, PCIe 4.0 and below): the PHY changes PCLK itself, the rate change ends with PhyStatus only
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.pclk_input = false);
    tb.power(0, 1);
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.run(3);
    tb.pulse();
    tb.run(3);
    tb.clean();
}

/// USB4 / DisplayPort power-state budgets: only the entry plus the exit back to P0 is judged.
#[test]
fn a_move_between_two_low_power_states_is_not_an_exit_and_a_state_without_budget_is_free() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.power(1, 1);
    let t0 = tb.t + 100 * tb.period;
    tb.at(t0);
    tb.m.power_down = 2; // P1 -> P2
    tb.step();
    tb.at(t0 + us(100));
    tb.pulse();
    tb.step();
    tb.clean();
    let mut tb = Tb::up_cfg(Mode::Usb4, Arch::SerDes, |tb| tb.chk.cfg.total_budget[1] = 0);
    let t0 = tb.t + 100 * tb.period;
    tb.at(t0);
    tb.m.power_down = 0;
    tb.step();
    tb.at(t0 + pipe71::time::ms(5));
    tb.pulse();
    tb.step();
    tb.clean();
}

#[test]
fn sata_exit_latency_is_judged_for_exits_to_state_0_of_a_state_with_a_limit_only() {
    // state -> state: no exit
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    let t0 = tb.t + 100 * tb.period;
    tb.at(t0);
    tb.m.power_down = 2;
    tb.step();
    tb.at(t0 + pipe71::time::ms(5));
    tb.pulse();
    tb.step();
    tb.step();
    tb.clean();
    // a state the datasheet gives no limit for (sata_exit = 0)
    let mut tb = Tb::up_cfg(Mode::Sata, Arch::SerDes, |tb| tb.chk.cfg.n_power_states = 16);
    tb.power(6, 1);
    let t1 = tb.t + 100 * tb.period;
    tb.at(t1);
    tb.m.power_down = 0;
    tb.step();
    tb.at(t1 + pipe71::time::ms(1));
    tb.pulse();
    tb.step();
    tb.step();
    tb.clean();
    // the highest state number indexes the table correctly
    let mut tb = Tb::up_cfg(Mode::Sata, Arch::SerDes, |tb| {
        tb.chk.cfg.n_power_states = 16;
        tb.chk.cfg.sata_exit[15] = us(10);
        tb.chk.cfg.sata_exit[14] = 0;
    });
    tb.power(15, 1);
    let t2 = tb.t + 100 * tb.period;
    tb.at(t2);
    tb.m.power_down = 0;
    tb.step();
    tb.at(t2 + us(20));
    tb.pulse();
    tb.step();
    tb.step();
    tb.only("P71-PWR-10");
}

// ---------------------------------------------------------------- LFPS (section 8.10, 8.13; Table 7-23, Table 6-5 sheet 7)
fn lfps(tb: &mut Tb, lead: u64) {
    let t1 = tb.t;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(t1 + lead);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.at(t1 + lead + us(1));
    tb.m.tx_elec_idle = 1;
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.at(t1 + lead + us(1) + ns(300));
    tb.m.tx_elec_idle = 0;
    tb.step();
}

#[test]
fn the_mac_lfps_protocol_is_for_usb4_and_displayport_in_p0_with_mac_transmit_lfps_set() {
    // USB: the PHY transmits LFPS (section 8.9), the announce rules do not apply
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02);
    tb.at(tb.t + us(20));
    lfps(&mut tb, ns(20));
    tb.clean();
    // USB4 outside P0
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.write(0x800, 0x02);
    tb.at(tb.t + us(20));
    lfps(&mut tb, ns(20));
    assert!(!tb.ids().contains(&"P71-LFPS-01"), "{:?}", tb.ids());
    // USB4 P0 with the other bit of the register (EncodeDecodeBypass) set: the PHY transmits LFPS
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x01);
    tb.at(tb.t + us(20));
    lfps(&mut tb, ns(20));
    tb.clean();
}

#[test]
fn lfps_without_the_announcement_is_a_lead_error() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02);
    tb.at(tb.t + us(20));
    tb.m.tx_elec_idle = 0;
    tb.step(); // high-speed data
    tb.m.tx_detect_rx = true; // TxDetectRx with TxElecIdle low: no announce
    tb.step();
    tb.m.tx_elec_idle = 1;
    tb.step();
    tb.m.tx_elec_idle = 0; // LFPS starts with TxDetectRx still high
    tb.step();
    tb.only("P71-LFPS-01");
}

fn usb4_rx_lfps(pd: u8) -> Tb {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    if pd != 1 {
        tb.power(pd, 1);
    }
    let t0 = tb.t;
    tb.e.line_rx_lfps = true;
    tb.step();
    tb.at(t0 + ns(500));
    tb.step();
    tb
}

#[test]
fn usb4_lfps_is_reflected_in_p0_p1_p2_p4_and_not_asked_in_p3_p0tx() {
    for pd in [0u8, 1, 2, 4] {
        usb4_rx_lfps(pd).only("P71-LFPS-04");
    }
    for pd in [3u8, 5] {
        usb4_rx_lfps(pd).clean();
    }
    // USB has its own rules (U3-PIPE-7)
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    let t0 = tb.t;
    tb.e.line_rx_lfps = true;
    tb.step();
    tb.at(t0 + ns(500));
    tb.step();
    tb.clean();
}

#[test]
fn rx_ei_detect_disable_forces_idle_with_one_cycle_of_grace_and_the_end_of_lfps_is_reflected_in_120_ns() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.m.rx_ei_detect_disable = true;
    tb.p.rx_elec_idle = false;
    tb.step();
    tb.p.rx_elec_idle = true;
    tb.run(2);
    tb.clean();
    // the end of an LFPS burst: RxElecIdle must come back within 120 ns
    let end = |late: u64| {
        let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
        let t0 = tb.t;
        tb.e.line_rx_lfps = true;
        tb.p.rx_elec_idle = false;
        tb.step();
        tb.at(t0 + ns(300));
        tb.e.line_rx_lfps = false;
        tb.step();
        tb.at(t0 + ns(300) + ns(120) + late);
        tb.step();
        tb
    };
    end(0).clean();
    end(1).only("P71-LFPS-04");
}

// ---------------------------------------------------------------- SerDes TxElecIdle in low power (section 8.23: per bit in P0 and P0s only)
fn pcie80() -> Tb {
    let tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 1;
        tb.m.width = 3;
        tb.m.rx_width = 3;
        tb.m.pclk_rate = 0;
        tb.e.pclk_hz = 62_500_000;
        tb.period = 16_000;
        tb.idle_val = 0xf;
    });
    tb.clean();
    tb
}

#[test]
fn txelecidle_bits_are_independent_in_p0_and_p0s_and_equal_in_p1() {
    // P0s: the bits are judged one by one (an entry pattern is fine for SDS-04); bit 0 low is a Table 8-5 violation of its own, nothing else
    let mut tb = pcie80();
    tb.power(0, 1);
    tb.power(1, 1);
    tb.m.tx_elec_idle = 0b0000;
    tb.step();
    tb.m.tx_elec_idle = 0b1110;
    tb.step();
    tb.only("P71-PWR-04");
    let mut tb = pcie80();
    tb.m.tx_elec_idle = 0b0001; // P1: all bits the same value
    tb.step();
    tb.only("P71-SDS-04");
    // while the PowerDown request is open nothing is judged
    let mut tb = pcie80();
    tb.power(0, 1);
    tb.m.power_down = 2;
    tb.step();
    tb.m.tx_elec_idle = 0b0101;
    tb.step();
    tb.clean();
}

// ---------------------------------------------------------------- NELB handshake and the response bounds (section 8.34.2)
#[test]
fn nothing_but_electrical_idle_and_detect_may_happen_between_the_nelb_control_and_status() {
    let go = |f: fn(&mut Tb)| {
        let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
        tb.write(0x801, 0x80);
        f(&mut tb);
        tb.step();
        tb
    };
    go(|tb| tb.m.power_down = 0).only("P71-NELB-01");
    go(|tb| tb.m.tx_elec_idle = 0).ids().contains(&"P71-NELB-01").then_some(()).expect("TxElecIdle deasserted in the handshake");
    // asserting idle or dropping TxDetectRx is not an operation
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.idle_val = 1);
    tb.write(0x801, 0x80);
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.clean();
}

#[test]
fn lane_ready_and_nelb_status_have_a_bound_to_the_picosecond() {
    // Ready never written: allowed up to 10 us after the Enable write, not one picosecond longer
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x40a, 0);
    let tc = tb.commit_m2p;
    tb.at(tc + us(10));
    tb.step();
    tb.clean();
    tb.at(tc + us(10) + 1);
    tb.step();
    tb.only("P71-PAIR-03");
    // NELB Status never written
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    let tc = tb.commit_m2p;
    tb.at(tc + us(10));
    tb.step();
    tb.clean();
    tb.at(tc + us(10) + 1);
    tb.step();
    tb.only("P71-NELB-05");
}
