// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 cases: clock and pin timing, power-up and reset, write / read data.
use super::Case;
use crate::common::ctx::*;
use crate::common::extra::*;
use crate::common::*;
use hbm4::{Rule, Stack, Variant};

// ------------------------------------------------------------------ clock and pin timing
fn c_tck(c: &mut Ctx, bad: bool) {
    let tck = c.t.tck_min_fs - 4 * bad as u64;
    c.h.retime_clock(tck);
    c.finish(40);
}
fn c_tch(c: &mut Ctx, bad: bool) {
    c.h.high_fs = Some((c.t.tck_fs * 45).div_ceil(100) - bad as u64);
    c.finish(40);
}
fn c_tcl(c: &mut Ctx, bad: bool) {
    c.h.high_fs = Some(c.t.tck_fs - ((c.t.tck_fs * 45).div_ceil(100) - bad as u64));
    c.finish(40);
}
fn c_tis(c: &mut Ctx, bad: bool) {
    c.h.ca_lead = Some(c.t.tis_fs - bad as u64);
    c.act(4, 0, 3);
    c.finish(40);
}
fn c_tih(c: &mut Ctx, bad: bool) {
    c.h.ca_lead = Some(c.t.tck_fs / 2 - c.t.tih_fs + bad as u64);
    c.act(4, 0, 3);
    c.finish(40);
}
fn c_tcipw(c: &mut Ctx, bad: bool) {
    let e = c.h.edge(c.b + 10);
    let w = c.t.tcipw_fs - bad as u64;
    let s = e - c.t.tis_fs;
    c.h.at(s, Chg::Row(R_RNOP | 0x200));
    c.h.at(s + w, Chg::Row(R_RNOP));
    c.finish(40);
}
fn wdqs_pulses(c: &mut Ctx, period: u64, hi: u64, n: u64) {
    let e0 = c.h.edge(c.b + 10);
    for j in 0..n {
        c.h.at(e0 + j * period, Chg::Wdqs(0, true));
        c.h.at(e0 + j * period + hi, Chg::Wdqs(0, false));
    }
    c.finish(60);
}
fn c_twdqs(c: &mut Ctx, bad: bool) {
    let p = c.t.twdqs_min_fs - 4 * bad as u64;
    wdqs_pulses(c, p, p / 2, 5);
}
fn c_twdqs_duty(c: &mut Ctx, bad: bool) {
    let p = c.t.tck_fs / 2;
    wdqs_pulses(c, p, (p * 45).div_ceil(100) - bad as u64, 5);
}
fn c_x_clock(c: &mut Ctx, bad: bool) {
    if bad {
        let t = c.h.edge(c.b + 10) + 100_000;
        c.h.at(t, Chg::CkX);
    }
    c.finish(40);
}
fn c_x_reset(c: &mut Ctx, bad: bool) {
    if bad {
        let t = c.h.edge(c.b + 10) + 100_000;
        c.h.at(t, Chg::ResetX);
    }
    c.finish(40);
}

// ------------------------------------------------------------------ power-up and reset
fn init_ctx(opt: impl FnOnce(&mut hbm4::Options), f: impl FnOnce(&mut H, &mut InitP)) -> (Ctx, u64) {
    let mut h = H::new(cfg_with(Stack::G24H8, rate(), Variant::Hbm4, opt));
    let mut p = h.default_init_p();
    f(&mut h, &mut p);
    let pdx = h.init_p(&p);
    (Ctx::raw(h, pdx), pdx)
}
fn c_tinit1(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|_| {}, |_, p| p.low_fs = 200_000_000 - bad as u64);
    *c = n;
    c.finish(40);
}
fn c_tinit2(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|_| {}, |_, p| p.ck_quiet_fs = Some(10_000_000 - bad as u64));
    *c = n;
    c.finish(40);
}
fn c_tinit7(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|_| {}, |h, p| p.rc_hold_fs = 2 * h.tck - bad as u64);
    *c = n;
    c.finish(40);
}
fn c_tinit3(c: &mut Ctx, bad: bool) {
    let tck = 625_000;
    let t3 = 1_251_000 + 40 * tck;
    let (n, _) = init_ctx(|o| o.fast_init = Some((200_000_000, t3)), |_, p| p.pdx_edge = bad.then_some(39));
    *c = n;
    c.finish(40);
}
fn c_tinit4(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|o| o.fast_init = Some((200_000_000, 1)), |_, p| p.pdx_edge = Some(10 - bad as u64));
    *c = n;
    c.finish(40);
}
fn c_tinit5(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|o| o.fast_init = Some((200_000_000, 1)), |_, p| p.pdx_edge = Some(12));
    *c = n;
    let o = 2 * (320 - bad as u64);
    c.mrs(o, 15, 0);
    c.finish(o + 100);
}
fn c_init_incomplete(c: &mut Ctx, bad: bool) {
    let (n, _) = init_ctx(|o| o.fast_init = Some((200_000_000, 1)), |_, p| p.pdx_edge = Some(12));
    *c = n;
    // the first MRS comes tINIT5 (200 ns) after PDX, 20 clocks of margin; the ACT 70 clocks later
    let m = 2 * (200_000_000 / c.t.tck_fs + 22);
    if !bad {
        c.mrs(m, 15, 0);
    }
    c.act(m + 140, 0, 3);
    c.finish(m + 240);
}
fn c_tpw_reset(c: &mut Ctx, bad: bool) {
    c.finish(40);
    let t = c.h.now + 1000;
    c.h.at(t, Chg::Reset(false));
    c.h.at(t, Chg::Ck(false));
    let rel = t + 1_000_000_000 - bad as u64;
    c.h.advance_to(rel - 1);
    c.h.at(rel, Chg::Reset(true));
    c.h.advance_to(rel + 1000);
}

// ------------------------------------------------------------------ write / read data
fn wr_ready(c: &mut Ctx) -> u64 {
    c.act(2, 0, 3);
    2 + c.t.trcdwr
}
fn wr_case(c: &mut Ctx, p: WrP) {
    let w = wr_ready(c);
    c.wr_p(w, 0, 3, &p);
    c.finish(w + 140);
}
fn c_tdqss(c: &mut Ctx, bad: bool) {
    let lim = c.t.tdqss_fs as i64;
    wr_case(c, WrP { skew: lim + bad as i64, ..Default::default() });
}
fn c_twpre1(c: &mut Ctx, bad: bool) {
    wr_case(c, if bad { WrP { pre: 6, stray: true, ..Default::default() } } else { WrP::default() });
}
fn c_twpst1(c: &mut Ctx, bad: bool) {
    wr_case(c, WrP { post: if bad { 2 } else { 4 }, ..Default::default() });
}
fn c_tdivw(c: &mut Ctx, bad: bool) {
    let off = (c.t.ui_fs / 2 - c.t.tdivw_fs / 2) as i64 + bad as i64;
    wr_case(c, WrP { beat_off: Some((3, off)), ..Default::default() });
}
fn c_tdipw(c: &mut Ctx, bad: bool) {
    let w = c.t.tdipw_fs - bad as u64;
    wr_case(c, WrP { glitch: Some((2 * c.t.ui_fs as i64, w)), ..Default::default() });
}
fn c_wr_strobe(c: &mut Ctx, bad: bool) {
    let w = wr_ready(c);
    if bad {
        c.wr_cmd(w, 0, 3, false);
    } else {
        c.wr(w, 0, 3, false);
    }
    c.finish(w + 140);
}
fn c_x_data(c: &mut Ctx, bad: bool) {
    wr_case(c, WrP { dq_x: bad, ..Default::default() });
}
fn rd_case(c: &mut Ctx, pre: i64, post: i64, stray: bool) {
    c.act(2, 0, 3);
    let r = 2 + c.t.trcdrd;
    c.rd_p(r, 0, 3, pre, post, stray);
    c.finish(r + 2 * (c.rl + 30));
}
fn c_twpre2(c: &mut Ctx, bad: bool) {
    if bad {
        rd_case(c, 30, 8, true)
    } else {
        rd_case(c, 32, 8, false)
    }
}
fn c_twpst2(c: &mut Ctx, bad: bool) {
    rd_case(c, 32, if bad { 6 } else { 8 }, false)
}

pub fn cases() -> Vec<Case> {
    vec![
        (Rule::tCK, &[], c_tck),
        (Rule::tCH, &[Rule::tCL], c_tch),
        (Rule::tCL, &[Rule::tCH], c_tcl),
        (Rule::tIS, &[], c_tis),
        (Rule::tIH, &[], c_tih),
        (Rule::tCIPW, &[], c_tcipw),
        (Rule::tWDQS, &[], c_twdqs),
        (Rule::tWDQS, &[], c_twdqs_duty),
        (Rule::x_clock, &[], c_x_clock),
        (Rule::x_clock, &[], c_x_reset),
        (Rule::tINIT1, &[], c_tinit1),
        (Rule::tINIT2, &[], c_tinit2),
        (Rule::tINIT7, &[], c_tinit7),
        (Rule::tINIT3, &[], c_tinit3),
        (Rule::tINIT4, &[], c_tinit4),
        (Rule::tINIT5, &[], c_tinit5),
        (Rule::init_incomplete, &[], c_init_incomplete),
        (Rule::tPW_RESET, &[], c_tpw_reset),
        (Rule::tDQSS, &[], c_tdqss),
        (Rule::tWPRE1, &[], c_twpre1),
        (Rule::tWPST1, &[], c_twpst1),
        (Rule::tDIVW, &[], c_tdivw),
        (Rule::tDIPW, &[], c_tdipw),
        (Rule::wr_strobe, &[Rule::tWPRE1, Rule::tWPST1], c_wr_strobe),
        (Rule::x_data, &[], c_x_data),
        (Rule::tWPRE2, &[], c_twpre2),
        (Rule::tWPST2, &[], c_twpst2),
    ]
}
