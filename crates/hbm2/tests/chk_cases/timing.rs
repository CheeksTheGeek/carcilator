// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: row, column and refresh timing rules.

use super::*;
use hbm2::{Mode, Rule, Variant};

pub fn timing_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();

    // ---- row access
    v.push(case(Rule::tRC, |bad| {
        let mut h = pc(&[("tRC", 60_000)]);
        let trc = h.ch.cks().trc;
        let tras = h.ch.cks().tras as u64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        row_at(&mut h, a + tras, |h| h.pre(0, 0));
        act_at(&mut h, at(a, trc, bad), 0, 0, 2);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRAS, |bad| {
        let mut h = pc(&[]);
        let tras = h.ch.cks().tras;
        let a = act_at(&mut h, 40, 0, 0, 1);
        row_at(&mut h, at(a, tras, bad), |h| h.pre(0, 0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRAS_max, |bad| {
        let mut h = pc(&[]);
        let lim = (9 * h.ch.cks().trefi_ps) as u64 / h.tck;
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.extra_ps = bad as i64; // ps limit: the PRE comes lim + 1 ps after the ACT
        row_at(&mut h, a + lim, |h| h.pre(0, 0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRP, |bad| {
        let mut h = pc(&[]);
        let (tras, trp) = (h.ch.cks().tras as u64, h.ch.cks().trp);
        let a = act_at(&mut h, 40, 0, 0, 1);
        let p = row_at(&mut h, a + tras, |h| h.pre(0, 0));
        act_at(&mut h, at(p, trp, bad), 0, 0, 2);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRCDRD, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trcdrd;
        let a = act_at(&mut h, 40, 0, 0, 1);
        rd_at(&mut h, at(a, t, bad), 0, 0);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tRCDWR, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trcdwr;
        let a = act_at(&mut h, 40, 0, 0, 1);
        wr_at(&mut h, at(a, t, bad), 0, 0);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tRRDS, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trrds;
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, at(a, t, bad), 0, 4, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRRDL, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trrdl;
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, at(a, t, bad), 0, 1, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tFAW, |bad| {
        let mut h = pc(&[("tFAW", 24_000)]);
        let (s, faw) = (h.ch.cks().trrds as u64, h.ch.cks().tfaw);
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + s, 0, 4, 1);
        act_at(&mut h, a + 2 * s, 0, 8, 1);
        act_at(&mut h, a + 3 * s, 0, 12, 1);
        act_at(&mut h, at(a, faw, bad), 0, 5, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRTPL, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trtpl[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        row_at(&mut h, at(r, t, bad), |h| h.pre(0, 0));
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tRTPS, |bad| {
        let mut h = mk(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "1.0G", &[("tRC", 20_000)], |s| s.bg = false);
        let t = h.ch.cks().trtps[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        row_at(&mut h, at(r, t, bad), |h| h.pre(0, 0));
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tWR, |bad| {
        let mut h = pc(&[]);
        let twr = h.ch.cks().twr;
        let wl = h.ch.mode_registers().wl(Variant::Hbm2) as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let w = wr_at(&mut h, a + 30, 0, 0);
        row_at(&mut h, at(w, wl + 2 + twr, bad), |h| h.pre(0, 0));
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tAPRP, |bad| {
        let mut h = pc(&[]);
        let (t, trp) = (h.ch.cks().trtpl[1], h.ch.cks().trp);
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 40);
        let r = h.rd(0, 0, 1, true);
        act_at(&mut h, at(at(r, t, false), trp, bad), 0, 0, 2);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tAPRP, |bad| {
        let mut h = pc(&[]);
        let (trp, twr) = (h.ch.cks().trp, h.ch.mode_registers().wr().unwrap() as i64);
        let wl = h.ch.mode_registers().wl(Variant::Hbm2) as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 30);
        let d = wdata(&h);
        let w = h.wr(0, 0, 1, true, &d);
        act_at(&mut h, at(w, wl + 2 + twr + trp, bad), 0, 0, 2);
        settle(&mut h, 40);
        h
    }));

    // ---- column access
    v.push(case(Rule::tCCDS, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tccds[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 4, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        rd_at(&mut h, at(r, t, bad), 0, 4);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tCCDS, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tccds[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 4, 1);
        let w = wr_at(&mut h, a + 40, 0, 0);
        wr_at(&mut h, at(w, t, bad), 0, 4);
        settle(&mut h, 60);
        h
    }));
    v.push(case(Rule::tCCDL, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tccdl[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 1, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        rd_at(&mut h, at(r, t, bad), 0, 1);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tCCDL, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tccdl[1];
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 1, 1);
        let w = wr_at(&mut h, a + 40, 0, 0);
        wr_at(&mut h, at(w, t, bad), 0, 1);
        settle(&mut h, 60);
        h
    }));
    v.push(case(Rule::tCCDR, |bad| {
        let mut h = mk(Variant::Hbm2, Mode::PseudoChannel, "8H-8Gb", "2.0G", &[("tRC", 20_000)], |_| {});
        let t = h.ch.cks().tccdr;
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 16, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        rd_at(&mut h, at(r, t, bad), 0, 16);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tWTRS, |bad| {
        let mut h = pc(&[]);
        let twtr = h.ch.cks().twtrs;
        let wl = h.ch.mode_registers().wl(Variant::Hbm2) as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 4, 1);
        let w = wr_at(&mut h, a + 40, 0, 0);
        rd_at(&mut h, at(w, wl + 2 + twtr, bad), 0, 4);
        settle(&mut h, 60);
        h
    }));
    v.push(case(Rule::tWTRL, |bad| {
        let mut h = pc(&[]);
        let twtr = h.ch.cks().twtrl;
        let wl = h.ch.mode_registers().wl(Variant::Hbm2) as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 1, 1);
        let w = wr_at(&mut h, a + 40, 0, 0);
        rd_at(&mut h, at(w, wl + 2 + twtr, bad), 0, 1);
        settle(&mut h, 60);
        h
    }));
    v.push(case(Rule::tRTW, |bad| {
        let mut h = pc(&[]);
        let c = h.ch.cks().clone();
        let (rl, wl) = (h.ch.mode_registers().rl(Variant::Hbm2).unwrap() as i64, h.ch.mode_registers().wl(Variant::Hbm2) as i64);
        let tck = h.tck as i64;
        let ps = (rl + 2 - wl) * tck + c.tdqss_min + tck / 2 + c.tdqsck_max + c.tdqsq_max;
        let need = hbm2::timing::nck_ru(ps, tck);
        let a = act_at(&mut h, 40, 0, 0, 1);
        act_at(&mut h, a + 8, 0, 4, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        wr_at(&mut h, at(r, need, bad), 0, 4);
        settle(&mut h, 60);
        h
    }));

    // ---- refresh
    v.push(case(Rule::tRFC, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trfc;
        let r = row_at(&mut h, 40, |h| h.rf(0));
        act_at(&mut h, at(r, t, bad), 0, 0, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRFC, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trfc;
        let r = row_at(&mut h, 40, |h| h.rf(0));
        row_at(&mut h, at(r, t, bad), |h| h.rf(0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRFCSB, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trfcsb;
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        act_at(&mut h, at(r, t, bad), 0, 0, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRREFD, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trrefd;
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        row_at(&mut h, at(r, t, bad), |h| h.refsb(0, 4));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRREFD, |bad| {
        // REFSB to ACT of another bank (no imPRE)
        let mut h = pc(&[]);
        let t = h.ch.cks().trrefd;
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        act_at(&mut h, at(r, t, bad), 0, 4, 1);
        settle(&mut h, 4);
        h
    }));
    v
}
