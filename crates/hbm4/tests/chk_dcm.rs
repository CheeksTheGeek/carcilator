// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 (DCA / DCM): the WDQS duty cycle adjuster (MR11) and monitor (MR6 OP[7:6]) of JESD270-4A §6.11, Tables 75 / 76 / 78, and the rule fCKDCA.
mod common;
use common::ctx::*;
use common::*;
use hbm4::{Config, Rule, Stack, Variant};

/// WDQS pulses of both pseudo channels: period `per` fs, high `hi[pc]` fs, from `t0` until `t_end`.
fn pulses(c: &mut Ctx, t0: u64, per: u64, hi: [u64; 2], t_end: u64) {
    let mut t = t0;
    while t < t_end {
        for (pc, h) in hi.iter().enumerate() {
            c.h.at(t, Chg::Wdqs(pc, true));
            c.h.at(t + h, Chg::Wdqs(pc, false));
        }
        t += per;
    }
}

/// DERR bits at the probe times after enabling the monitor (`mr6` = 0x52 no flip, 0xd2 flip) with the DCA codes `mr11`.
fn measure(per: u64, hi: [u64; 2], mr11: u64, mr6: u64) -> (u64, u64) {
    let mut c = ctx();
    c.mrs(2, 11, mr11);
    let o = 2 + c.t.tmrd + 2;
    c.mrs(o, 6, mr6);
    // the monitor is enabled by the second beat of the MRS (the device samples a column command on its falling slot)
    let t_en = c.h.edge(c.b + o + 1);
    let tdcmm = c.t.tdcmm_fs;
    pulses(&mut c, t_en + 200_000, per, hi, t_en + tdcmm + 100_000);
    c.h.keep_outs = true;
    let (t1, t2) = (t_en + tdcmm - 1, t_en + tdcmm);
    c.h.at(t1, Chg::Arfu(false));
    c.h.at(t2, Chg::Arfu(false));
    c.finish(o + 2 * (tdcmm / c.t.tck_fs) + 40);
    let d = |t| c.h.out_at(t).expect("no evaluation at the probe").derr.val;
    (d(t1), d(t2))
}

#[test]
fn dcm_reports_the_duty_cycle_after_tdcmm_exactly() {
    // no flip: the hysteresis is 0.8 % early: 49.2 % is already HIGH, 49.1 % LOW; nothing before tDCMM
    assert_eq!(measure(1_000_000, [492, 492].map(|x| x * 1000), 0, 0x52), (0, 0b11));
    assert_eq!(measure(1_000_000, [491, 491].map(|x| x * 1000), 0, 0x52), (0, 0));
    // flip: 0.8 % late: 50.8 % is HIGH, 50.7 % LOW
    assert_eq!(measure(1_000_000, [508, 508].map(|x| x * 1000), 0, 0xd2), (0, 0b11));
    assert_eq!(measure(1_000_000, [507, 507].map(|x| x * 1000), 0, 0xd2), (0, 0));
    // PC0 at 60 %, PC1 at 40 % (no flip)
    assert_eq!(measure(1_000_000, [600_000, 400_000], 0, 0x52), (0, 0b01));
}

#[test]
fn table_76_dcm_output_example_at_a_50_percent_duty_cycle() {
    // DCA code -7 .. +7 (MR11: 0001 .. 0111 = -1 .. -7, 1001 .. 1111 = +1 .. +7); no flip: 0 up to -2, then 1; flip: 0 up to +1, then 1
    let code = |s: i32| -> u64 { if s < 0 { (-s) as u64 } else if s > 0 { 8 | s as u64 } else { 0 } };
    for s in -7..=7 {
        let nf = measure(1_000_000, [500_000, 500_000], code(s) | code(s) << 4, 0x52).1 & 1;
        let fl = measure(1_000_000, [500_000, 500_000], code(s) | code(s) << 4, 0xd2).1 & 1;
        assert_eq!(nf, (s >= -1) as u64, "no flip, DCA {s}");
        assert_eq!(fl, (s >= 2) as u64, "flip, DCA {s}");
    }
}

// a DCA code at a clock below fCKDCA = 1200 MHz (tCK > 833.33 ps): 4800 Mb/s with tCK 833.336 ps against 833.332 ps
fn fckdca(tck: u64, mr: u64, op: u64) -> Vec<Rule> {
    let o = hbm4::Options { fast_init: Some((200_000_000, 2_000_000_000)), ..hbm4::Options::default() };
    let mut c = ctx_cfg(Config::with_options(Stack::G24H8, 4800, tck, Variant::Hbm4, o).unwrap(), WL, RL, 0, 0);
    c.mrs(2, mr, op);
    if mr == 6 {
        c.mrs(2 + 2 * ((2_000_000_000 + c.t.tck_fs) / c.t.tck_fs) + 8, 6, 0x12);
    }
    c.finish(2 * (2_000_000_000 / c.t.tck_fs) + 60);
    let mut v: Vec<Rule> = c.h.viol.iter().map(|v| v.rule).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn fckdca_is_exact_for_the_dca_codes_and_the_dcm() {
    for (mr, op) in [(11u64, 0x01u64), (10, 0x30), (6, 0x52)] {
        assert_eq!(fckdca(833_336, mr, op), vec![Rule::fCKDCA], "MR{mr} one step above the limit");
        let at = fckdca(833_332, mr, op);
        assert!(at.is_empty(), "MR{mr} at the limit: {at:?}");
    }
}
