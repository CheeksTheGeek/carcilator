// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Power-state, receiver-detect and rate-change rules: P71-PWR-01..10, P71-DET-01..02, P71-RATE-01..07.
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::time::{ms, us};
use pipe71::{Arch, Mode};

// ---------------------------------------------------------------- PWR-01
#[test]
fn pwr01_negative_usb4_state_6() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(6, 1);
    tb.only("P71-PWR-01");
}

#[test]
fn pwr01_at_limit_usb4_p0tx_is_state_5() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(5, 1);
    tb.clean();
}

#[test]
fn pwr01_exact_phy_specific_states_follow_the_phy_count() {
    let mut tb = Tb::up_cfg(Mode::Usb4, Arch::SerDes, |tb| tb.chk.cfg.n_power_states = 8);
    tb.power(7, 1);
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.power(4, 1);
    tb.only("P71-PWR-01");
}

// ---------------------------------------------------------------- PWR-02
#[test]
fn pwr02_negative_pcie_p1_to_p2() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(3, 1);
    tb.only("P71-PWR-02");
}

#[test]
fn pwr02_at_limit_pcie_p0_to_p2_and_back() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.power(3, 1);
    tb.power(0, 1);
    tb.power(1, 1);
    tb.clean();
}

#[test]
fn pwr02_exact_usb_p2_to_p1_and_p3_to_p1() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(1, 1);
    tb.only("P71-PWR-02");
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(3, 1);
    tb.power(2, 1);
    tb.power(3, 1);
    tb.clean();
    tb.power(1, 1);
    tb.only("P71-PWR-02");
}

// ---------------------------------------------------------------- PWR-03
fn usb_p0() -> Tb {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.clean();
    tb
}

#[test]
fn pwr03_negative_second_power_change_before_status() {
    let mut tb = usb_p0();
    tb.m.power_down = 3;
    tb.step();
    tb.m.power_down = 2;
    tb.step();
    tb.only("P71-PWR-03");
}

#[test]
fn pwr03_at_limit_change_in_the_cycle_after_status() {
    let mut tb = usb_p0();
    tb.m.power_down = 3;
    tb.step();
    tb.pulse();
    tb.m.power_down = 2;
    tb.step();
    tb.clean();
}

#[test]
fn pwr03_exact_change_in_the_status_cycle_and_idle_drop_at_the_change_edge() {
    let mut tb = usb_p0();
    tb.m.power_down = 1;
    tb.step();
    tb.m.power_down = 2;
    tb.p.phy_status = true;
    tb.step();
    tb.only("P71-PWR-03");
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.m.power_down = 0;
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-PWR-03");
}

// ---------------------------------------------------------------- PWR-04
#[test]
fn pwr04_negative_usb4_p1_with_transmitter_active() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-PWR-04");
}

#[test]
fn pwr04_at_limit_p0_transmits_and_usb_p1_may_signal_lfps() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.clean();
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.power(1, 1);
    tb.m.tx_elec_idle = 0; // USB P1: LFPS
    tb.step();
    tb.clean();
}

#[test]
fn pwr04_exact_pcie_p0s_and_usb_p2() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.power(1, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-PWR-04");
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-PWR-04");
    // PCIe P2 with TxElecIdle low is a beacon (Table 8-5)
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.power(3, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.clean();
}

// ---------------------------------------------------------------- PWR-05
#[test]
fn pwr05_negative_usb4_detect_in_p2() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(2, 1);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-PWR-05");
}

#[test]
fn pwr05_at_limit_detect_pin_in_p0_is_the_lfps_announce() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.clean();
}

#[test]
fn pwr05_exact_dp_p3_and_not_p1() {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.power(3, 1);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-PWR-05");
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.clean();
}

// ---------------------------------------------------------------- PWR-06
#[test]
fn pwr06_negative_sata_off_to_off() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(3, 1);
    tb.power(4, 1);
    tb.only("P71-PWR-06");
}

#[test]
fn pwr06_at_limit_sata_off_to_on_and_on_to_off() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(3, 1);
    tb.power(1, 1);
    tb.power(4, 1);
    tb.power(0, 1);
    tb.clean();
}

#[test]
fn pwr06_exact_both_directions() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(4, 1);
    tb.power(3, 1);
    tb.only("P71-PWR-06");
}

// ---------------------------------------------------------------- PWR-07
#[test]
fn pwr07_negative_status_without_a_request() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.pulse();
    tb.step();
    tb.only("P71-PWR-07");
}

#[test]
fn pwr07_at_limit_pulse_in_one_cycle_and_a_held_status_into_a_pclk_less_state() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 3);
    tb.clean();
    // USB P3 has no PCLK: PhyStatus may stay asserted until PCLK is off (section 8.3.2)
    tb.m.power_down = 3;
    tb.step();
    tb.p.phy_status = true;
    tb.run(3);
    tb.p.phy_status = false;
    tb.step();
    tb.clean();
}

#[test]
fn pwr07_exact_two_cycle_pulse_for_a_state_with_pclk() {
    let mut tb = usb_p0();
    tb.m.power_down = 1;
    tb.step();
    tb.p.phy_status = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.step();
    tb.only("P71-PWR-07");
}

#[test]
fn pwr07_ps_exact_answer_bound() {
    let mut tb = Tb::up_cfg(Mode::Usb, Arch::SerDes, |tb| tb.chk.cfg.phy_wait_max = us(1));
    let t0 = tb.t;
    tb.m.power_down = 0;
    tb.step();
    tb.at(t0 + us(1));
    tb.step();
    tb.clean();
    tb.at(t0 + us(1) + 1);
    tb.step();
    tb.only("P71-PWR-07");
}

// ---------------------------------------------------------------- PWR-08
#[test]
fn pwr08_negative_pclk_gone_before_status() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.m.power_down = 3;
    tb.step();
    tb.e.pclk_hz = 0;
    tb.pulse();
    tb.only("P71-PWR-08");
}

#[test]
fn pwr08_at_limit_pclk_runs_one_cycle_after_status() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.m.power_down = 3;
    tb.step();
    tb.p.phy_status = true;
    tb.step();
    tb.step(); // PCLK still on in the cycle after PhyStatus asserted
    tb.e.pclk_hz = 0;
    tb.run(2);
    tb.p.phy_status = false;
    tb.step();
    tb.clean();
}

#[test]
fn pwr08_exact_pclk_stops_the_cycle_after_status() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.m.power_down = 3;
    tb.step();
    tb.p.phy_status = true;
    tb.step();
    tb.e.pclk_hz = 0;
    tb.step();
    tb.only("P71-PWR-08");
}

// ---------------------------------------------------------------- PWR-09 (USB4 / DisplayPort total latency, entry + exit)
fn total_latency(mode: Mode, pd: u8, entry: u64, exit: u64) -> Tb {
    let mut tb = Tb::up(mode, Arch::SerDes);
    let per = tb.period;
    tb.power(0, 1);
    tb.clean();
    let t0 = tb.t + 10 * per;
    // enter state `pd`: PhyStatus `entry` ps after the change
    tb.at(t0);
    tb.m.power_down = pd;
    tb.step();
    tb.at(t0 + entry);
    tb.p.phy_status = true;
    tb.step();
    tb.p.phy_status = false;
    tb.step();
    // exit
    let t1 = tb.t + 100 * per;
    tb.at(t1);
    tb.m.power_down = 0;
    tb.step();
    tb.at(t1 + exit);
    tb.p.phy_status = true;
    tb.step();
    tb.p.phy_status = false;
    tb.step();
    tb
}

#[test]
fn pwr09_negative_usb4_p1_takes_15_us() {
    total_latency(Mode::Usb4, 1, us(5), us(10)).only("P71-PWR-09");
}

#[test]
fn pwr09_at_limit_usb4_p1_exactly_10_us_and_dp_p4_150_us() {
    total_latency(Mode::Usb4, 1, us(4), us(6)).clean();
    total_latency(Mode::Dp, 4, us(100), us(50)).clean();
}

#[test]
fn pwr09_ps_exact_one_ps_over() {
    total_latency(Mode::Usb4, 2, us(10), us(15) + 1).only("P71-PWR-09");
    total_latency(Mode::Usb4, 2, us(10), us(15)).clean();
    total_latency(Mode::Usb4, 3, ms(1) - us(500), us(500)).clean();
    total_latency(Mode::Usb4, 3, ms(1) - us(500), us(500) + 1).only("P71-PWR-09");
}

// ---------------------------------------------------------------- PWR-10 (SATA exit latency, to the PhyStatus deassertion)
fn sata_exit(pd: u8, exit: u64) -> Tb {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    let per = tb.period;
    if pd != 1 {
        tb.power(pd, 1);
    }
    tb.clean();
    let t0 = tb.t + 10 * per;
    tb.at(t0);
    tb.m.power_down = 0;
    tb.step();
    tb.at(t0 + exit - per);
    tb.p.phy_status = true;
    tb.step();
    tb.p.phy_status = false;
    tb.step(); // the deassertion is seen at t0 + exit
    tb.step();
    tb
}

#[test]
fn pwr10_negative_sata_state_2_takes_20_us() {
    sata_exit(2, us(20)).only("P71-PWR-10");
}

#[test]
fn pwr10_at_limit_sata_300_us_class_and_10_ms_class() {
    sata_exit(1, us(299)).clean();
    sata_exit(4, ms(9)).clean();
}

#[test]
fn pwr10_ps_exact_limit_is_exclusive() {
    let per = Tb::new(Mode::Sata, Arch::SerDes).period;
    // the PhyStatus deassertion is seen one PCLK after the cycle it was last high: exit = t0 + (exit - per) + per
    sata_exit(2, us(10) - 1).clean();
    sata_exit(2, us(10)).only("P71-PWR-10");
    let _ = per;
}

// ---------------------------------------------------------------- DET-01 / DET-02 (receiver detect)
fn detect(tb: &mut Tb, status: u8, far_end: bool) {
    tb.e.far_end = far_end;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.run(2);
    tb.p.rx_status = status;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.step();
    tb.m.tx_detect_rx = false;
    tb.step();
}

#[test]
fn det01_negative_present_receiver_reported_absent() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    detect(&mut tb, 0, true);
    tb.only("P71-DET-01");
}

#[test]
fn det01_at_limit_absent_and_present_answered_correctly() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    detect(&mut tb, 0, false);
    detect(&mut tb, 3, true);
    tb.clean();
}

#[test]
fn det01_exact_absent_receiver_reported_present_and_usb_p3() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    detect(&mut tb, 3, false);
    tb.only("P71-DET-01");
}

#[test]
fn det02_negative_detect_dropped_before_status() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.only("P71-DET-02");
}

#[test]
fn det02_at_limit_detect_dropped_the_cycle_after_status() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.clean();
}

#[test]
fn det02_exact_power_change_with_detect_still_asserted() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.step();
    tb.m.power_down = 0;
    tb.step();
    tb.only("P71-DET-02");
}

// ---------------------------------------------------------------- RATE-01
fn pcie_p0() -> Tb {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.clean();
    tb
}

#[test]
fn rate01_negative_pcie_p0_transmitting() {
    let mut tb = pcie_p0();
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.only("P71-RATE-01");
}

#[test]
fn rate01_at_limit_pcie_p0_idle_standby_and_p1_without_standby() {
    let mut tb = pcie_p0();
    tb.rate_change(1, 0, 3, 500_000_000);
    tb.clean();
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.rx_standby = false;
    tb.rate_change(1, 0, 3, 500_000_000);
    tb.clean();
}

#[test]
fn rate01_exact_pcie_p0_without_standby_usb_p1_sata_pclk_less() {
    let mut tb = pcie_p0();
    tb.m.rx_standby = false;
    tb.step();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.only("P71-RATE-01");
    // USB: P0 or P2, never P1 (section 8.4.2)
    let mut tb = usb_p0();
    tb.power(1, 1);
    tb.m.rate = 1;
    tb.m.width = 2;
    tb.m.rx_width = 2;
    tb.m.pclk_rate = 2;
    tb.step();
    tb.only("P71-RATE-01");
    // SATA: not in a state without PCLK
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(3, 1);
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.only("P71-RATE-01");
}

// ---------------------------------------------------------------- RATE-02
fn usb_orig() -> Tb {
    Tb::up(Mode::Usb, Arch::Original)
}

#[test]
fn rate02_negative_width_alone() {
    let mut tb = usb_orig();
    tb.m.width = 1;
    tb.step();
    tb.only("P71-RATE-02");
}

#[test]
fn rate02_at_limit_width_and_pclk_rate_together() {
    let mut tb = usb_orig();
    tb.rate_change(0, 1, 1, 250_000_000);
    tb.clean();
}

#[test]
fn rate02_exact_pclk_rate_alone_and_other_modes_are_free() {
    let mut tb = usb_orig();
    tb.m.pclk_rate = 1; // 250 MHz x 8 bit at 5 GT/s: does not carry the rate either, but it is one change; keep the bandwidth: width stays
    tb.step();
    let ids = tb.ids();
    assert!(ids.contains(&"P71-RATE-02"), "{ids:?}");
    // the rule is USB mode only: the same single change in SATA original architecture is not RATE-02
    let mut tb = Tb::up_cfg(Mode::Sata, Arch::Original, |tb| tb.m.pclk_rate = 3);
    tb.e.pclk_hz = 300_000_000;
    tb.m.pclk_rate = 2;
    tb.step();
    assert!(!tb.ids().contains(&"P71-RATE-02"));
}

// ---------------------------------------------------------------- RATE-03
#[test]
fn rate03_negative_idle_dropped_before_status() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-RATE-03");
}

#[test]
fn rate03_at_limit_idle_dropped_the_cycle_after_status() {
    let mut tb = pcie_p0();
    tb.rate_change(1, 0, 3, 500_000_000);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.clean();
}

#[test]
fn rate03_exact_idle_dropped_in_the_status_cycle_and_a_second_rate_change() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.p.pclk_change_ok = false;
    tb.p.phy_status = true;
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-RATE-03");
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.m.rate = 2;
    tb.step();
    tb.only("P71-RATE-03");
}

// ---------------------------------------------------------------- RATE-04
#[test]
fn rate04_negative_rate_and_power_at_one_edge() {
    let mut tb = pcie_p0();
    tb.m.power_down = 2;
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.only("P71-RATE-04");
}

#[test]
fn rate04_at_limit_phy_that_supports_the_combination() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.simul_rate_power = true);
    tb.power(0, 1);
    tb.m.power_down = 2;
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.phy_status = true;
    tb.step();
    tb.p.phy_status = false;
    tb.step();
    tb.clean();
}

#[test]
fn rate04_exact_rate_one_cycle_before_the_power_change_is_not_simultaneous() {
    let mut tb = pcie_p0();
    tb.rate_change(1, 0, 3, 500_000_000);
    tb.power(2, 1);
    tb.clean();
}

// ---------------------------------------------------------------- RATE-05 / RATE-06 / RATE-07
#[test]
fn rate05_negative_ok_without_a_request() {
    let mut tb = pcie_p0();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.only("P71-RATE-05");
}

#[test]
fn rate05_at_limit_rate_only_change_without_handshake_when_optional() {
    // original architecture, 500 MHz x 8 bit: 2.5 GT/s is 1 in 2, 5.0 GT/s every cycle; only Rate changes (Table 8-3: optional)
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::Original, |tb| {
        tb.m.pclk_rate = 3;
        tb.e.pclk_hz = 500_000_000;
        tb.period = 2000;
    });
    tb.m.rate = 1;
    tb.step();
    tb.run(2);
    tb.pulse();
    tb.step();
    tb.clean();
}

#[test]
fn rate05_exact_pclk_rate_change_without_handshake_and_ok_held_after_status() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.pulse();
    tb.step();
    tb.only("P71-RATE-05");
    // the handshake is required for every rate change when the PHY says so
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::Original, |tb| {
        tb.m.pclk_rate = 3;
        tb.e.pclk_hz = 500_000_000;
        tb.chk.cfg.handshake_always = true;
    });
    tb.m.rate = 1;
    tb.step();
    tb.pulse();
    tb.step();
    tb.only("P71-RATE-05");
    // Ok still high in the cycle after the PhyStatus pulse
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.pulse();
    tb.step(); // Ok still 1
    tb.only("P71-RATE-05");
}

#[test]
fn rate06_negative_ack_without_ok() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.only("P71-RATE-06");
}

#[test]
fn rate06_at_limit_ack_drops_two_cycles_after_ok_fell() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.p.phy_status = true;
    tb.p.pclk_change_ok = false;
    tb.step();
    tb.p.phy_status = false;
    tb.step();
    tb.m.pclk_change_ack = false;
    tb.step();
    tb.clean();
}

#[test]
fn rate06_exact_ack_still_high_the_third_cycle_after_ok_fell() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.p.phy_status = true;
    tb.p.pclk_change_ok = false;
    tb.step();
    tb.p.phy_status = false;
    tb.run(2);
    tb.only("P71-RATE-06");
}

#[test]
fn rate07_negative_two_cycle_status_for_a_rate_change() {
    let mut tb = pcie_p0();
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.p.pclk_change_ok = false;
    tb.p.phy_status = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.pclk_change_ack = false;
    tb.step();
    tb.only("P71-RATE-07");
}

#[test]
fn rate07_at_limit_answer_within_the_bound() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.phy_wait_max = us(2));
    tb.power(0, 1);
    tb.rate_change(1, 0, 3, 500_000_000);
    tb.clean();
}

#[test]
fn rate07_ps_exact_answer_bound() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| tb.chk.cfg.phy_wait_max = us(2));
    tb.power(0, 1);
    let t0 = tb.t;
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.at(t0 + us(2));
    tb.step();
    tb.clean();
    tb.at(t0 + us(2) + 1);
    tb.step();
    tb.only("P71-RATE-07");
}
