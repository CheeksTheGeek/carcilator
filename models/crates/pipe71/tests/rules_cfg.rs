// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration and reset rules: P71-CFG-01..07, P71-RST-01..05. Per rule: a negative (the fault, only that rule), an at-limit (the nearest legal value) and an exact
//! test (the boundary to the cycle).
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::{Arch, Mode};

/// Release reset on a bench configured by `f`, finish the PhyStatus handshake.
fn release(mode: Mode, arch: Arch, f: impl FnOnce(&mut Tb)) -> Tb {
    let mut tb = Tb::new(mode, arch);
    f(&mut tb);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.tx_elec_idle = tb.idle_val;
    tb.m.deep_pm_req_n = true;
    tb.run(3);
    tb
}

// ---------------------------------------------------------------- CFG-01
#[test]
fn cfg01_negative_mode_pin_changes_while_running() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    tb.m.dp_tx_rx = true;
    tb.step();
    tb.only("P71-CFG-01");
}

#[test]
fn cfg01_at_limit_change_with_reset_asserted() {
    let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
    // Reset# and the change at the same edge: the first cycle of the assertion is inside it
    tb.m.reset_n = false;
    tb.m.dp_tx_rx = true;
    tb.m.deep_pm_req_n = false;
    tb.m.tx_elec_idle = 0xf;
    tb.run(3);
    tb.p.phy_status = true;
    tb.step();
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.tx_elec_idle = 1;
    tb.run(2);
    tb.clean();
}

#[test]
fn cfg01_exact_serdes_arch_one_cycle_after_release() {
    let mut tb = release(Mode::Usb4, Arch::SerDes, |_| {});
    tb.clean();
    tb.m.serdes_arch = false;
    tb.step();
    tb.ids().contains(&"P71-CFG-01").then_some(()).expect("the cycle after release is outside reset");
}

// ---------------------------------------------------------------- CFG-02
#[test]
fn cfg02_negative_usb4_original() {
    let tb = release(Mode::Usb4, Arch::Original, |_| {});
    tb.only("P71-CFG-02");
}

#[test]
fn cfg02_at_limit_pcie_gen5_may_use_original_gen6_may_not() {
    let tb = release(Mode::Pcie, Arch::Original, |tb| {
        tb.chk.cfg.pcie_gen = 5;
        tb.m.width = 0;
        tb.m.pclk_rate = 3; // 500 MHz, 8 bit, 2.5 GT/s: 1 in 2
    });
    tb.clean();
}

#[test]
fn cfg02_exact_pcie_gen6_original() {
    let tb = release(Mode::Pcie, Arch::Original, |tb| {
        tb.chk.cfg.pcie_gen = 6;
        tb.m.pclk_rate = 3;
    });
    tb.only("P71-CFG-02");
}

// ---------------------------------------------------------------- CFG-03
#[test]
fn cfg03_negative_reserved_pcie_rate() {
    let tb = release(Mode::Pcie, Arch::SerDes, |tb| tb.m.rate = 7);
    tb.only("P71-CFG-03");
}

#[test]
fn cfg03_at_limit_pcie_128gt_is_defined() {
    // 128 GT/s: 40-bit SerDes at 4000 MHz (Table 3-2)
    let tb = release(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 6;
        tb.m.width = 2;
        tb.m.rx_width = 2;
        tb.m.pclk_rate = 6;
        tb.e.pclk_hz = 4_000_000_000;
    });
    tb.clean();
}

#[test]
fn cfg03_exact_dp_encodings_10_defined_11_reserved_15_override() {
    let ok = |rate: u8| {
        release(Mode::Dp, Arch::SerDes, |tb| {
            tb.m.rate = rate;
            tb.m.width = 2;
            tb.m.rx_width = 2;
            tb.m.pclk_rate = 21; // 625 MHz, 40 bits: 20 Gbps
            tb.e.pclk_hz = 625_000_000;
        })
    };
    ok(10).clean();
    ok(15).clean();
    ok(11).only("P71-CFG-03");
    ok(14).only("P71-CFG-03");
}

// ---------------------------------------------------------------- CFG-04
#[test]
fn cfg04_negative_sata_width_80() {
    let tb = release(Mode::Sata, Arch::SerDes, |tb| tb.m.width = 3);
    tb.only("P71-CFG-04");
}

#[test]
fn cfg04_at_limit_usb4_56_bit_defined_pcie_160() {
    release(Mode::Usb4, Arch::SerDes, |tb| {
        tb.m.width = 3;
        tb.m.rx_width = 3;
        tb.m.rate = 2; // 40 GT/s
        tb.e.pclk_hz = 914_000_000;
    })
    .clean();
    release(Mode::Pcie, Arch::SerDes, |tb| {
        tb.m.rate = 6;
        tb.m.width = 4;
        tb.m.rx_width = 4;
        tb.m.pclk_rate = 4; // 1000 MHz x 160 bits: 128 GT/s
        tb.e.pclk_hz = 1_000_000_000;
        tb.idle_val = 0xf;
    })
    .clean();
}

#[test]
fn cfg04_exact_usb4_width_4_and_rxwidth_checked() {
    release(Mode::Usb4, Arch::SerDes, |tb| tb.m.width = 4).only("P71-CFG-04");
    release(Mode::Pcie, Arch::SerDes, |tb| tb.m.rx_width = 5).only("P71-CFG-04");
    // original architecture: 3 is reserved
    release(Mode::Pcie, Arch::Original, |tb| {
        tb.m.width = 3;
        tb.chk.cfg.pcie_gen = 4;
    })
    .only("P71-CFG-04");
}

// ---------------------------------------------------------------- CFG-05
#[test]
fn cfg05_negative_reserved_pclk_rate() {
    release(Mode::Pcie, Arch::SerDes, |tb| tb.m.pclk_rate = 7).only("P71-CFG-05");
}

#[test]
fn cfg05_at_limit_usb4_does_not_use_pclk_rate() {
    release(Mode::Usb4, Arch::SerDes, |tb| tb.m.pclk_rate = 31).clean();
}

#[test]
fn cfg05_exact_dp_22_values() {
    // 21 is the last DisplayPort encoding (625 MHz), 22 is reserved
    release(Mode::Dp, Arch::SerDes, |tb| {
        tb.m.rate = 10;
        tb.m.width = 2;
        tb.m.pclk_rate = 21;
        tb.e.pclk_hz = 625_000_000;
    })
    .clean();
    release(Mode::Dp, Arch::SerDes, |tb| tb.m.pclk_rate = 22).only("P71-CFG-05");
}

// ---------------------------------------------------------------- CFG-06
#[test]
fn cfg06_negative_sata_3g_at_150mhz_10_bit() {
    release(Mode::Sata, Arch::SerDes, |tb| tb.m.rate = 1).only("P71-CFG-06");
}

#[test]
fn cfg06_at_limit_sata_3g_at_300mhz_10_bit() {
    release(Mode::Sata, Arch::SerDes, |tb| {
        tb.m.rate = 1;
        tb.m.pclk_rate = 3;
        tb.e.pclk_hz = 300_000_000;
    })
    .clean();
}

#[test]
fn cfg06_exact_dp_2_7g_270mhz_ok_135mhz_not() {
    let f = |pr: u8, hz: u64| {
        release(Mode::Dp, Arch::SerDes, move |tb| {
            tb.m.rate = 1;
            tb.m.pclk_rate = pr;
            tb.e.pclk_hz = hz;
        })
    };
    f(6, 270_000_000).clean();
    f(3, 135_000_000).only("P71-CFG-06");
}

// ---------------------------------------------------------------- CFG-07
#[test]
fn cfg07_negative_usb4_pclk_output() {
    release(Mode::Usb4, Arch::SerDes, |tb| tb.chk.cfg.pclk_input = false).only("P71-CFG-07");
}

#[test]
fn cfg07_at_limit_usb_and_pcie_gen4_may_use_pclk_output() {
    release(Mode::Usb, Arch::SerDes, |tb| tb.chk.cfg.pclk_input = false).clean();
    release(Mode::Pcie, Arch::SerDes, |tb| {
        tb.chk.cfg.pclk_input = false;
        tb.chk.cfg.pcie_gen = 4;
    })
    .clean();
}

#[test]
fn cfg07_exact_pcie_gen5_pclk_output() {
    release(Mode::Pcie, Arch::SerDes, |tb| {
        tb.chk.cfg.pclk_input = false;
        tb.chk.cfg.pcie_gen = 5;
    })
    .only("P71-CFG-07");
}

// ---------------------------------------------------------------- RST-01
#[test]
fn rst01_negative_detect_in_reset() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.m.tx_detect_rx = true;
    tb.step();
    tb.only("P71-RST-01");
}

#[test]
fn rst01_at_limit_idle_p1_no_detect_is_clean() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.run(4);
    tb.clean();
}

#[test]
fn rst01_exact_power_down_value_per_mode() {
    let mut tb = Tb::new(Mode::Pcie, Arch::SerDes);
    tb.m.power_down = 1; // P0s
    tb.step();
    tb.only("P71-RST-01");
    let mut tb = Tb::new(Mode::Usb, Arch::SerDes);
    tb.m.power_down = 3;
    tb.step();
    tb.only("P71-RST-01");
    let mut tb = Tb::new(Mode::Usb, Arch::SerDes);
    tb.m.tx_elec_idle = 0;
    tb.step();
    tb.only("P71-RST-01");
}

// ---------------------------------------------------------------- RST-02
#[test]
fn rst02_negative_power_change_with_status_still_high() {
    let mut tb = Tb::new(Mode::Usb, Arch::SerDes);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.m.power_down = 0;
    tb.step();
    tb.only("P71-RST-02");
}

#[test]
fn rst02_at_limit_operation_the_cycle_after_status_falls() {
    let mut tb = Tb::new(Mode::Usb, Arch::SerDes);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.tx_elec_idle = 1;
    tb.step();
    tb.m.power_down = 0;
    tb.step();
    tb.clean();
}

#[test]
fn rst02_exact_operation_in_the_cycle_status_falls() {
    let mut tb = Tb::new(Mode::Usb, Arch::SerDes);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.m.power_down = 0;
    tb.step();
    tb.only("P71-RST-02");
}

// ---------------------------------------------------------------- RST-03
#[test]
fn rst03_negative_status_falls_with_pclk_stopped() {
    let mut tb = Tb::new(Mode::Sata, Arch::SerDes);
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.e.pclk_hz = 0;
    tb.step();
    tb.only("P71-RST-03");
}

#[test]
fn rst03_at_limit_pclk_running_the_cycle_status_falls() {
    let mut tb = Tb::new(Mode::Sata, Arch::SerDes);
    tb.e.pclk_hz = 0;
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.e.pclk_hz = 150_000_000;
    tb.p.phy_status = false;
    tb.step();
    tb.clean();
}

#[test]
fn rst03_exact_one_cycle_before_pclk_runs() {
    let mut tb = Tb::new(Mode::Sata, Arch::SerDes);
    tb.e.pclk_hz = 0;
    tb.p.phy_status = true;
    tb.run(3);
    tb.m.reset_n = true;
    tb.run(2);
    tb.p.phy_status = false;
    tb.step(); // falls while PCLK is still stopped
    tb.only("P71-RST-03");
}

// ---------------------------------------------------------------- RST-04 / RST-05 (Restore#)
fn restore_bench() -> Tb {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.m.restore_n = false;
    tb.run(3);
    tb.m.restore_n = true;
    tb.step(); // the rising cycle: call r
    tb
}

#[test]
fn rst04_negative_mac_toggles_5_cycles_after_restore() {
    let mut tb = restore_bench();
    tb.run(4);
    tb.m.rx_standby = !tb.m.rx_standby;
    tb.step();
    tb.only("P71-RST-04");
}

#[test]
fn rst04_at_limit_toggle_32_cycles_after_the_window_is_legal() {
    let mut tb = restore_bench();
    tb.run(31); // calls r+1..r+31 unchanged
    tb.m.rx_standby = !tb.m.rx_standby; // call r+32
    tb.step();
    tb.clean();
}

#[test]
fn rst04_exact_toggle_at_31_cycles_is_a_violation() {
    let mut tb = restore_bench();
    tb.run(30);
    tb.m.rx_standby = !tb.m.rx_standby; // call r+31
    tb.step();
    tb.only("P71-RST-04");
}

#[test]
fn rst04_toggles_inside_the_window_are_ignored() {
    let mut tb = Tb::up(Mode::Dp, Arch::SerDes);
    tb.m.restore_n = false;
    tb.step();
    tb.m.rx_standby = !tb.m.rx_standby;
    tb.step();
    tb.m.rx_standby = !tb.m.rx_standby;
    tb.step();
    tb.m.restore_n = true;
    tb.run(40);
    tb.clean();
}

#[test]
fn rst05_negative_phy_toggles_3_cycles_after_restore() {
    let mut tb = restore_bench();
    tb.run(2);
    tb.p.rx_valid = true;
    tb.step();
    tb.only("P71-RST-05");
}

#[test]
fn rst05_at_limit_phy_toggle_32_cycles_after_the_window_is_legal() {
    let mut tb = restore_bench();
    tb.run(31);
    tb.p.rx_valid = true;
    tb.step();
    tb.clean();
}

#[test]
fn rst05_exact_phy_toggle_at_31_cycles_is_a_violation() {
    let mut tb = restore_bench();
    tb.run(30);
    tb.p.rx_valid = true;
    tb.step();
    tb.only("P71-RST-05");
}
