// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 cases: refresh, refresh management, command legality and modes.
use super::Case;
use crate::common::ctx::*;
use crate::common::*;
use hbm4::{Rule, Variant};

/// One REFpb set over the 16 banks of SID 0 starting at offset `s`; returns the offset of the last REFpb.
fn refpb_set(c: &mut Ctx, s: u64) -> u64 {
    let mut o = s;
    for k in 0..16u64 {
        o = s + k * c.t.trrefd;
        c.refpb(o, 0, k);
    }
    o
}

fn c_refpb_set(c: &mut Ctx, bad: bool) {
    if bad {
        c.refpb(2, 0, 0);
        c.refpb(2 + c.t.trfcpb, 0, 0);
        c.finish(2 + 2 * c.t.trfcpb);
    } else {
        let l = refpb_set(c, 2);
        c.refpb(l + c.t.trfcpb, 0, 0);
        c.finish(l + 2 * c.t.trfcpb);
    }
}

fn c_trefi_burst_pb(c: &mut Ctx, bad: bool) {
    let n = 9 + bad as u64;
    let mut s = 2;
    for _ in 0..n {
        let l = refpb_set(c, s);
        s = l + c.t.trfcpb;
    }
    c.finish(s + 20);
}

fn c_trefi_burst_ab(c: &mut Ctx, bad: bool) {
    let n = 9 + bad as u64;
    for k in 0..n {
        c.refab(2 + k * c.t.trfcab, 0);
    }
    c.finish(2 + n * c.t.trfcab + 20);
}

fn c_trefi_post(c: &mut Ctx, bad: bool) {
    c.refab(2, 0);
    c.refab(4, 1);
    c.finish(2 + c.t.tpd_max + 1 + 2 * bad as u64);
}

fn c_tras_max(c: &mut Ctx, bad: bool) {
    *c = ctx_opt(|o| o.refresh_gap_check = false);
    c.act(2, 0, 3);
    c.finish(2 + c.t.tras_max + 1 + 2 * bad as u64);
}

fn c_raammt(c: &mut Ctx, bad: bool) {
    *c = ctx_opt(|o| {
        o.dev_id.raaimt = 0;
        o.dev_id.raammt = 0;
    });
    let n = 96 + bad as u64;
    for k in 0..n {
        let a = 2 + k * c.t.trc;
        c.act(a, 0, 3);
        c.prepb(a + c.t.tras, 0, 3);
    }
    c.finish(2 + n * c.t.trc + 20);
}

fn c_rfm_level(c: &mut Ctx, bad: bool) {
    let mut at = 2;
    if bad {
        c.act(2, 0, 3);
        c.prepb(2 + c.t.tras, 0, 3);
        at = even(2 + c.t.tras + c.t.trp);
    }
    c.mrs(at, 8, 0x10);
    c.finish(at + 100);
}

fn drfm_ctx() -> Ctx {
    ctx_full(hbm4::Stack::G24H8, rate(), WL, RL, 0, 0x08)
}

fn c_drfm_row(c: &mut Ctx, bad: bool) {
    *c = drfm_ctx();
    c.act_row(2, 0, 3, 5);
    c.act_drfm(2 + c.t.trrdl, 0, 3, if bad { 6 } else { 5 });
    c.finish(300);
}

fn c_tdrfm2pre(c: &mut Ctx, bad: bool) {
    *c = drfm_ctx();
    c.act_row(2, 0, 3, 5);
    let cap = even(2 + c.t.tras - 10);
    c.act_drfm(cap, 0, 3, 5);
    c.prepb(cap + c.t.tdrfm2pre - bad as u64, 0, 3);
    c.finish(cap + c.t.tdrfm2pre + 100);
}

fn c_tdrfm(c: &mut Ctx, bad: bool) {
    *c = drfm_ctx();
    c.act_row(2, 0, 3, 5);
    let cap = even(2 + c.t.tras - 10);
    c.act_drfm(cap, 0, 3, 5);
    let p = cap + c.t.tdrfm2pre;
    c.prepb(p, 0, 3);
    let r = even(p + c.t.trp);
    c.rfmpb(r, 0, 3);
    let busy = c.t.tdrfm_per_row * 2;
    c.act(r + busy - 2 * bad as u64, 0, 3);
    c.finish(r + busy + 100);
}

fn c_state(c: &mut Ctx, bad: bool) {
    if !bad {
        c.act(2, 0, 3);
    }
    let r = 2 + c.t.trcdrd;
    c.rd(r, 0, 3, false);
    c.finish(r + 100);
}

fn c_ap_illegal(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    c.act(2 + c.t.trrds, 0, 8);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 3, true);
    if bad {
        c.rd(r + c.t.tccdl, 0, 3, false);
    } else {
        c.rd(r + c.t.tccds, 0, 8, false);
    }
    c.finish(r + 150);
}

fn c_sid_invalid(c: &mut Ctx, bad: bool) {
    c.act_row(2, 0, 3, if bad { 0x3000 } else { 0x2fff });
    c.finish(100);
}

fn c_cmd_reserved(c: &mut Ctx, bad: bool) {
    if bad {
        c.h.col.insert(c.b + 2, (0b110, 0));
        c.h.col.insert(c.b + 3, (0b110, 0));
    }
    c.finish(60);
}

fn c_x_cmd(c: &mut Ctx, bad: bool) {
    if bad {
        c.h.xrow.push(c.b + 4);
    }
    c.finish(60);
}

fn c_act_second(c: &mut Ctx, bad: bool) {
    c.act(4, 0, 3);
    if bad {
        c.row_at(3, 0b1100);
    }
    c.finish(100);
}

fn c_pre_pair(c: &mut Ctx, bad: bool) {
    c.refab(2, 0);
    c.prepb(3, if bad { 0 } else { 1 }, 3);
    c.finish(60);
}

fn c_mode_cmd(c: &mut Ctx, bad: bool) {
    c.mrs(2, 8, 0x08);
    let a = 2 + c.t.tmod + 4;
    if bad {
        c.act(a, 0, 3);
    } else {
        c.refpb(a, 0, 3);
    }
    c.finish(a + 100);
}

fn c_toscal(c: &mut Ctx, bad: bool) {
    c.mrs(2, 8, 0x02);
    let mut a = 2 + c.t.tmod + 4;
    if !bad {
        c.mrs(2 + c.t.tmrd, 8, 0x00);
        a += c.t.tmrd;
    }
    c.act(a, 0, 3);
    c.finish(a + 100);
}

fn c_tdcmm(c: &mut Ctx, bad: bool) {
    c.mrs(2, 6, 0x52);
    let hold = even((c.t.tdcmm_fs).div_ceil(c.t.tck_fs / 2));
    c.mrs(2 + hold - 2 * bad as u64, 6, 0x12);
    c.finish(2 + hold + 100);
}

fn c_ecs(c: &mut Ctx, bad: bool) {
    c.mrs(2, 9, 0x10);
    let r = 2 + c.t.tmod + 4;
    c.refab(r, 0);
    let m = r + c.t.trfcab;
    c.mrs(m, 9, if bad { 0x50 } else { 0x10 });
    c.finish(m + 100);
}

fn c_sphbm4(c: &mut Ctx, bad: bool) {
    *c = ctx_cfg(cfg_with(hbm4::Stack::G24H8, rate(), Variant::Sphbm4Hbi, |_| {}), WL, RL, 0, 0);
    c.mrs(2, 0, if bad { 0x02 } else { 0x00 });
    c.finish(100);
}

/// A DCA code (MR11) at 4800 Mb/s with tCK 833.336 ps (below fCKDCA = 1200 MHz) against 833.332 ps (at the limit, the grid of the clock is 4 fs).
fn c_fckdca(c: &mut Ctx, bad: bool) {
    let tck = if bad { 833_336 } else { 833_332 };
    *c = ctx_cfg(hbm4::Config::with_options(hbm4::Stack::G24H8, 4800, tck, Variant::Hbm4, hbm4::Options { fast_init: Some((200_000_000, 2_000_000_000)), ..hbm4::Options::default() }).unwrap(), WL, RL, 0, 0);
    c.mrs(2, 11, 0x01);
    c.finish(100);
}

fn c_twrmrs(c: &mut Ctx, _bad: bool) {
    c.act(2, 0, 3);
    let w = even(2 + c.t.tras);
    c.wr(w, 0, 3, false);
    let p = w + 2 * (c.wl + 2) + c.t.twr;
    c.prepb(p, 0, 3);
    c.mrs(even(p + c.t.trp), 15, 0);
    c.finish(p + 300);
}

pub fn cases() -> Vec<Case> {
    vec![
        (Rule::refpb_set, &[], c_refpb_set),
        (Rule::tREFI_burst, &[], c_trefi_burst_pb),
        (Rule::tREFI_post, &[], c_trefi_post),
        (Rule::tRAS_max, &[], c_tras_max),
        (Rule::raa_mmt, &[], c_raammt),
        (Rule::rfm_level, &[], c_rfm_level),
        (Rule::drfm_row, &[], c_drfm_row),
        (Rule::tDRFM2PRE, &[], c_tdrfm2pre),
        (Rule::tDRFM, &[], c_tdrfm),
        (Rule::state, &[], c_state),
        (Rule::ap_illegal, &[], c_ap_illegal),
        (Rule::sid_invalid, &[], c_sid_invalid),
        (Rule::cmd_reserved, &[], c_cmd_reserved),
        (Rule::x_cmd, &[], c_x_cmd),
        (Rule::act_second, &[], c_act_second),
        (Rule::pre_pair, &[], c_pre_pair),
        (Rule::mode_cmd, &[], c_mode_cmd),
        (Rule::tOSCAL, &[], c_toscal),
        (Rule::tDCMM, &[], c_tdcmm),
        (Rule::fCKDCA, &[], c_fckdca),
        (Rule::ecs_order, &[], c_ecs),
        (Rule::sphbm4_pins, &[], c_sphbm4),
    ]
}

/// The all-bank burst limit is a second case for the same rule `tREFI(burst)`.
pub fn extra() -> Vec<Case> {
    vec![(Rule::tREFI_burst, &[], c_trefi_burst_ab)]
}

pub fn unreachable() -> Vec<super::Unreachable> {
    vec![(Rule::tWRMRS, c_twrmrs)]
}
