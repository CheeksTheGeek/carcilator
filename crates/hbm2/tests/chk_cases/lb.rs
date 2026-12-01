// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the loopback test modes (JESD235D §6.9, Table 105 notes 11 and 16): each is `bad` (one step inside the limit / on the violating side) or at the limit / legal.

use crate::Case;
use crate::chk_cases::case;
use crate::common::lbh::*;
use hbm2::command::{ColCmd, RowCmd};
use hbm2::port1500::op;
use hbm2::Rule;

const PER: u64 = 40_000;

pub fn lb_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    // DWORD_MISR captured tSMISR (100 ns, defined here) after the last data capture of a write, ps exact
    v.push(case(Rule::tSMISR, |bad| {
        let mut s = S::new(mr7(3, 1));
        s.h.nops_low(24);
        release_wrst(&mut s.h);
        s.h.wsp_wir(PER, ALL | op::DWORD_MISR as u16);
        s.h.rise_ps = s.h.wsp_t + 4 * s.h.tck;
        s.h.nops_low(8);
        let rise_cmd = s.h.rise_ps;
        s.wr(0, &wdata(1));
        let wl = s.h.ch.mode_registers().wl(s.h.cfg.variant) as u64;
        // the last of the four beats is captured by the WDQS edge 3 half clocks after the first
        let t_last = rise_cmd + wl * s.h.tck + 3 * s.h.tck / 2;
        let lim = s.h.ch.timings().ps("tSMISR") as u64;
        s.h.wsp_t = t_last + lim - bad as u64 - PER / 4;
        s.h.wsp_dr_bits(PER, true, &[false], false);
        let _ = s.finish();
        s.h
    }));
    // the AWORD modes are enabled at the port update; the first CK edge comes tCMISR (100 ns) later
    v.push(case(Rule::tCMISR, |bad| {
        let mut a = Aw::new(0x08);
        let u = a.h.wsp_t - PER / 4;
        let lim = a.h.ch.timings().ps("tCMISR") as u64;
        a.cycles_at(u + lim - bad as u64, &pat(4, 3));
        a.finish();
        a.h
    }));
    // RDA is not one of the allowed commands in a DWORD loopback mode; RD is
    v.push(case(Rule::lb_cmd, |bad| {
        let mut s = S::new(mr7(1, 1));
        if bad {
            let t = s.h.tgt(0, 0);
            s.h.tick_with(RowCmd::Rnop, ColCmd::Rd { t, col: 0, ap: true }, false);
            s.gap();
        } else {
            s.rd(0);
        }
        let _ = s.finish();
        s.h
    }));
    // ... and an MRS to MR3 against the MR7 MRS
    v.push(case(Rule::lb_cmd, |bad| {
        let mut s = S::new(mr7(1, 1));
        let op = if bad { ColCmd::Mrs { mr: 3, op: 30 } } else { ColCmd::Mrs { mr: 7, op: mr7(1, 1) } };
        s.h.tick_with(RowCmd::Rnop, op, false);
        s.gap();
        let _ = s.finish();
        s.h
    }));
    // the AWORD modes enabled while MR7 enables the DWORD loopback
    v.push(case(Rule::lb_both, |bad| {
        let mut a = Aw::new_with(0x08, if bad { Some(mr7(0, 1)) } else { None });
        a.finish();
        a.h
    }));
    // AWORD enabled outside power-down (normal operation, CK stopped for the port) against the legal entry
    v.push(case(Rule::aword_entry, |bad| {
        if bad {
            let mut h = make();
            h.clock_on = false;
            release_wrst(&mut h);
            h.wsp_wir(PER, ALL | op::AWORD_MISR_CONFIG as u16);
            h.wsp_dr_bits(PER, false, &(0..8).map(|i| 0x08u8 >> i & 1 == 1).collect::<Vec<_>>(), true);
            h
        } else {
            let mut a = Aw::new(0x08);
            a.finish();
            a.h
        }
    }));
    // Register mode write with parity latency 2 (§6.9.4.2: only PL = 0) against PL 0
    v.push(case(Rule::lb_pl, |bad| {
        let mut s = S::with(mr7(2, 1), move |m| {
            m.dq_par_w = true;
            m.pl = if bad { 2 } else { 0 };
        });
        s.wr(0, &wdata(5));
        let _ = s.finish();
        s.h
    }));
    v
}
