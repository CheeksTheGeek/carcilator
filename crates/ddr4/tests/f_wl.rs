// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write leveling (JESD79-4C §4.7): entry/exit, the CK sample returned on DQ, x16 lanes, Qoff, the mode's command
//! restrictions, tWLS/tWLH/tWLMRD/tWLDQSEN and the DQS pulse widths.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::{Bits, Density, Rule, Width};

pub fn wl_h(width: Width) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h
}

/// Enter write leveling with an MRS at the next edge; returns (cycle, time) of that edge.
pub fn wl_enter(h: &mut Harness) -> (u64, u64) {
    let cyc = h.dev.cycle() + 1;
    let t0 = h.rise_time(cyc);
    let op = h.dev.mode_registers().op[1] | 1 << 7;
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    (cyc, t0)
}

/// Drive one leveling pulse on the lanes of `mask`: DQS low from `low_at`, high at `rise`, low again `high_ps` later.
pub fn pulse(h: &mut Harness, mask: u32, low_at: u64, rise: u64, high_ps: u64) {
    let tck = h.tck;
    h.dqs_script(
        mask,
        &[
            (low_at, Some(false)),
            (rise, Some(true)),
            (rise + high_ps, Some(false)),
            (rise + high_ps + tck / 2, None),
        ],
    );
}

/// Pulse rising `off` ps after the CK rising edge `k` clocks after the entry edge (DQS low from two clocks before).
fn pulse_at(h: &mut Harness, mask: u32, t0: u64, k: u64, off: u64) -> u64 {
    let t = t0 + k * h.tck + off;
    pulse(h, mask, t - 2 * h.tck, t, h.tck / 2);
    t
}

#[test]
fn feedback_follows_the_ck_level_at_the_dqs_edge() {
    let mut h = wl_h(Width::X8);
    let (c0, t0) = wl_enter(&mut h);
    let tck = h.tck;
    // Before any sample the DQs are driven X (undefined driving mode).
    h.des_x(2);
    let o = h.dev.outputs();
    assert_eq!((o.dq_oe, o.dq.unk), (0xff, 0xff));
    // DQS rises in the middle of CK high (0.25 tCK after the rising crossing): 1; in the middle of CK low: 0.
    for (k, off, want) in [
        (50u64, tck / 4, 0xffu32),
        (58, 3 * tck / 4, 0),
        (66, tck / 4, 0xff),
        (74, 3 * tck / 4, 0),
    ] {
        pulse_at(&mut h, 1, t0, k, off);
        h.until_x(c0 + k + 3);
        let o = h.dev.outputs();
        assert_eq!(o.dq_oe, 0xff);
        // All DQ bits agree (tWLOE = 0 <= 2 ns); the value is there at the DQS edge (tWLO = 0 <= 9.5 ns).
        assert_eq!(o.dq, Bits::known(want), "k {k} off {off}");
    }
    h.assert_clean();
}

#[test]
fn sweep_edges_inside_the_window_return_x_and_are_reported() {
    let mut h = wl_h(Width::X8);
    let (c0, t0) = wl_enter(&mut h);
    let tck = h.tck;
    // 0.05 tCK after the rising CK crossing (tWLS), 0.05 tCK before the falling one (tWLH).
    pulse_at(&mut h, 1, t0, 50, tck / 20);
    h.until_x(c0 + 54);
    assert_eq!(h.dev.outputs().dq.unk, 0xff);
    assert_eq!(h.rules(), [Rule::tWLS].into(), "{}", h.fmt_viol());
    h.clear();
    pulse_at(&mut h, 1, t0, 56, tck / 2 - tck / 20);
    h.until_x(c0 + 60);
    assert_eq!(h.dev.outputs().dq.unk, 0xff);
    assert_eq!(h.rules(), [Rule::tWLH].into(), "{}", h.fmt_viol());
}

#[test]
fn x16_lanes_are_leveled_independently() {
    let mut h = wl_h(Width::X16);
    let (c0, t0) = wl_enter(&mut h);
    let tck = h.tck;
    pulse_at(&mut h, 1, t0, 50, tck / 4); // DQSL samples CK high
    pulse_at(&mut h, 2, t0, 50, 3 * tck / 4); // DQSU samples CK low
    h.until_x(c0 + 55);
    let o = h.dev.outputs();
    assert_eq!(o.dq_oe, 0xffff);
    assert_eq!(o.dq, Bits::known(0x00ff), "DQL = 1 (LDQS), DQU = 0 (UDQS)");
    h.assert_clean();
}

#[test]
fn x4_and_qoff_and_exit() {
    let mut h = wl_h(Width::X4);
    let (c0, t0) = wl_enter(&mut h);
    let tck = h.tck;
    pulse_at(&mut h, 1, t0, 50, tck / 4);
    h.until_x(c0 + 55);
    assert_eq!(h.dev.outputs().dq, Bits::known(0xf));
    assert_eq!(h.dev.outputs().dq_oe, 0xf);
    // Qoff (MR1 A12) disables the outputs: allowed inside write leveling.
    let op = h.dev.mode_registers().op[1] | 1 << 12;
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.des_x(10);
    assert_eq!(h.dev.outputs().dq_oe, 0, "output buffer disabled");
    // Exit: MRS with A7 = 0 (A12:A8 and A2:A1 may change with it).
    let op = h.dev.mode_registers().op[1] & !(1 << 7) & !(1 << 12);
    let c = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.until_x(c + 30);
    assert_eq!(h.dev.outputs().dq_oe, 0);
    h.assert_clean();
    assert!(!h.fs().wl.active());
}

#[test]
fn only_des_and_the_leveling_mrs_are_allowed() {
    let mut h = wl_h(Width::X8);
    wl_enter(&mut h);
    h.des_x(30);
    h.tick_ex(
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        },
        Ex::default(),
    );
    h.des_x(2);
    assert_eq!(h.rules(), [Rule::state].into());
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle, "ignored");
    h.clear();
    // An MRS to another register, or to MR1 changing more than Qoff, is not allowed.
    let op = h.dev.mode_registers().op[1] | 1 << 10;
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.des_x(10);
    assert_eq!(h.rules(), [Rule::state].into());
    h.clear();
    let op = h.dev.mode_registers().op[2];
    h.tick_ex(Cmd::Mrs { mr: 2, op }, Ex::default());
    h.des_x(10);
    assert_eq!(h.rules(), [Rule::state].into());
}

#[test]
fn dqs_must_wait_for_the_termination_when_odt_is_used() {
    // Fig 16 note 8: tWLDQSEN > tMOD(min) + ODTLon + tADC (DLL on): with ODT asserted at tMOD, DQS may be driven
    // DODTLon + tADC(max) after ODT is sampled high.
    for bad in [true, false] {
        let mut h = wl_h(Width::X8);
        h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 2));
        let (c0, _t0) = wl_enter(&mut h);
        let tck = h.tck;
        let tmod = h.dev.timings().t("tMOD").nck as u64;
        let t_odt = {
            h.until_x(c0 + tmod);
            let t = h.rise_time(h.dev.cycle() + 1);
            h.tick_ex(Cmd::Des, Ex::odt(true));
            t
        };
        h.des_x(4);
        let lon = (h.dev.latency().wl() - 2) as u64;
        let tadc = h.dev.timings().frac("tADC").1.unwrap() as u64;
        let ok_at = t_odt + lon * tck + (tadc * tck).div_ceil(1_000_000);
        let t = if bad { ok_at - 1 } else { ok_at };
        h.dqs_script(1, &[(t, Some(false)), (t + 30 * tck, None)]);
        h.des_x(lon + 50);
        if bad {
            assert_eq!(h.rules(), [Rule::tWLDQSEN].into(), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn dqs_must_wait_for_taonas_when_the_dll_is_off() {
    // Fig 16 note 8 with the DLL off: DQS may be driven tAONAS(max) after ODT is sampled high.
    for bad in [true, false] {
        let mut h = wl_h(Width::X8);
        h.mrs_set(1, |op| op & !1); // DLL off (RTT_NOM still disabled)
        h.mrs_set(1, |op| set(op, 1, "RTT_NOM", 2));
        let (c0, _t0) = wl_enter(&mut h);
        let tck = h.tck;
        let tmod = h.dev.timings().t("tMOD").nck as u64;
        let t_odt = {
            h.until_x(c0 + tmod);
            let t = h.rise_time(h.dev.cycle() + 1);
            h.tick_ex(Cmd::Des, Ex::odt(true));
            t
        };
        h.des_x(4);
        let max = ddr4::features::max_time(h.dev.timings(), "tAONAS").unwrap().ps as u64;
        let ok_at = t_odt + max;
        let t = if bad { ok_at - 1 } else { ok_at };
        h.dqs_script(1, &[(t, Some(false)), (t + 30 * tck, None)]);
        h.des_x(60);
        if bad {
            assert_eq!(h.rules(), [Rule::tWLDQSEN].into(), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn entering_with_dynamic_odt_is_reported() {
    let mut h = wl_h(Width::X8);
    h.mrs_set(2, |op| op | 1 << 9);
    wl_enter(&mut h);
    h.des_x(30);
    assert_eq!(h.rules(), [Rule::mr_combination].into(), "{}", h.fmt_viol());
}
