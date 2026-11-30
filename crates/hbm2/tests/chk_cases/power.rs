// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: power-down, self refresh, refresh interval rules.

use super::*;
use hbm2::command::{ColCmd, RowCmd};
use hbm2::{Mode, Rule, Variant};

/// Enter power-down at cycle `base + 40`, stay `low` cycles (>= tCPDED), exit: returns (entry, exit) cycles.
fn pd(h: &mut Harness, low: u64) -> (u64, u64) {
    let p = row_at(h, 40, |h| h.pde());
    h.nops_low(low - 1);
    let e = h.exit();
    (p, e)
}

pub fn power_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();

    v.push(case(Rule::tXP, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().txp;
        let (_, e) = pd(&mut h, 20);
        h.until(at(e, t, bad));
        let n = h.act(0, 0, 1);
        let _ = n;
        settle(&mut h, 4);
        h
    }));
    v.push(case_s(Rule::tCKE, &[Rule::tPD], |bad| {
        let mut h = pc(&[]);
        let p = row_at(&mut h, 40, |h| h.pde());
        // the CKE LOW pulse is a ps limit (7.5 ns): 5 clocks, one clock stretched, then the exit: 7500 - bad ps
        h.nops_low(5);
        h.extra_ps = 500 - bad as i64;
        h.nop_cke(false);
        let e = h.exit();
        assert_eq!(e, p + 7);
        settle(&mut h, 20);
        h
    }));
    v.push(case_s(Rule::tPD, &[Rule::tCKE], |bad| {
        let mut h = pc(&[]);
        let p = row_at(&mut h, 40, |h| h.pde());
        h.nops_low(5);
        h.extra_ps = 500 - bad as i64;
        h.nop_cke(false);
        h.exit();
        let _ = p;
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tCPDED, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tcpded;
        let p = row_at(&mut h, 40, |h| h.pde());
        for k in 1..=t as u64 + 1 {
            if k == t as u64 + 1 - bad as u64 {
                // a command on the row bus while CKE is LOW: the last clock of the tCPDED window (bad) or the first one after it
                h.tick_with(RowCmd::Reserved(0), ColCmd::Cnop, false);
            } else {
                h.nop_cke(false);
            }
        }
        h.nops_low(10);
        h.exit();
        let _ = p;
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tPD_max, |bad| {
        let mut h = pc(&[]);
        let max = 9 * h.ch.cks().trefi_ps as u64 / h.tck;
        let p = row_at(&mut h, 40, |h| h.pde());
        h.nops_low(max - 2);
        h.extra_ps = bad as i64; // ps limit: the power-down lasts 9 x tREFI + 1 ps
        h.nops_low(1);
        let e = h.exit();
        assert_eq!(e - p, max);
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tACTPDE, |_bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 1);
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tPRPDE, |_bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        let p = row_at(&mut h, a + 40, |h| h.pre(0, 0));
        h.until(p + 1);
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tREFPDE, |_bad| {
        let mut h = pc(&[]);
        let r = row_at(&mut h, 40, |h| h.rf(0));
        h.until(r + 1);
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tREFSBPDE, |_bad| {
        let mut h = pc(&[]);
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        h.until(r + 1);
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tIMPREPDE, |bad| {
        let mut h = pc(&[]);
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let x = act_at(&mut h, a + 40, 0, 0, 2);
        h.until(at(x, imprp + 1, bad));
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tMRSPDE, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tmod;
        let m = row_at(&mut h, 40, |h| h.mrs(1, 16));
        h.until(at(m, t, bad));
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tRDPDE, |bad| {
        let mut h = pc(&[]);
        let rl = h.ch.mode_registers().rl(Variant::Hbm2).unwrap() as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let r = rd_at(&mut h, a + 40, 0, 0);
        h.until(at(r, rl + 2 + 1, bad));
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 30);
        h
    }));
    v.push(case(Rule::tWRPDE, |bad| {
        let mut h = pc(&[]);
        let (wl, twr) = (h.ch.mode_registers().wl(Variant::Hbm2) as i64, h.ch.cks().twr);
        let a = act_at(&mut h, 40, 0, 0, 1);
        let w = wr_at(&mut h, a + 40, 0, 0);
        h.until(at(w, wl + 2 + 1 + twr, bad));
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 30);
        h
    }));
    v.push(case(Rule::tWRAPDE, |bad| {
        let mut h = pc(&[]);
        let (wl, wr) = (h.ch.mode_registers().wl(Variant::Hbm2) as i64, h.ch.mode_registers().wr().unwrap() as i64);
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 40);
        let d = wdata(&h);
        let w = h.wr(0, 0, 1, true, &d);
        h.until(at(w, wl + 2 + 1 + wr, bad));
        h.pde();
        h.nops_low(12);
        h.exit();
        settle(&mut h, 60);
        h
    }));
    v.push(case_s(Rule::cke_cnop, &[Rule::tRDPDE], |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 40);
        if bad {
            let t = h.tgt(0, 0);
            h.tick_with(RowCmd::Rnop, ColCmd::Rd { t, col: 1, ap: false }, false);
            h.nops_low(12);
            h.exit();
        } else {
            h.pde();
            h.nops_low(12);
            h.exit();
        }
        settle(&mut h, 30);
        h
    }));

    // ---- self refresh
    v.push(case(Rule::tCKESR, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tckesr as u64;
        let s = row_at(&mut h, 40, |h| h.sre());
        h.nops_low(t - 2 + !bad as u64);
        let e = h.exit();
        assert_eq!(e - s, t - bad as u64);
        settle(&mut h, 300);
        h
    }));
    v.push(case(Rule::tXS, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().txs;
        let s = row_at(&mut h, 40, |h| h.sre());
        h.nops_low(20);
        let e = h.exit();
        let _ = s;
        h.until(at(e, t, bad));
        h.act(0, 0, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case_s(Rule::tXSMRS, &[Rule::tXS], |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().txsmrs;
        let _s = row_at(&mut h, 40, |h| h.sre());
        h.nops_low(20);
        let e = h.exit();
        h.until(at(e, t, bad));
        h.mrs(1, 16);
        settle(&mut h, 300);
        h
    }));
    v.push(case(Rule::tCKSRE, |bad| {
        let mut h = pc(&[]);
        let k = h.ch.cks().tcksre as u64;
        let s = row_at(&mut h, 40, |h| h.sre());
        let _ = s;
        h.nops_low(k - bad as u64);
        h.clock_on = false;
        h.nops_low(20);
        h.clock_on = true;
        h.nops_low(h.ch.cks().tcksrx as u64 + 4);
        h.exit();
        settle(&mut h, 300);
        h
    }));
    v.push(case(Rule::tCKSRX, |bad| {
        let mut h = pc(&[]);
        let (k, x) = (h.ch.cks().tcksre as u64, h.ch.cks().tcksrx as u64);
        row_at(&mut h, 40, |h| h.sre());
        h.nops_low(k + 2);
        h.clock_on = false;
        h.nops_low(20);
        h.clock_on = true;
        h.nops_low(x - bad as u64);
        h.exit();
        settle(&mut h, 300);
        h
    }));
    v.push(case(Rule::tRDSRE, |bad| {
        // PL = 3 with read parity makes RL + PL + BL/2 + 1 the binding term (3.6 Gbps/pin)
        let mut h = mk(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "3.6G", &[("tRC", 20_000)], |s| {
            s.dq_par_r = true;
            s.pl = 3;
        });
        let rl = h.ch.mode_registers().rl(Variant::Hbm2).unwrap() as i64;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let r = rd_at(&mut h, a + 70, 0, 0);
        let rtp = h.ch.cks().trtpl[1] as u64;
        let p = row_at(&mut h, r + rtp, |h| h.pre(0, 0));
        let _ = p;
        h.until(at(r, rl + 3 + 2 + 1, bad));
        h.sre();
        h.nops_low(30);
        h.exit();
        settle(&mut h, 600);
        h
    }));
    v.push(case(Rule::sre_not_idle, |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        let t = h.ch.cks().trp as u64;
        let p = row_at(&mut h, a + 40, |h| h.pre(0, 0));
        if bad {
            h.until(p + t - 1);
            h.sre();
        } else {
            h.until(p + t);
            h.sre();
        }
        h.nops_low(20);
        h.exit();
        settle(&mut h, 300);
        h
    }));
    v.push(case(Rule::srx_extra_ref, |bad| {
        let mut h = pc(&[]);
        let txs = h.ch.cks().txs as u64;
        row_at(&mut h, 40, |h| h.sre());
        h.nops_low(20);
        let e = h.exit();
        let r = row_at(&mut h, e + txs, |h| h.rf(0));
        let trfc = h.ch.cks().trfc as u64;
        let mut at_c = r + trfc;
        if !bad {
            // one REF per pseudo channel
            let r1 = row_at(&mut h, r + trfc, |h| h.rf(1));
            at_c = r1 + trfc;
        } else {
            // the other pseudo channel still owes its REF: use legacy-style check on pseudo channel 0 only
            let _ = at_c;
        }
        h.until(at_c);
        h.sre();
        h.nops_low(20);
        h.exit();
        settle(&mut h, 300);
        h
    }));

    // ---- refresh interval (legacy mode: one pseudo channel; 70 C so that TEMP = 011, the nominal rate)
    v.push(case(Rule::tREFI_postpone, |bad| {
        let mut h = legacy(&[], false);
        h.ch.set_temperature_c(70);
        let n = 9 * h.ch.cks().trefi_ps as u64 / h.tck;
        let r = row_at(&mut h, 40, |h| h.rf(0));
        h.extra_ps = bad as i64;
        row_at(&mut h, r + n, |h| h.rf(0));
        settle(&mut h, 4);
        h
    }));
    v.push(case_s(Rule::tREFI_burst, &[Rule::tCK], |bad| {
        let mut h = legacy(&[], false);
        h.ch.set_temperature_c(70);
        let (trfc, trefi) = (h.ch.cks().trfc as u64, h.ch.cks().trefi_ps as u64);
        let first = row_at(&mut h, 40, |h| h.rf(0));
        let mut last = first;
        for _ in 1..16 {
            last = row_at(&mut h, last + trfc, |h| h.rf(0));
        }
        // the 17th REF: 2 x tREFI after the first (pos) or one clock earlier (neg)
        let two = 2 * trefi / h.tck;
        // the minimum is a ps limit: one cycle one ps short makes the span 2 x tREFI - 1 ps (that cycle is shorter than tCK(min): shadow tCK)
        h.extra_ps = -(bad as i64);
        row_at(&mut h, first + two, |h| h.rf(0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tREFI_temp, |bad| {
        let mut h = legacy(&[], false);
        h.ch.set_temperature_c(100); // TEMP 110: 0.25 x tREFI
        let n = 9 * h.ch.cks().trefi_ps as u64 / 4 / h.tck;
        let r = row_at(&mut h, 40, |h| h.rf(0));
        h.extra_ps = bad as i64;
        row_at(&mut h, r + n, |h| h.rf(0));
        settle(&mut h, 4);
        h
    }));
    v
}
