// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: command / bank-state protocol rules, imPRE, refresh protocol, mode register rules, TRR.

use super::*;
use hbm2::command::{ColCmd, RowCmd, with_parity};
use hbm2::{Bits, Mode, Rule, Variant};

pub fn protocol_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();

    // ---- bank state
    v.push(case(Rule::act_open, |bad| {
        let mut h = legacy(&[], false);
        let a = act_at(&mut h, 40, 0, 0, 1);
        if !bad {
            row_at(&mut h, a + 40, |h| h.pre(0, 0));
        }
        act_at(&mut h, a + 70, 0, 0, 2);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::rdwr_idle, |bad| {
        let mut h = pc(&[]);
        let a = if bad { 0 } else { act_at(&mut h, 40, 0, 3, 1) };
        let _ = a;
        rd_at(&mut h, 100, 0, 3);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::rdwr_idle, |bad| {
        // after an auto precharge the bank is closed
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 3, 1);
        h.until(a + 40);
        h.rd(0, 3, 1, bad);
        if bad {
            rd_at(&mut h, a + 48, 0, 3);
        }
        settle(&mut h, 40);
        h
    }));
    v.push(case_s(Rule::prea_impre, &[Rule::tRAS], |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        let x = act_at(&mut h, a + 40, 0, 0, 2); // imPRE
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        row_at(&mut h, if bad { x + 2 } else { x + 40.max(imprp as u64) }, |h| h.prea(0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::bus_pairing, |bad| {
        let mut h = pc(&[]);
        h.until(h.base + 40);
        if bad {
            let t = h.tgt(0, 5);
            h.both(RowCmd::Pre { t }, ColCmd::Mrs { mr: 1, op: 16 });
        } else {
            h.mrs(1, 16);
        }
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::bus_pairing, |bad| {
        // REF with a column command on the column bus
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 4, 1);
        h.until(a + 40);
        if bad {
            let t = h.tgt(0, 4);
            h.both(RowCmd::Ref { pc: 1 }, ColCmd::Rd { t, col: 1, ap: false });
        } else {
            h.rf(1);
        }
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::reserved_cmd, |bad| {
        let mut h = pc(&[]);
        h.until(h.base + 40);
        if bad {
            h.row(RowCmd::Reserved(0));
        } else {
            h.row(RowCmd::Rnop);
        }
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::reserved_cmd, |bad| {
        let mut h = pc(&[]);
        h.until(h.base + 40);
        if bad {
            h.col(ColCmd::Reserved(2));
        } else {
            h.col(ColCmd::Cnop);
        }
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::x_pin, |bad| {
        let mut h = pc(&[]);
        h.until(h.base + 40);
        let rb = hbm2::command::enc_row(&h.cfg, &RowCmd::Rnop);
        let (r, f) = with_parity(rb.rise, rb.fall, 7, true);
        let r = if bad { Bits::new(r.val, 1 << 5) } else { r };
        let cb = hbm2::command::enc_col(&h.cfg, &ColCmd::Cnop);
        let c = with_parity(cb.rise, cb.fall, 9, true);
        h.cycle_raw((r, f), c, true);
        settle(&mut h, 4);
        h
    }));

    // ---- implicit precharge (§6.3.2.3)
    v.push(case(Rule::tRP_imPRE, |bad| {
        let mut h = pc(&[]);
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        let trcd = h.ch.cks().trcdrd;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let x = act_at(&mut h, a + 40, 0, 0, 2);
        rd_at(&mut h, at(x, imprp + trcd, bad), 0, 0);
        settle(&mut h, 40);
        h
    }));
    v.push(case(Rule::tRRD_imPRE, |bad| {
        let mut h = pc(&[]);
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        let trrds = h.ch.cks().trrds;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let x = act_at(&mut h, a + 40, 0, 0, 2);
        act_at(&mut h, at(x, imprp + trrds, bad), 0, 4, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tRRD_toImPRE, |bad| {
        let mut h = pc(&[]);
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        let trrds = h.ch.cks().trrds;
        let a = act_at(&mut h, 40, 0, 0, 1);
        let x = act_at(&mut h, a + 40, 0, 4, 1);
        act_at(&mut h, at(x, (trrds - imprp).max(4), bad), 0, 0, 2);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::imPRE_conc, |bad| {
        let mut h = pc(&[]);
        let imprp = h.ch.mode_registers().impre_trp() as i64;
        let trrds = h.ch.cks().trrds as u64;
        let banks = [0u32, 4, 8, 12, 5];
        let mut a = act_at(&mut h, 40, 0, banks[0], 1);
        for &b in &banks[1..] {
            a = act_at(&mut h, a + 8, 0, b, 1);
        }
        let x = act_at(&mut h, a + 40, 0, 0, 2);
        act_at(&mut h, x + trrds, 0, 4, 2);
        act_at(&mut h, x + 2 * trrds, 0, 8, 2);
        act_at(&mut h, x + 3 * trrds, 0, 12, 2);
        act_at(&mut h, at(x, imprp + trrds as i64, bad), 0, 5, 2);
        settle(&mut h, 4);
        h
    }));

    // ---- refresh protocol
    v.push(case(Rule::ref_not_idle, |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        if !bad {
            row_at(&mut h, a + 40, |h| h.pre(0, 0));
        }
        row_at(&mut h, a + 70, |h| h.rf(0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::refsb_not_idle, |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        if !bad {
            row_at(&mut h, a + 40, |h| h.pre(0, 0));
        }
        row_at(&mut h, a + 70, |h| h.refsb(0, 0));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::refsb_cycle, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().trfcsb as u64;
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        // pos: another bank; neg: the same bank again after tRFCSB, inside the set
        row_at(&mut h, r + t + 2, |h| h.refsb(0, if bad { 0 } else { 1 }));
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::refsb_cycle, |bad| {
        // a REF restarts the bank count: REFSB to bank 0 again after a REF is legal
        let mut h = pc(&[]);
        let t = h.ch.cks().trfcsb as u64;
        let trfc = h.ch.cks().trfc as u64;
        let r = row_at(&mut h, 40, |h| h.refsb(0, 0));
        let r2 = if bad { r } else { row_at(&mut h, r + t + 2, |h| h.rf(0)) };
        row_at(&mut h, r2 + trfc.max(t) + 2, |h| h.refsb(0, 0));
        settle(&mut h, 4);
        h
    }));

    // ---- mode registers
    v.push(case(Rule::tMRD, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tmrd;
        let m = row_at(&mut h, 40, |h| h.mrs(1, 16));
        row_at(&mut h, at(m, t, bad), |h| h.mrs(1, 16));
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::tMOD, |bad| {
        let mut h = pc(&[]);
        let t = h.ch.cks().tmod;
        let m = row_at(&mut h, 40, |h| h.mrs(1, 16));
        act_at(&mut h, at(m, t, bad) + 1, 0, 0, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::mrs_state, |bad| {
        let mut h = pc(&[]);
        let a = act_at(&mut h, 40, 0, 0, 1);
        if !bad {
            let p = row_at(&mut h, a + 40, |h| h.pre(0, 0));
            row_at(&mut h, p + 20, |h| h.mrs(1, 16));
        } else {
            row_at(&mut h, a + 40, |h| h.mrs(1, 16));
        }
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::mrs_reserved, |bad| {
        let mut h = pc(&[]);
        row_at(&mut h, 40, |h| if bad { h.mrs(9, 0) } else { h.mrs(1, 16) });
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::mrs_reserved, |bad| {
        // reserved bit of MR0 (OP3)
        let mut h = pc(&[]);
        row_at(&mut h, 40, |h| if bad { h.mrs(0, 0b0000_1111) } else { h.mrs(0, 0b0000_0111) });
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::dm_ecc_combo, |bad| {
        let mut h = pc(&[]);
        row_at(&mut h, 40, |h| h.mrs(4, if bad { 0b01 } else { 0b10 }));
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::pc_bl4, |bad| {
        let mut h = pc(&[]);
        let bg = h.ch.mode_registers().ras().unwrap() as u8;
        row_at(&mut h, 40, |h| h.mrs(3, if bad { 0x40 | bg } else { 0xC0 | bg }));
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::bg_bl2_legacy, |bad| {
        let mut h = legacy(&[], false);
        let ras = h.ch.mode_registers().ras().unwrap() as u8;
        row_at(&mut h, 40, |h| h.mrs(3, if bad { 0xC0 | ras } else { 0x40 | ras }));
        settle(&mut h, 20);
        h
    }));
    v.push(case(Rule::fckbg, |bad| {
        // bank groups disabled: legal up to 500 MHz (tCK 2 ns), not above (the MRS itself is the check, so the initialization is not asserted clean)
        let grade = if bad { "1.6G" } else { "1.0G" };
        mk_dirty(Variant::Hbm2, Mode::PseudoChannel, "4Gb", grade, &[("tRC", 20_000)], |s| s.bg = false)
    }));

    // ---- Target Row Refresh (§6.6)
    v.push(case(Rule::trr_seq, |bad| trr_scenario(bad)));
    v.push(case(Rule::trr_ref, |bad| {
        let mut h = pc(&[]);
        let m = row_at(&mut h, 40, |h| h.mrs(5, 0x83));
        let tmod = h.ch.cks().tmod as u64;
        if bad {
            row_at(&mut h, m + tmod + 4, |h| h.rf(0));
        } else {
            let m2 = row_at(&mut h, m + tmod + 4, |h| h.mrs(5, 0x00));
            row_at(&mut h, m2 + tmod + 4, |h| h.rf(0));
        }
        settle(&mut h, 4);
        h
    }));
    v
}

/// A TRR sequence on bank 3 of pseudo channel 0; `bad`: the first PRE comes one clock before 1.5 x tRAS.
fn trr_scenario(bad: bool) -> Harness {
    let mut h = pc(&[]);
    let (tras, trp, tmod) = (h.ch.cks().tras as u64, h.ch.cks().trp as u64, h.ch.cks().tmod as u64);
    let m = row_at(&mut h, 40, |h| h.mrs(5, 0x80 | 3));
    let a1 = act_at(&mut h, m + tmod + 2, 0, 3, 7);
    let p1 = row_at(&mut h, a1 + (tras * 3).div_ceil(2) - bad as u64, |h| h.pre(0, 3));
    let a2 = act_at(&mut h, p1 + trp, 0, 3, 7);
    let p2 = row_at(&mut h, a2 + tras, |h| h.pre(0, 3));
    let a3 = act_at(&mut h, p2 + trp, 0, 3, 7);
    let p3 = row_at(&mut h, a3 + tras, |h| h.pre(0, 3));
    settle(&mut h, trp + tmod + 8);
    // self-cleared: an ordinary ACT works again
    let _ = p3;
    h
}
