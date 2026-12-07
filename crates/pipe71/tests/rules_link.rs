// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LFPS and OOB (P71-LFPS-*, P71-OOB-*), the SerDes architecture (P71-SDS-*), deep power management (P71-DPM-*), MacCLK (P71-MCLK-*).
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::mbus::Txn;
use pipe71::time::{ns, us, Ps};
use pipe71::{Arch, Mode};

// ---------------------------------------------------------------- LFPS-01..03 (USB4, MAC-transmitted LFPS)
fn lfps_bench() -> Tb {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02); // MacTransmitLFPS
    tb.clean();
    tb.at(tb.commit_m2p + us(10) + 100_000);
    tb
}

/// t1: TxDetectRx with TxElecIdle; t2 = t1 + lead: TxElecIdle deasserted; t3 = t2 + burst: TxElecIdle asserted and TxDetectRx dropped; t4 = t3 + tail: high-speed data.
fn lfps(tb: &mut Tb, lead: Ps, burst: Ps, tail: Ps) {
    let t1 = tb.t;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(t1 + lead);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.at(t1 + lead + burst);
    tb.m.tx_elec_idle = 1;
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.at(t1 + lead + burst + tail);
    tb.m.tx_elec_idle = 0;
    tb.step();
}

#[test]
fn lfps01_negative_announce_too_late_is_too_early_start() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(50), us(1), ns(300));
    tb.only("P71-LFPS-01");
}

#[test]
fn lfps01_at_limit_200_ns_and_2_us_are_legal() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(200), us(1), ns(300));
    tb.clean();
    let mut tb = lfps_bench();
    lfps(&mut tb, us(2), us(1), ns(300));
    tb.clean();
}

#[test]
fn lfps01_ps_exact_one_ps_outside() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(200) - 1, us(1), ns(300));
    tb.only("P71-LFPS-01");
    let mut tb = lfps_bench();
    lfps(&mut tb, us(2) + 1, us(1), ns(300));
    tb.only("P71-LFPS-01");
}

#[test]
fn lfps02_negative_high_speed_data_right_after_lfps() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(300), us(1), ns(50));
    tb.only("P71-LFPS-02");
}

#[test]
fn lfps02_at_limit_exactly_the_minimum_electrical_idle() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(300), us(1), ns(200));
    tb.clean();
}

#[test]
fn lfps02_ps_exact_one_ps_short() {
    let mut tb = lfps_bench();
    lfps(&mut tb, ns(300), us(1), ns(200) - 1);
    tb.only("P71-LFPS-02");
}

#[test]
fn lfps03_negative_lfps_5_us_after_the_mode_change() {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02);
    tb.at(tb.commit_m2p + us(5));
    lfps(&mut tb, ns(300), us(1), ns(300));
    tb.only("P71-LFPS-03");
}

#[test]
fn lfps03_at_limit_exactly_10_us_after() {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02);
    let c = tb.commit_m2p;
    // t2 = t1 + lead lands exactly 10 us after the commit
    tb.at(c + us(10) - ns(300));
    lfps(&mut tb, ns(300), us(1), ns(300));
    tb.clean();
}

#[test]
fn lfps03_ps_exact_one_ps_early_and_change_during_lfps() {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.power(0, 1);
    tb.write(0x800, 0x02);
    let c = tb.commit_m2p;
    tb.at(c + us(10) - ns(300) - 1);
    lfps(&mut tb, ns(300), us(1), ns(300));
    tb.only("P71-LFPS-03");
    // MacTransmitLFPS written while the burst is on the line
    let mut tb = lfps_bench();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(tb.t + ns(300));
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.write(0x800, 0x00);
    tb.only("P71-LFPS-03");
}

// ---------------------------------------------------------------- LFPS-04 (USB4 receive side)
#[test]
fn lfps04_negative_rx_elec_idle_never_reflects_lfps() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    let t0 = tb.t;
    tb.e.line_rx_lfps = true;
    tb.step();
    tb.at(t0 + ns(500));
    tb.step();
    tb.only("P71-LFPS-04");
}

#[test]
fn lfps04_at_limit_reflected_exactly_120_ns_after_the_start() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    let t0 = tb.t;
    tb.e.line_rx_lfps = true;
    tb.step();
    tb.at(t0 + ns(120));
    tb.step(); // still idle at exactly 120 ns: allowed
    tb.p.rx_elec_idle = false;
    tb.at(t0 + ns(121));
    tb.step();
    tb.e.line_rx_lfps = false;
    tb.at(t0 + ns(300));
    tb.step();
    tb.p.rx_elec_idle = true;
    tb.at(t0 + ns(400));
    tb.step();
    tb.clean();
}

#[test]
fn lfps04_ps_exact_one_ps_late_and_disable_forces_idle() {
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    let t0 = tb.t;
    tb.e.line_rx_lfps = true;
    tb.step();
    tb.at(t0 + ns(120) + 1);
    tb.step();
    tb.only("P71-LFPS-04");
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.m.rx_ei_detect_disable = true;
    tb.p.rx_elec_idle = false;
    tb.run(3);
    tb.only("P71-LFPS-04");
    let mut tb = Tb::up(Mode::Usb4, Arch::SerDes);
    tb.m.rx_ei_detect_disable = true;
    tb.run(3);
    tb.clean();
}

// ---------------------------------------------------------------- OOB-01..04 (SATA)
#[test]
fn oob01_negative_oob_request_outside_power_state_0() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-OOB-01");
}

#[test]
fn oob01_at_limit_oob_in_power_state_0() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.clean();
}

#[test]
fn oob01_exact_state_2() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(2, 1);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-OOB-01");
}

/// The line idle starts at a, ends at a + ll; RxElecIdle rises at a + d1 and falls at a + ll + d2.
fn idle_pair(d1: i64, ll: Ps, d2: i64) -> Tb {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(0, 1);
    tb.e.line_rx_idle = false;
    tb.p.rx_elec_idle = false;
    tb.step();
    let a = tb.t + us(1);
    let ev = |a: Ps, d: i64| (a as i64 + d) as Ps;
    // events in time order
    let mut evs: Vec<(Ps, u8)> = vec![(a, 0), (ev(a, d1), 1), (a + ll, 2), (ev(a + ll, d2), 3)];
    evs.sort();
    for (t, k) in evs {
        tb.at(t);
        match k {
            0 => tb.e.line_rx_idle = true,
            1 => tb.p.rx_elec_idle = true,
            2 => tb.e.line_rx_idle = false,
            _ => tb.p.rx_elec_idle = false,
        }
        tb.step();
    }
    tb.at(a + ll + us(1));
    tb.step();
    tb
}

#[test]
fn oob02_negative_rx_elec_idle_20_ns_short() {
    idle_pair(0, us(3), -20_000).only("P71-OOB-02");
}

#[test]
fn oob02_at_limit_exact_and_16_ns_short() {
    idle_pair(0, us(3), 0).clean();
    idle_pair(0, us(3), -16_000).clean();
    idle_pair(4_000, us(3), -12_000).clean();
}

#[test]
fn oob02_ps_exact_one_ps_outside_both_ways() {
    idle_pair(0, us(3), -16_001).only("P71-OOB-02");
    idle_pair(0, us(3), 1).only("P71-OOB-02");
}

fn oob_pair(pipe: Ps, line: Ps) -> Tb {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(0, 1);
    let a = tb.t + us(1);
    tb.at(a);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.at(a + 5_000);
    tb.e.line_tx_oob = true;
    tb.step();
    tb.at(a + pipe);
    tb.m.tx_detect_rx = false;
    tb.step();
    tb.at(a + 5_000 + line);
    tb.e.line_tx_oob = false;
    tb.step();
    tb.at(a + pipe + line + us(1));
    tb.step();
    tb
}

#[test]
fn oob03_negative_line_burst_shorter() {
    oob_pair(ns(160), ns(106)).only("P71-OOB-03");
}

#[test]
fn oob03_at_limit_equal_lengths() {
    oob_pair(ns(160), ns(160)).clean();
}

#[test]
fn oob03_ps_exact_one_ps_longer_either_way() {
    oob_pair(ns(160), ns(160) + 1).only("P71-OOB-03");
    oob_pair(ns(160) + 1, ns(160)).only("P71-OOB-03");
}

#[test]
fn oob04_negative_loopback_without_bypass() {
    let mut tb = Tb::up(Mode::Sata, Arch::Original);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-OOB-04");
}

#[test]
fn oob04_at_limit_loopback_with_bypass() {
    let mut tb = Tb::up(Mode::Sata, Arch::Original);
    tb.power(0, 1);
    tb.write(0x800, 0x01);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.clean();
}

#[test]
fn oob04_exact_on_the_serdes_architecture_it_is_sds01_instead() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-SDS-01");
}

// ---------------------------------------------------------------- SDS-01..05
#[test]
fn sds01_negative_pcie_loopback_request() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-SDS-01");
}

#[test]
fn sds01_at_limit_original_architecture_may_loop_back_and_usb_p0_lfps_is_not_loopback() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::Original, |tb| {
        tb.m.pclk_rate = 3;
        tb.e.pclk_hz = 500_000_000;
        tb.m.width = 0;
    });
    tb.power(0, 1);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.clean();
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.power(0, 1);
    tb.m.tx_detect_rx = true; // with TxElecIdle asserted: LFPS
    tb.step();
    tb.clean();
}

#[test]
fn sds01_exact_loopback_in_p1_is_not_a_request() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true; // P1 with TxElecIdle: receiver detect
    tb.step();
    // the detect has no PhyStatus yet; only the loopback rule is asked about
    assert!(!tb.ids().contains(&"P71-SDS-01"));
}

#[test]
fn sds02_negative_original_pipe_status_code() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.p.rx_status = 2; // SKP removed
    tb.step();
    tb.only("P71-SDS-02");
}

#[test]
fn sds02_at_limit_detect_result_011_with_status_and_000() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.e.far_end = true;
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.p.rx_status = 3;
    tb.pulse();
    tb.p.rx_status = 0;
    tb.step();
    tb.clean();
}

#[test]
fn sds02_exact_011_without_phystatus() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.p.rx_status = 3;
    tb.step();
    tb.only("P71-SDS-02");
}

fn rx_valid_fall(edges: u32, stopped: bool) -> Tb {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.p.rx_valid = true;
    tb.step();
    tb.p.rx_valid = false;
    tb.e.rx_clk_edges_since_fall = edges;
    tb.e.rx_clk_stopped = stopped;
    tb.step();
    tb
}

#[test]
fn sds03_negative_rxclk_stops_after_two_clocks() {
    rx_valid_fall(2, true).only("P71-SDS-03");
}

#[test]
fn sds03_at_limit_eight_clocks() {
    rx_valid_fall(8, true).clean();
    rx_valid_fall(3, false).clean();
}

#[test]
fn sds03_exact_seven_clocks() {
    rx_valid_fall(7, true).only("P71-SDS-03");
}

/// PCIe SerDes 5 GT/s, 80 bit (eight symbols: four TxElecIdle bits) in P0.
fn pcie80() -> Tb {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 1;
        tb.m.width = 3;
        tb.m.rx_width = 3;
        tb.m.pclk_rate = 0;
        tb.e.pclk_hz = 62_500_000;
        tb.period = 16_000;
        tb.idle_val = 0xf;
    });
    tb.power(0, 1);
    tb.clean();
    tb
}

#[test]
fn sds04_negative_entry_not_from_the_msb() {
    let mut tb = pcie80();
    tb.m.tx_elec_idle = 0b0001;
    tb.step();
    tb.m.tx_elec_idle = 0b0000; // leave
    tb.step();
    tb.m.tx_elec_idle = 0b0100;
    tb.step();
    tb.only("P71-SDS-04");
}

#[test]
fn sds04_at_limit_msb_first_entry_and_simultaneous_exit() {
    let mut tb = pcie80();
    tb.m.tx_elec_idle = 0b0000;
    tb.step();
    for v in [0b1000, 0b1100, 0b1110, 0b1111] {
        tb.m.tx_elec_idle = v;
        tb.step();
    }
    tb.m.tx_elec_idle = 0b0000;
    tb.step();
    // one cycle of a subset, then everything
    tb.m.tx_elec_idle = 0b1100;
    tb.step();
    tb.m.tx_elec_idle = 0b1111;
    tb.step();
    tb.clean();
}

#[test]
fn sds04_exact_staggered_exit_and_unequal_bits_in_p1() {
    let mut tb = pcie80();
    tb.m.tx_elec_idle = 0b1111;
    tb.step();
    tb.m.tx_elec_idle = 0b1110; // leaving from the LSB end
    tb.step();
    tb.only("P71-SDS-04");
    let mut tb = pcie80();
    tb.power(1, 1);
    tb.m.tx_elec_idle = 0b0101;
    tb.step();
    tb.only("P71-SDS-04");
}

#[test]
fn sds05_negative_reserved_bit_set_for_a_one_symbol_interface() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.tx_elec_idle = 0b0011;
    tb.step();
    tb.only("P71-SDS-05");
}

#[test]
fn sds05_at_limit_64gt_uses_one_bit_per_four_symbols() {
    // 64 GT/s, 80-bit (eight symbols): two bits
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 5;
        tb.m.width = 3;
        tb.m.rx_width = 3;
        tb.m.pclk_rate = 4;
        tb.e.pclk_hz = 1_000_000_000;
        tb.period = 1000;
        tb.idle_val = 0b11;
    });
    tb.clean();
    tb.m.tx_elec_idle = 0b11;
    tb.step();
    tb.clean();
}

#[test]
fn sds05_exact_64gt_third_bit_is_reserved_and_usb_uses_bit_0_only() {
    let mut tb = Tb::up_cfg(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 5;
        tb.m.width = 3;
        tb.m.rx_width = 3;
        tb.m.pclk_rate = 4;
        tb.e.pclk_hz = 1_000_000_000;
        tb.period = 1000;
        tb.idle_val = 0b11;
    });
    tb.m.tx_elec_idle = 0b111;
    tb.step();
    tb.only("P71-SDS-05");
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.tx_elec_idle = 0b11;
    tb.step();
    tb.only("P71-SDS-05");
}

// ---------------------------------------------------------------- DPM-01..03
#[test]
fn dpm01_negative_request_in_p0() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.only("P71-DPM-01");
}

#[test]
fn dpm01_at_limit_request_in_p1_and_default_low_out_of_reset() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.clean();
}

#[test]
fn dpm01_exact_request_high_out_of_reset() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.m.deep_pm_req_n = true;
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.only("P71-DPM-01");
}

#[test]
fn dpm02_negative_ack_without_request() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.p.deep_pm_ack_n = false;
    tb.step();
    tb.only("P71-DPM-02");
}

#[test]
fn dpm02_at_limit_full_handshake() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = false;
    tb.run(3);
    tb.m.deep_pm_req_n = true;
    tb.step();
    tb.p.deep_pm_ack_n = true;
    tb.step();
    tb.clean();
}

#[test]
fn dpm02_ps_exact_ack_latency_and_early_release() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    let t0 = tb.t;
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.at(t0 + us(1));
    tb.step();
    tb.clean();
    tb.at(t0 + us(1) + 1);
    tb.step();
    tb.only("P71-DPM-02");
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = true; // released while DeepPMReq# is still asserted
    tb.step();
    tb.only("P71-DPM-02");
}

#[test]
fn dpm03_negative_power_change_while_the_phy_is_in_deep_power_management() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = false;
    tb.step();
    tb.m.deep_pm_req_n = true;
    tb.m.power_down = 0;
    tb.step();
    tb.only("P71-DPM-03");
}

#[test]
fn dpm03_at_limit_power_change_after_the_exit_ack() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = false;
    tb.step();
    tb.m.deep_pm_req_n = true;
    tb.step();
    tb.p.deep_pm_ack_n = true;
    tb.step();
    tb.power(0, 1);
    tb.clean();
}

#[test]
fn dpm03_exact_the_cycle_the_ack_releases() {
    let mut tb = Tb::up(Mode::Usb, Arch::SerDes);
    tb.m.deep_pm_req_n = false;
    tb.step();
    tb.p.deep_pm_ack_n = false;
    tb.step();
    tb.m.deep_pm_req_n = true;
    tb.step();
    tb.p.deep_pm_ack_n = true;
    tb.m.power_down = 0; // same cycle the ack is seen: too early
    tb.step();
    tb.only("P71-DPM-03");
}

// ---------------------------------------------------------------- MCLK-01..04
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
fn mclk01_negative_req_high_at_release_and_mode_change_after_it() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_req = true;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.only("P71-MCLK-01");
    let mut tb = mclk();
    tb.m.mac_clk_phy_mode = 1;
    tb.step();
    tb.only("P71-MCLK-01");
}

#[test]
fn mclk01_at_limit_all_valid_and_override_rate_31() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_phy_mode = 7;
    tb.m.mac_clk_rate = 31;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.clean();
}

#[test]
fn mclk01_exact_reserved_mode_4_is_not_valid() {
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.m.mac_clk_phy_mode = 4;
    tb.m.mac_clk_reset_n = true;
    tb.step();
    tb.only("P71-MCLK-01");
}

#[test]
fn mclk02_negative_rate_changes_while_requested() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.m.mac_clk_rate = 4;
    tb.step();
    tb.only("P71-MCLK-02");
}

#[test]
fn mclk02_at_limit_rate_changes_with_req_and_ack_low() {
    let mut tb = mclk();
    tb.m.mac_clk_rate = 4;
    tb.step();
    tb.clean();
}

#[test]
fn mclk02_exact_ack_still_high_after_req_fell() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.step();
    tb.m.mac_clk_req = false;
    tb.step();
    tb.m.mac_clk_rate = 4; // Ack not yet released
    tb.step();
    tb.only("P71-MCLK-02");
}

#[test]
fn mclk03_negative_ack_without_req() {
    let mut tb = mclk();
    tb.e.mac_clk_hz = 125_000_000;
    tb.p.mac_clk_ack = true;
    tb.step();
    tb.only("P71-MCLK-03");
}

#[test]
fn mclk03_at_limit_four_way_handshake() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.run(3);
    tb.m.mac_clk_req = false;
    tb.step();
    tb.p.mac_clk_ack = false;
    tb.e.mac_clk_hz = 0;
    tb.step();
    tb.clean();
}

#[test]
fn mclk03_exact_ack_drops_while_req_is_still_high() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.run(2);
    tb.p.mac_clk_ack = false;
    tb.step();
    tb.only("P71-MCLK-03");
}

#[test]
fn mclk04_negative_frequency_moves_while_running() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.step();
    tb.e.mac_clk_hz = 126_000_000;
    tb.step();
    tb.only("P71-MCLK-04");
}

#[test]
fn mclk04_at_limit_constant_frequency_until_req_falls() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.run(5);
    tb.m.mac_clk_req = false;
    tb.e.mac_clk_hz = 99_000_000; // after Req falls the frequency is free
    tb.step();
    tb.clean();
}

#[test]
fn mclk04_exact_one_hz_difference() {
    let mut tb = mclk();
    tb.m.mac_clk_req = true;
    tb.step();
    tb.p.mac_clk_ack = true;
    tb.e.mac_clk_hz = 125_000_000;
    tb.step();
    tb.e.mac_clk_hz = 125_000_001;
    tb.step();
    tb.only("P71-MCLK-04");
}

#[allow(dead_code)]
fn unused(_: Txn) {}
