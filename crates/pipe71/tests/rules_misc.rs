// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Near-end loopback (P71-NELB-*), pair switching (P71-PAIR-*), USB 10 GT/s block cadence (P71-DV-*), PCLK and synchronous timing (P71-CLK-*), message bus (P71-MB-*).
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::mbus::{encode, Txn};
use pipe71::time::{ns, us, Ps};
use pipe71::{Arch, Mode};

// ---------------------------------------------------------------- NELB
/// A P2M committed write whose last byte lands at `t_last`, acknowledged by the MAC afterwards.
fn p2m_write_at(tb: &mut Tb, addr: u16, data: u8, t_last: Ps) {
    let bytes = encode(Txn::WriteCommitted { addr, data });
    let per = tb.period;
    for (i, b) in bytes.iter().enumerate() {
        tb.at(t_last - (bytes.len() - 1 - i) as u64 * per);
        tb.p.p2m = *b;
        tb.step();
    }
    tb.p.p2m = 0;
    tb.step();
    tb.m2p(Txn::WriteAck);
}

fn nelb_enabled(mode: Mode) -> Tb {
    let mut tb = Tb::up(mode, Arch::SerDes);
    tb.p.power_present = true;
    tb.write(0x801, 0x80 | 1);
    tb.phy_write(0x800, 1);
    tb.step();
    tb.clean();
    tb
}

#[test]
fn nelb01_negative_control_written_in_p0() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x801, 0x80);
    tb.only("P71-NELB-01");
}

#[test]
fn nelb01_at_limit_full_entry_and_exit_handshake_in_p1() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.power(0, 1); // NELB on: training may start
    tb.power(2, 1);
    tb.write(0x801, 0x00);
    tb.phy_write(0x800, 0);
    tb.power(0, 1);
    tb.clean();
}

#[test]
fn nelb01_exact_detect_before_the_status_and_in_the_status_cycle() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-NELB-01");
    // the cycle the status write completes is still too early for the MAC
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    let bytes = encode(Txn::WriteCommitted { addr: 0x800, data: 1 });
    tb.p.p2m = bytes[0];
    tb.step();
    tb.p.p2m = bytes[1];
    tb.step();
    tb.p.p2m = bytes[2];
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-NELB-01");
}

#[test]
fn nelb02_negative_position_changed_while_on() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.write(0x801, 0x80 | 3);
    tb.only("P71-NELB-02");
}

#[test]
fn nelb02_at_limit_same_position_rewritten() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.write(0x801, 0x80 | 1);
    tb.clean();
}

#[test]
fn nelb02_exact_position_change_after_exit_is_fine() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.write(0x801, 0x00 | 3);
    tb.phy_write(0x800, 0);
    tb.write(0x801, 0x80 | 3);
    tb.phy_write(0x800, 1);
    tb.clean();
}

#[test]
fn nelb03_negative_eidetect_disable_in_nelb() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.m.rx_ei_detect_disable = true;
    tb.step();
    tb.only("P71-NELB-03");
}

#[test]
fn nelb03_at_limit_the_same_controls_outside_nelb() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.rx_ei_detect_disable = true;
    tb.m.async_power_change_ack = true;
    tb.step();
    tb.clean();
}

#[test]
fn nelb03_exact_follower_loopback_and_async_ack() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.m.async_power_change_ack = true;
    tb.step();
    tb.only("P71-NELB-03");
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    let ids = tb.ids();
    assert!(ids.contains(&"P71-NELB-03"), "{ids:?}");
}

#[test]
fn nelb04_negative_detect_result_against_rx_termination() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.m.rx_termination = false;
    tb.e.far_end = true; // irrelevant in NELB
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.step();
    tb.only("P71-NELB-04");
}

#[test]
fn nelb04_at_limit_result_follows_the_termination() {
    let mut tb = nelb_enabled(Mode::Pcie);
    tb.m.rx_termination = true;
    tb.e.far_end = false;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.step();
    tb.clean();
}

#[test]
fn nelb04_exact_power_present_low_in_usb_nelb() {
    let mut tb = nelb_enabled(Mode::Usb);
    tb.p.power_present = false;
    tb.step();
    tb.only("P71-NELB-04");
}

#[test]
fn nelb05_negative_status_without_control() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.phy_write(0x800, 1);
    tb.only("P71-NELB-05");
}

#[test]
fn nelb05_at_limit_error_answer_to_an_unsupported_position() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80 | 6);
    tb.phy_write(0x800, 2); // NELB Error, state 0
    tb.clean();
}

#[test]
fn nelb05_exact_wrong_state_and_ps_exact_response_time() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    tb.phy_write(0x800, 0);
    tb.only("P71-NELB-05");
    // control commit at tc; status commit at tc + 10 us: allowed; one ps later: not
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    let tc = tb.commit_m2p;
    p2m_write_at(&mut tb, 0x800, 1, tc + us(10));
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x801, 0x80);
    let tc = tb.commit_m2p;
    p2m_write_at(&mut tb, 0x800, 1, tc + us(10) + 1);
    tb.only("P71-NELB-05");
}

// ---------------------------------------------------------------- PAIR
fn usb4_p0() -> Tb {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.clean();
    tb
}

#[test]
fn pair01_negative_tx_lane_enable_while_transmitting() {
    let mut tb = usb4_p0();
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.write(0x40a, 0);
    tb.only("P71-PAIR-01");
}

#[test]
fn pair01_at_limit_enable_changed_with_tx_elec_idle() {
    let mut tb = usb4_p0();
    tb.write(0x40a, 0);
    tb.phy_write(0x40a, 0);
    tb.clean();
}

#[test]
fn pair01_exact_one_cycle_after_idle_deasserts_is_a_violation() {
    let mut tb = usb4_p0();
    tb.m.tx_elec_idle = 0;
    tb.step();
    // the write completes while TxElecIdle is already low
    tb.write(0x40a, 0);
    tb.only("P71-PAIR-01");
}

/// Transmitter off, receiver on: the starting point of a Tx -> Rx / Rx -> Tx switch.
fn tx_off() -> Tb {
    let mut tb = usb4_p0();
    tb.write(0x40a, 0);
    tb.phy_write(0x40a, 0);
    tb
}

#[test]
fn pair02_negative_tx_enabled_before_rx_reported_off() {
    let mut tb = tx_off();
    tb.write(0x009, 0); // RxLaneEnable = 0
    tb.write(0x40a, 1); // TxLaneEnable = 1 before RxLaneReady = 0
    tb.only("P71-PAIR-02");
}

#[test]
fn pair02_at_limit_tx_enabled_after_rx_ready_cleared() {
    let mut tb = tx_off();
    tb.write(0x009, 0);
    tb.phy_write(0x010, 0);
    tb.write(0x40a, 1);
    tb.phy_write(0x40a, 1);
    tb.clean();
}

#[test]
fn pair02_exact_the_other_direction() {
    let mut tb = tx_off();
    tb.write(0x009, 0);
    tb.phy_write(0x010, 0);
    tb.write(0x40a, 1);
    tb.phy_write(0x40a, 1);
    tb.write(0x40a, 0);
    tb.write(0x009, 1); // RxLaneEnable = 1 before TxLaneReady = 0
    tb.only("P71-PAIR-02");
}

#[test]
fn pair03_negative_ready_without_enable() {
    let mut tb = usb4_p0();
    tb.phy_write(0x010, 0);
    tb.only("P71-PAIR-03");
}

#[test]
fn pair03_at_limit_ready_follows_enable() {
    let mut tb = usb4_p0();
    tb.write(0x009, 0);
    tb.phy_write(0x010, 0);
    tb.clean();
}

#[test]
fn pair03_exact_wrong_value_and_ps_exact_response_time() {
    let mut tb = usb4_p0();
    tb.write(0x009, 0);
    tb.phy_write(0x010, 1);
    tb.only("P71-PAIR-03");
    let mut tb = usb4_p0();
    tb.write(0x009, 0);
    let te = tb.commit_m2p;
    p2m_write_at(&mut tb, 0x010, 0, te + us(10));
    tb.clean();
    let mut tb = usb4_p0();
    tb.write(0x009, 0);
    let te = tb.commit_m2p;
    p2m_write_at(&mut tb, 0x010, 0, te + us(10) + 1);
    tb.only("P71-PAIR-03");
}

// ---------------------------------------------------------------- DV (USB 10 GT/s, original PIPE)
fn usb10(width: u8, pclk_rate: u8, hz: u64) -> Tb {
    let mut tb = Tb::up_cfg(Mode::Usb, Arch::Original, |tb| {
        tb.m.rate = 1;
        tb.m.width = width;
        tb.m.pclk_rate = pclk_rate;
        tb.e.pclk_hz = hz;
    });
    tb.power(0, 1);
    tb.clean();
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb
}

/// One 16-byte block of `words` cycles; the first carries TxStartBlock.
fn tx_block(tb: &mut Tb, words: u32) {
    for i in 0..words {
        tb.m.tx_start_block = i == 0;
        tb.step();
    }
    tb.m.tx_start_block = false;
}

fn tx_gap(tb: &mut Tb) {
    tb.m.tx_data_valid = false;
    tb.step();
    tb.m.tx_data_valid = true;
}

#[test]
fn dv01_negative_gap_after_one_block_8_bit() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    tx_block(&mut tb, 16);
    tx_gap(&mut tb);
    tb.only("P71-DV-01");
}

#[test]
fn dv01_at_limit_gap_every_second_block_8_bit_and_every_fourth_16_bit() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    for _ in 0..3 {
        tx_block(&mut tb, 16);
        tx_block(&mut tb, 16);
        tx_gap(&mut tb);
    }
    tb.clean();
    let mut tb = usb10(1, 4, 625_000_000);
    for _ in 0..2 {
        for _ in 0..4 {
            tx_block(&mut tb, 8);
        }
        tx_gap(&mut tb);
    }
    tb.clean();
}

#[test]
fn dv01_exact_third_block_without_a_gap_and_a_second_gap_cycle() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    tx_block(&mut tb, 16);
    tx_block(&mut tb, 16);
    tx_block(&mut tb, 16);
    tb.only("P71-DV-01");
    let mut tb = usb10(0, 5, 1_250_000_000);
    tx_block(&mut tb, 16);
    tx_block(&mut tb, 16);
    tx_gap(&mut tb);
    tx_gap(&mut tb);
    tb.only("P71-DV-01");
}

fn rx_block(tb: &mut Tb, words: u32) {
    for i in 0..words {
        tb.p.rx_valid = true;
        tb.p.rx_start_block = i == 0;
        tb.step();
    }
    tb.p.rx_start_block = false;
}

fn rx_gap(tb: &mut Tb) {
    tb.p.rx_data_valid = false;
    tb.step();
    tb.p.rx_data_valid = true;
}

#[test]
fn dv02_negative_receive_gap_after_one_block() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    rx_block(&mut tb, 16);
    rx_gap(&mut tb);
    tb.only("P71-DV-02");
}

#[test]
fn dv02_at_limit_every_second_block_and_a_32_bit_interface_every_eighth() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    rx_block(&mut tb, 16);
    rx_block(&mut tb, 16);
    rx_gap(&mut tb);
    rx_block(&mut tb, 16);
    rx_block(&mut tb, 16);
    rx_gap(&mut tb);
    tb.clean();
    let mut tb = usb10(2, 2, 312_500_000);
    for _ in 0..8 {
        rx_block(&mut tb, 4);
    }
    rx_gap(&mut tb);
    tb.clean();
}

#[test]
fn dv02_exact_missing_gap_and_the_tx_rule_does_not_fire() {
    let mut tb = usb10(0, 5, 1_250_000_000);
    rx_block(&mut tb, 16);
    rx_block(&mut tb, 16);
    rx_block(&mut tb, 16);
    tb.only("P71-DV-02");
}

// ---------------------------------------------------------------- CLK
#[test]
fn clk01_negative_pclk_above_the_maximum() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.max_pclk_hz = 250_000_000);
    tb.e.pclk_hz = 251_000_000;
    tb.step();
    tb.only("P71-CLK-01");
}

#[test]
fn clk01_at_limit_exactly_the_maximum() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.max_pclk_hz = 250_000_000);
    tb.run(3);
    tb.clean();
}

#[test]
fn clk01_exact_one_hz_over() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.max_pclk_hz = 250_000_000);
    tb.e.pclk_hz = 250_000_001;
    tb.step();
    tb.only("P71-CLK-01");
}

#[test]
fn clk02_negative_pclk_stopped_too_long_during_a_rate_change() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.pclk_stop_max = us(2));
    tb.e.pclk_hz = 0;
    let t0 = tb.t;
    tb.step();
    tb.e.pclk_hz = 250_000_000;
    tb.at(t0 + us(3));
    tb.step();
    tb.only("P71-CLK-02");
}

#[test]
fn clk02_at_limit_stopped_exactly_the_bound_and_stops_in_a_pclk_less_state_are_free() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.pclk_stop_max = us(2));
    tb.e.pclk_hz = 0;
    let t0 = tb.t;
    tb.step();
    tb.e.pclk_hz = 250_000_000;
    tb.at(t0 + us(2));
    tb.step();
    tb.clean();
    let mut tb = Tb::up_cfg(Mode::Usb, Arch::SerDes, |tb| tb.chk.cfg.pclk_stop_max = us(2));
    tb.m.power_down = 3;
    tb.step();
    tb.p.phy_status = true;
    tb.step();
    tb.p.phy_status = false;
    tb.step();
    tb.m.power_down = 2; // (the P3 -> P2 request; PCLK off for 10 us meanwhile)
    tb.e.pclk_hz = 0;
    let t1 = tb.t;
    tb.step();
    tb.e.pclk_hz = 500_000_000;
    tb.at(t1 + us(10));
    tb.step();
    let ids = tb.ids();
    assert!(!ids.contains(&"P71-CLK-02"), "{ids:?}");
}

#[test]
fn clk02_ps_exact_one_ps_over() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.pclk_stop_max = us(2));
    tb.e.pclk_hz = 0;
    let t0 = tb.t;
    tb.step();
    tb.e.pclk_hz = 250_000_000;
    tb.at(t0 + us(2) + 1);
    tb.step();
    tb.only("P71-CLK-02");
}

#[test]
fn clk03_negative_output_valid_after_half_the_cycle() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.out_change_ps = 2000; // 250 MHz: 4000 ps cycle
    tb.step();
    tb.only("P71-CLK-03");
}

#[test]
fn clk03_at_limit_exactly_25_percent() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.out_change_ps = 1000;
    tb.step();
    tb.clean();
}

#[test]
fn clk03_ps_exact_non_integer_period_421_875_mhz() {
    // period 2370.37 ps: 25% = 592.59 ps
    let mk = |out: u64| {
        let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
        tb.e.pclk_hz = 421_875_000;
        tb.e.out_change_ps = out;
        tb.step();
        tb
    };
    mk(592).clean();
    mk(593).only("P71-CLK-03");
}

#[test]
fn clk04_negative_input_arrives_in_the_last_10_percent() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.in_change_ps = 3600;
    tb.step();
    tb.only("P71-CLK-04");
}

#[test]
fn clk04_at_limit_exactly_75_percent() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.in_change_ps = 3000;
    tb.step();
    tb.clean();
}

#[test]
fn clk04_ps_exact_one_ps_late() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.e.in_change_ps = 3001;
    tb.step();
    tb.only("P71-CLK-04");
}

// ---------------------------------------------------------------- MB
#[test]
fn mb01_negative_reserved_command() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.m2p = 0x60;
    tb.step();
    tb.m.m2p = 0;
    tb.step();
    tb.only("P71-MB-01");
}

#[test]
fn mb01_at_limit_next_write_the_cycle_after_the_ack() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.write(0x800, 0);
    tb.write(0x800, 0);
    tb.clean();
}

#[test]
fn mb01_exact_second_write_starts_in_the_ack_cycle_or_before_it() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    let w = encode(Txn::WriteCommitted { addr: 0x800, data: 0 });
    for b in &w {
        tb.m.m2p = *b;
        tb.step();
    }
    // the PHY's ack and the next write's first byte in the same cycle
    tb.p.p2m = encode(Txn::WriteAck)[0];
    tb.m.m2p = w[0];
    tb.step();
    tb.only("P71-MB-01");
}

#[allow(dead_code)]
fn ns_unused() -> Ps {
    ns(1)
}
