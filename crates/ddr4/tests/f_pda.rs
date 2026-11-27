// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-DRAM addressability (JESD79-4C §4.14): DQ0-qualified MRS, selection, exit, tMRD_PDA/tMOD_PDA/tPDA_S/tPDA_H.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::{Density, Rule, Width};

pub fn pda_h(width: Width) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(3, |op| op | 1 << 4);
    h
}

/// Edge times of the PDA data burst of an MRS registered at cycle `c`; DQ0 stable `dq0` from `eye` before the first
/// rising edge, released (X) `hold` after the last falling edge. Returns the DQS edge times.
pub fn pda_burst(h: &mut Harness, c: u64, dq0: bool, eye: u64, hold: u64) -> Vec<u64> {
    let wl = h.dev.latency().wl() as u64;
    let mask = (1u32 << h.cfg.width.dq_bits()) - 1;
    let lanes = if h.cfg.width == Width::X16 { 3 } else { 1 };
    let times = h.dqs_burst(lanes, c + wl, 8, 1);
    h.dq_at(times[0] - eye, if dq0 { mask } else { 0 }, 0, mask);
    h.dq_at(times[7] + hold, 0, mask, mask);
    times
}

/// An MRS qualified by DQ0 = `dq0`; returns the registration cycle.
pub fn pda_mrs(h: &mut Harness, mr: u32, op: u32, dq0: bool) -> u64 {
    let tck = h.tck;
    let c = h.tick_ex(Cmd::Mrs { mr, op }, Ex::default());
    pda_burst(h, c, dq0, tck / 2, tck / 2);
    c
}

#[test]
fn only_the_addressed_dram_executes_the_mrs() {
    for width in [Width::X4, Width::X8, Width::X16] {
        let mut h = pda_h(width);
        let wl = h.dev.latency().wl() as u64;
        let spacing = wl + 20;
        let rtt = |h: &Harness| h.dev.mode_registers().op[1] >> 8 & 7;
        assert_eq!(rtt(&h), 0);
        // DQ0 = 1: this DRAM is not addressed, the MRS is ignored.
        let op = h.dev.mode_registers().op[1] | 3 << 8;
        let c = pda_mrs(&mut h, 1, op, true);
        h.until_x(c + spacing);
        assert_eq!(rtt(&h), 0, "{width:?}: not addressed");
        // DQ0 = 0: executed.
        let op = h.dev.mode_registers().op[1] | 3 << 8;
        let c = pda_mrs(&mut h, 1, op, false);
        assert_eq!(rtt(&h), 0, "held back until DQ0 is sampled");
        h.until_x(c + spacing);
        assert_eq!(rtt(&h), 3, "{width:?}: addressed");
        h.assert_clean();
        // Exit: MR3 A4 = 0 is itself qualified by DQ0 = 0 and needs the full MR3.
        let op = h.dev.mode_registers().op[3] & !(1 << 4);
        let x = pda_mrs(&mut h, 3, op, false);
        h.until_x(x + 24);
        assert!(!h.dev.mode_registers().pda());
        // Back to normal MRS: unqualified.
        let op = h.dev.mode_registers().op[1] & !(7 << 8);
        let m = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
        h.until_x(m + 30);
        assert_eq!(rtt(&h), 0);
        h.assert_clean();
    }
}

#[test]
fn only_mrs_is_allowed_in_pda_mode_and_a_missing_dqs_drops_the_mrs() {
    let mut h = pda_h(Width::X8);
    h.tick_ex(
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        },
        Ex::default(),
    );
    h.des_x(3);
    assert_eq!(h.rules(), [Rule::state].into());
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
    h.clear();
    // No DQS burst: DQ0 is never sampled, the MRS is dropped and reported.
    let op = h.dev.mode_registers().op[1] | 3 << 8;
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.des_x(40);
    assert_eq!(h.rules(), [Rule::wr_strobe].into(), "{}", h.fmt_viol());
    assert_eq!(h.dev.mode_registers().op[1] >> 8 & 7, 0);
}

#[test]
fn dq0_x_is_reported_and_the_mrs_ignored() {
    let mut h = pda_h(Width::X8);
    let wl = h.dev.latency().wl() as u64;
    let op = h.dev.mode_registers().op[1] | 3 << 8;
    let c = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    // DQS toggles but DQ0 stays X.
    h.dqs_burst(1, c + wl, 8, 1);
    h.until_x(c + wl + 10);
    assert_eq!(h.rules(), [Rule::x_data].into(), "{}", h.fmt_viol());
    assert_eq!(h.dev.mode_registers().op[1] >> 8 & 7, 0);
}

#[test]
fn pda_with_write_crc_is_prohibited() {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(2, |op| op | 1 << 12);
    h.mrs_set(3, |op| op | 1 << 4);
    assert_eq!(h.rules(), [Rule::mr_combination].into());
}
