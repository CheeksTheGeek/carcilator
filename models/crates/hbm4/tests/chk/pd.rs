// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 cases: mode registers, power-down, self refresh.
use super::Case;
use crate::common::ctx::*;
use crate::common::*;
use hbm4::Rule;

/// Earliest even slot `p` whose PDE/SRE second slot (p + 1) is at least `l` after `from`.
fn pe(from: u64, l: u64) -> u64 {
    even(from + l - 1)
}

fn rd_lat(c: &Ctx) -> u64 {
    2 * (c.rl + c.pl + 2 + ru(c.t.tdqss_fs + 2_500_000, c.t.tck_fs))
}

// ------------------------------------------------------------------ mode register set
fn c_tmrd(c: &mut Ctx, bad: bool) {
    c.mrs(2, 15, 0);
    c.mrs(2 + c.t.tmrd - 2 * bad as u64, 15, 0);
    c.finish(2 + c.t.tmrd + 100);
}
fn c_tmod(c: &mut Ctx, bad: bool) {
    c.mrs(2, 15, 0);
    c.act(2 + c.t.tmod - 2 * bad as u64 + 2, 0, 3);
    c.finish(2 + c.t.tmod + 100);
}
fn c_trdmrs(c: &mut Ctx, bad: bool) {
    *c = ctx_lat(6, 60);
    c.act(2, 0, 3);
    let r = c.t.trcdrd + 2;
    c.rd(r, 0, 3, true);
    let l = rd_lat(c);
    c.mrs(r + l - 2 * bad as u64, 15, 0);
    c.finish(r + l + 100);
}
fn c_mrs_banks(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let p = 2 + c.t.tras;
    c.prepb(p, 0, 3);
    let idle = even(p + c.t.trp);
    c.mrs(idle - 2 * bad as u64, 15, 0);
    c.finish(idle + 100);
}
fn c_mr_reserved(c: &mut Ctx, bad: bool) {
    // MR5 OP[7:4] are RFU
    let v = ru(c.t.trtp_fs, c.t.tck_fs);
    c.mrs(2, 5, if bad { 0x10 | v } else { v });
    c.finish(100);
}
fn c_mr_latency(c: &mut Ctx, bad: bool) {
    c.mrs(2, 2, if bad { 16 } else { 17 });
    c.finish(100);
}
fn c_mr_wr(c: &mut Ctx, bad: bool) {
    let need = ru(c.t.twr_fs, c.t.tck_fs);
    c.mrs(2, 3, need - bad as u64);
    c.finish(100);
}
fn c_mr_ras(c: &mut Ctx, bad: bool) {
    let need = ru(c.t.tras_fs, c.t.tck_fs);
    c.mrs(2, 4, need - bad as u64);
    c.finish(100);
}
fn c_mr_rtp(c: &mut Ctx, bad: bool) {
    let need = ru(c.t.trtp_fs, c.t.tck_fs).max(2);
    assert!(need > 2, "tRTP must exceed the register minimum at this rate");
    c.mrs(2, 5, need - bad as u64);
    c.finish(100);
}
fn c_mr_combination(c: &mut Ctx, bad: bool) {
    // ECC engine test mode (MR9 OP2) needs severity reporting (OP1)
    c.mrs(2, 9, if bad { 0x04 } else { 0x06 });
    c.finish(100);
}

// ------------------------------------------------------------------ power-down
fn pd_to(c: &mut Ctx, p: u64, x: u64) {
    c.pde(p);
    c.hold(p + 2, x);
}
fn c_tpd(c: &mut Ctx, bad: bool) {
    let x = c.t.tpd + 4 - 2 * bad as u64;
    pd_to(c, 2, x);
    c.finish(x + 1);
}
fn c_tpd_max(c: &mut Ctx, bad: bool) {
    c.refab(2, 0);
    c.refab(4, 1);
    let p = 2 + c.t.trfcab + 4;
    let e = p + 1;
    let x = e + c.t.tpd_max - 1 + 2 * bad as u64;
    pd_to(c, p, x);
    c.finish(x + 1);
}
fn c_txp(c: &mut Ctx, bad: bool) {
    let x = c.t.tpd + 4;
    pd_to(c, 2, x);
    let first = x + c.t.txp - 2 * bad as u64;
    c.act(first + 2, 0, 3);
    c.finish(first + 100);
}
fn c_tcpded(c: &mut Ctx, bad: bool) {
    let e = 3;
    c.pde(2);
    let slot = if bad { e + 1 } else { e + c.t.tcpded };
    c.hold(4, slot);
    c.row_at(slot, hbm4_row_refpb());
    c.hold(slot + 1, slot + 20);
    c.finish(slot + 20);
}
fn hbm4_row_refpb() -> u64 {
    r_refpb(0, 0, 3)
}
fn ck_stop_case(c: &mut Ctx, bad: bool, sr: bool) {
    let need = if sr { c.t.tcksre } else { c.t.tckpde };
    if sr {
        c.sre(2);
    } else {
        c.pde(2);
    }
    // edges counted after the entry (hc 3): 4..S
    let s = 3 + need - bad as u64;
    c.stop_ck(s, s + 40);
    let x = even(s + 40 + 12);
    c.hold(4, x);
    c.finish(x + 1);
}
fn c_tckpde(c: &mut Ctx, bad: bool) {
    ck_stop_case(c, bad, false)
}
fn c_tcksre(c: &mut Ctx, bad: bool) {
    ck_stop_case(c, bad, true)
}
fn ck_restart_case(c: &mut Ctx, bad: bool, sr: bool) {
    if sr {
        c.sre(2);
    } else {
        c.pde(2);
    }
    let (s, r) = (60, 100);
    c.stop_ck(s, r);
    let need = if sr { c.t.tcksrx } else { c.t.tckpdx };
    // R is the first rising edge; the exit edge must be the `need/2`-th rising edge
    let x = r + need - 2 * bad as u64 - 2;
    c.hold(4, x);
    c.finish(x + 1);
}
fn c_tckpdx(c: &mut Ctx, bad: bool) {
    ck_restart_case(c, bad, false)
}
fn c_tcksrx(c: &mut Ctx, bad: bool) {
    ck_restart_case(c, bad, true)
}
fn c_tactpde(c: &mut Ctx, _bad: bool) {
    c.act(2, 0, 3);
    // the earliest legal PDE slot after the ACT's third slot is 2 half clocks later: the limit cannot be violated
    c.pde(4);
    c.hold(6, 400);
    c.finish(300);
}
fn c_tprpdef(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let f = 2 + c.t.tras + (1 - (c.t.tras & 1)); // an odd (falling) hc
    c.prepb(f, 0, 3);
    let p = f + if bad { 1 } else { 3 };
    c.pde(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_tprpder(c: &mut Ctx, _bad: bool) {
    c.act(2, 0, 3);
    let p = even(2 + c.t.tras);
    c.prepb(p, 0, 3);
    c.pde(p + 2);
    c.hold(p + 4, p + 400);
    c.finish(p + 300);
}
fn c_trefpde(c: &mut Ctx, _bad: bool) {
    c.refab(2, 0);
    c.pde(4);
    c.hold(6, 400);
    c.finish(300);
}
fn c_trefpbpde(c: &mut Ctx, _bad: bool) {
    c.refpb(2, 0, 3);
    c.pde(4);
    c.hold(6, 400);
    c.finish(300);
}
fn c_tmrspde(c: &mut Ctx, bad: bool) {
    c.mrs(2, 15, 0);
    let p = pe(2, c.t.tmod) - 2 * bad as u64;
    c.pde(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_trdpde(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let r = c.t.trcdrd + 2;
    c.rd(r, 0, 3, false);
    let l = rd_lat(c);
    let p = pe(r, l) - 2 * bad as u64;
    c.pde(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_twrpde(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = c.t.trcdwr + 2;
    c.wr(w, 0, 3, false);
    let l = 2 * (c.wl + c.pl + 3) + c.t.twr;
    let p = pe(w, l) - 2 * bad as u64;
    c.pde(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_twrapde(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = even(2 + c.t.tras);
    c.wr(w, 0, 3, true);
    let l = 2 * (c.wl + c.pl + 3 + ru(c.t.twr_fs, c.t.tck_fs));
    let p = pe(w, l) - 2 * bad as u64;
    c.pde(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}

// ------------------------------------------------------------------ self refresh
fn c_tcksr(c: &mut Ctx, bad: bool) {
    let x = c.t.tcksr + 4 - 2 * bad as u64;
    c.sre(2);
    c.hold(4, x);
    c.finish(x + 1);
}
fn sr_exit(c: &mut Ctx) -> u64 {
    let x = c.t.tcksr + 4;
    c.sre(2);
    c.hold(4, x);
    x
}
fn c_txs(c: &mut Ctx, bad: bool) {
    let x = sr_exit(c);
    let first = x + c.t.txs - 2 * bad as u64;
    c.act(first + 2, 0, 3);
    c.finish(first + 100);
}
fn c_txsmrs(c: &mut Ctx, bad: bool) {
    let x = sr_exit(c);
    c.mrs(x + c.t.txsmrs - 2 * bad as u64, 15, 0);
    c.finish(x + c.t.txsmrs + 100);
}
fn c_pd_state(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let p = 2 + c.t.tras;
    c.prepb(p, 0, 3);
    let idle = even(p + c.t.trp);
    let p = if bad { 2 + 2 } else { idle };
    c.sre(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_trdsre(c: &mut Ctx, bad: bool) {
    *c = ctx_lat(6, 60);
    c.act(2, 0, 3);
    let r = even(2 + c.t.tras);
    c.rd(r, 0, 3, true);
    let l = 2 * (c.rl + c.pl + 3);
    let p = pe(r, l) - 2 * bad as u64;
    c.sre(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_twrsre(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = even(2 + c.t.tras);
    c.wr(w, 0, 3, false);
    c.prepb(w + 2 * (c.wl + 2) + c.t.twr, 0, 3);
    let l = 2 * (c.wl + c.pl + 3) + c.t.twr + c.t.trp;
    let p = pe(w, l) - 2 * bad as u64;
    c.sre(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}
fn c_twrasre(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = even(2 + c.t.tras);
    c.wr(w, 0, 3, true);
    let l = 2 * (c.wl + c.pl + 3 + ru(c.t.twr_fs, c.t.tck_fs)) + c.t.trp;
    let p = pe(w, l) - 2 * bad as u64;
    c.sre(p);
    c.hold(p + 2, p + 400);
    c.finish(p + 300);
}

pub fn cases() -> Vec<Case> {
    vec![
        (Rule::tMRD, &[], c_tmrd),
        (Rule::tMOD, &[], c_tmod),
        (Rule::tRDMRS, &[], c_trdmrs),
        (Rule::mrs_banks, &[], c_mrs_banks),
        (Rule::mr_reserved, &[], c_mr_reserved),
        (Rule::mr_latency, &[], c_mr_latency),
        (Rule::mr_wr, &[], c_mr_wr),
        (Rule::mr_ras, &[], c_mr_ras),
        (Rule::mr_rtp, &[], c_mr_rtp),
        (Rule::mr_combination, &[], c_mr_combination),
        (Rule::tPD, &[], c_tpd),
        (Rule::tPD_max, &[], c_tpd_max),
        (Rule::tXP, &[], c_txp),
        (Rule::tCPDED, &[], c_tcpded),
        (Rule::tCKPDE, &[], c_tckpde),
        (Rule::tCKSRE, &[], c_tcksre),
        (Rule::tCKPDX, &[], c_tckpdx),
        (Rule::tCKSRX, &[], c_tcksrx),
        (Rule::tPRPDEF, &[], c_tprpdef),
        (Rule::tMRSPDE, &[Rule::tMOD], c_tmrspde),
        (Rule::tRDPDE, &[], c_trdpde),
        (Rule::tWRPDE, &[], c_twrpde),
        (Rule::tWRAPDE, &[], c_twrapde),
        (Rule::tCKSR, &[], c_tcksr),
        (Rule::tXS, &[], c_txs),
        (Rule::tXSMRS, &[], c_txsmrs),
        (Rule::pd_state, &[], c_pd_state),
        (Rule::tRDSRE, &[], c_trdsre),
        (Rule::tWRSRE, &[Rule::pd_state], c_twrsre),
        (Rule::tWRASRE, &[Rule::pd_state], c_twrasre),
    ]
}

/// Rules whose limit lies below the smallest spacing the command bus allows: the at-limit (earliest legal) run must be silent; no negative exists.
pub fn unreachable() -> Vec<super::Unreachable> {
    vec![
        (Rule::tACTPDE, c_tactpde),
        (Rule::tPRPDER, c_tprpder),
        (Rule::tREFPDE, c_trefpde),
        (Rule::tREFPBPDE, c_trefpbpde),
    ]
}
