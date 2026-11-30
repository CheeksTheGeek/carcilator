// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of power-down, CKE / CS timing, initialization and resets (JESD326-4A §3.3, §4.24 Table 95, Tables 5, 6, 8).
//!
//! Every limit is a `max(x ns, n nCK)` pair or one of its arms. The harness places asynchronous events (CKE, CS, resets) at picosecond
//! positions between clock edges (`Bench::advance_to`), so the ps arm is missed by exactly 1 ps and the nCK arm by exactly one clock edge.
use crate::*;

/// The time of an event that must follow the anchor `a` by at least `ps` and by `n` clock rises (the first rise after the anchor is
/// `first`), at the limit (`ok`) or one step below it (1 ps when the ps arm binds, one rise when the nCK arm binds).
fn span(e: &E, a: u64, first: u64, ps: u64, n: u64, ok: bool) -> u64 {
    let tck = e.tck();
    let rn = if n == 0 { a } else { first + (n - 1) * tck };
    if ok {
        return (a + ps).max(rn + 1);
    }
    if a + ps > rn {
        a + ps - 1
    } else {
        assert!(rn > a + ps, "the two arms coincide: the one-step-below case is inexpressible");
        rn - 1
    }
}

/// An asynchronous event placed `u` ps before a clock rise R1 and a command at the rise R_j that must be `ps` and `n` rises later.
fn a2r(e: &E, ps: u64, n: u64, ok: bool) -> (u64, u64) {
    let tck = e.tck();
    let jp = ps / tck + 1;
    let u = ps % tck;
    if u != 0 && jp >= n {
        if ok { (u, jp) } else { (u - 1, jp) }
    } else if ok {
        assert!((n - 1) * tck + tck / 2 >= ps);
        (tck / 2, n)
    } else {
        assert!(n >= 2 && (n - 2) * tck + tck - 1 >= ps, "inexpressible");
        (tck - 1, n - 1)
    }
}

fn cke_low(b: &mut Bench) -> u64 {
    b.quiet(3);
    let a = b.t + b.tck / 8;
    b.advance_to(a);
    b.cke_set(false);
    a
}

fn t_cke_low(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a = cke_low(&mut b);
    let t = span(e, a, b.next_rise, 7500, 4, ok);
    b.advance_to(t);
    b.cke_set(true);
    b.des(12);
    b
}

fn t_cke_high(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    b.cke_set(true);
    let a = b.t;
    let t = span(e, a, b.next_rise, 7500, 4, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

/// A CS glitch (high and low at the same instant): seen by no clock edge.
fn cs_glitch(b: &mut Bench) {
    b.set(|p| p.cs = Bits::known(1));
    b.set(|p| p.cs = Bits::known(0));
}

fn t_ckelcs(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a = cke_low(&mut b);
    let t = span(e, a, b.next_rise, 5000, 5, ok);
    b.advance_to(t);
    cs_glitch(&mut b);
    b.des(12);
    b
}

fn t_ckehcs(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    b.cke_set(true);
    let a = b.t;
    let t = span(e, a, b.next_rise, 7500, 5, ok);
    b.advance_to(t);
    cs_glitch(&mut b);
    b.des(12);
    b
}

fn t_cscke(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    let p = b.t + b.tck / 8;
    b.advance_to(p);
    cs_glitch(&mut b);
    let t = span(e, p, b.next_rise, 1750, 0, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

fn t_csckeh(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    let p = b.t + b.tck / 8;
    b.advance_to(p);
    cs_glitch(&mut b);
    let t = span(e, p, b.next_rise, 1750, 0, ok);
    b.advance_to(t);
    b.cke_set(true);
    b.des(12);
    b
}

fn init_cs(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    b.advance_to(b.t + 20_000);
    if !ok {
        b.set(|p| p.cs = Bits::known(1));
        b.t += 1;
    }
    b.cke_set(true);
    b.set(|p| p.cs = Bits::known(0));
    b.des(12);
    b
}

fn t_cmdcke(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mpc(0);
    let rc = b.next_rise - b.tck;
    let t = span(e, rc, rc + b.tck, 1750, 3, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

fn t_mrwckel(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(32, 0x5A);
    let a = b.next_rise - 4 * b.tck;
    let t = span(e, a, a + b.tck, 14_000, 10, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

fn rd_to_ckel(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrr(8);
    let rc = b.next_rise - b.tck;
    let ps = (e.rl() + 8 + 1) * e.tck() + 3500;
    let t = span(e, rc, rc + b.tck, ps, 0, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

fn rd_to_ckel_15(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(1, 0x80);
    b.idle(100_000);
    b.mrr(8);
    let rc = b.next_rise - b.tck;
    let ps = (e.rl() + 8 + 2) * e.tck() + 3500;
    let t = span(e, rc, rc + b.tck, ps, 0, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.des(12);
    b
}

fn pd_op_pend(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.mrr(8);
        b.idle(200_000);
    } else {
        let r = b.row_of("MRR1");
        let c1 = Bench::enc(&r.c1, &lpddr4x_nvm::command::Fields { ma: 8, ..Default::default() });
        b.cyc7(c1);
        b.advance_to(b.t + 1);
    }
    b.cke_set(false);
    b.des(12);
    b
}

/// After CKE low the clock is stopped, restarted, and CKE goes high `ps / n` after the restart edge.
fn t_ckckeh(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 12 * e.tck() + 5_000);
    b.flush_half();
    b.wait_ps(200_000);
    let r0 = b.t + 50_000;
    b.next_rise = r0;
    let t = span(e, r0, r0 + b.tck, 1750, 3, ok);
    b.advance_to(t);
    b.cke_set(true);
    b.des(12);
    b
}

/// The clock must run `max(5 ns, 5 nCK)` after CKE low: the last good rise is `j` clocks after the CKE fall.
fn t_ckelck(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    let r0 = b.t;
    let tck = e.tck();
    let (ps, n) = (5000u64, 5u64);
    let jp = ps / tck + 1;
    let (f, j) = if ps % tck != 0 && jp >= n {
        let f = r0 + tck - ps % tck;
        if ok { (f, jp) } else { (f + 1, jp) }
    } else if ok {
        (r0 + tck / 4, n)
    } else {
        assert!((n - 2) * tck + tck - 1 >= ps);
        (r0 + 1, n - 1)
    };
    b.advance_to(f);
    b.cke_set(false);
    b.advance_to(r0 + j * tck);
    b.flush_half();
    b.wait_ps(100_000);
    b.des(8);
    b
}

fn t_xp(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    b.quiet(1);
    let (u, j) = a2r(e, 7500, 6, ok);
    let a = b.next_rise - u;
    b.advance_to(a);
    b.cke_set(true);
    b.des(j as u32 - 1);
    b.mpc(0);
    b.des(10);
    b
}

fn t_mrri(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let a0 = cke_low(&mut b);
    b.advance_to(a0 + 20_000 + 20 * e.tck());
    b.quiet(1);
    let trcd_ps = if e.proto == ReadProto::Legacy { 0 } else { e.msv_trcd as u64 * 1000 };
    let (u, j) = a2r(e, 7500 + trcd_ps, 5 + 4 + 3 + 1, ok);
    let a = b.next_rise - u;
    b.advance_to(a);
    b.cke_set(true);
    b.des(j as u32 - 1);
    b.mrr(8);
    b.des(30);
    b
}

fn x_cke(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    if !ok {
        b.set(|p| p.cke = Bits::x(1));
        b.set(|p| p.cke = Bits::known(1));
    }
    b.des(8);
    b
}

fn x_reset(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    if !ok {
        b.set(|p| p.devrst_n = Bits::x(1));
        b.set(|p| p.devrst_n = Bits::known(1));
    }
    b.des(8);
    b
}

// ---------------------------------------------------------------------------------------------------------------- power-up and resets
/// A device before power-up with its clock running for a few cycles.
fn fresh(e: &E) -> Bench {
    let mut b = Bench::new(e.cfg());
    b.t = 1_000;
    b.ev();
    b.des(8);
    b
}

const D: u64 = 2_000_000;

fn t_init1(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    b.at(if ok { 1_001_000 } else { 1_000_999 });
    b.set(|p| p.devrst_n = Bits::known(1));
    b
}

fn spi_at_power_up(e: &E, ok: bool, rule_ps: u64) -> Bench {
    let mut b = fresh(e);
    b.at(D);
    b.set(|p| p.devrst_n = Bits::known(1));
    b.t = D + rule_ps - 20_000 - if ok { 0 } else { 1 };
    b.spi_wren();
    b
}

fn t_init3_spi(e: &E, ok: bool) -> Bench {
    spi_at_power_up(e, ok, 400_000_000)
}

fn t_init3_lp4(e: &E, ok: bool) -> Bench {
    let mut b = fresh(e);
    b.at(D);
    b.set(|p| p.devrst_n = Bits::known(1));
    b.t = D + 400_100_000 - if ok { 0 } else { 1 };
    b.set(|p| p.lp4rst_n = Bits::known(1));
    b
}

/// Power-up to the point where LP4RST_n is high and the clock runs: returns the bench at LP4RST_n high.
fn pu_lp4_high(e: &E) -> Bench {
    let mut b = fresh(e);
    b.at(D);
    b.set(|p| p.devrst_n = Bits::known(1));
    b.t += 400_000_000 + 100_000 + 10_000;
    b.next_rise = b.t + 4 * b.tck;
    b.des(8);
    b.set(|p| p.lp4rst_n = Bits::known(1));
    b
}

fn t_lp4rh(e: &E, ok: bool) -> Bench {
    let mut b = pu_lp4_high(e);
    let l = b.t;
    b.advance_to(l + 20_000 - if ok { 0 } else { 1 });
    b.cke_set(true);
    b.des(8);
    b
}

fn t_init4(e: &E, ok: bool) -> Bench {
    let mut b = pu_lp4_high(e);
    b.flush_half();
    b.wait_ps(100_000);
    let r0 = b.t + 50_000;
    b.next_rise = r0;
    let t = span(e, r0, r0 + b.tck, 0, 5, ok);
    b.advance_to(t);
    b.cke_set(true);
    b.des(8);
    b
}

fn t_init5(e: &E, ok: bool) -> Bench {
    let mut b = pu_lp4_high(e);
    b.advance_to(b.t + 30_000);
    b.quiet(1);
    let (u, j) = a2r(e, 2_000_000, 1, ok);
    let a = b.next_rise - u;
    b.advance_to(a);
    b.cke_set(true);
    b.des(j as u32 - 1);
    b.mrw(32, 0x5A);
    b.des(10);
    b
}

/// Device up, CKE low, clock running: `quiet` at a rise.
fn up_cke_low(e: &E) -> Bench {
    let mut b = e.bench();
    cke_low(&mut b);
    b.advance_to(b.t + 20_000 + 20 * e.tck());
    b
}

fn t_pw_rst(e: &E, ok: bool) -> Bench {
    let mut b = up_cke_low(e);
    let f = b.t;
    b.set(|p| p.devrst_n = Bits::known(0));
    b.advance_to(f + 200_000 - if ok { 0 } else { 1 });
    b.set(|p| p.devrst_n = Bits::known(1));
    b.des(8);
    b
}

fn t_cke_devrst(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    let f = b.t + b.tck / 8;
    b.advance_to(f);
    b.set(|p| p.devrst_n = Bits::known(0));
    let dh = f + 200_000;
    b.advance_to(dh - 10_000 + if ok { 0 } else { 1 });
    b.cke_set(false);
    b.advance_to(dh);
    b.set(|p| p.devrst_n = Bits::known(1));
    b.des(8);
    b
}

fn t_spr(e: &E, ok: bool) -> Bench {
    let mut b = up_cke_low(e);
    let f = b.t;
    b.set(|p| p.devrst_n = Bits::known(0));
    b.advance_to(f + 200_000);
    b.set(|p| p.devrst_n = Bits::known(1));
    let dh = b.t;
    b.flush_half();
    b.t = dh + e.cfg().msv.tspr_us as u64 * 1_000_000 - 20_000 - if ok { 0 } else { 1 };
    b.spi_wren();
    b
}

fn t_lp4rp(e: &E, ok: bool) -> Bench {
    let mut b = up_cke_low(e);
    let f = b.t;
    b.set(|p| p.lp4rst_n = Bits::known(0));
    b.advance_to(f + 100_000 - if ok { 0 } else { 1 });
    b.set(|p| p.lp4rst_n = Bits::known(1));
    b.des(8);
    b
}

fn t_init2(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.quiet(3);
    let f = b.t + b.tck / 8;
    b.advance_to(f);
    b.set(|p| p.lp4rst_n = Bits::known(0));
    let l = f + 200_000;
    b.advance_to(l - 10_000 + if ok { 0 } else { 1 });
    b.cke_set(false);
    b.advance_to(l);
    b.set(|p| p.lp4rst_n = Bits::known(1));
    b.des(8);
    b
}

pub fn cases() -> Vec<Case> {
    let c = Case::new;
    vec![
        c(Rule::tCKE, ANY, BIG, t_cke_low),
        c(Rule::tCKE, ANY, BIG, t_cke_high),
        c(Rule::tCKELCS, ANY, BIG, t_ckelcs),
        c(Rule::tCKEHCS, ANY, BIG, t_ckehcs),
        c(Rule::tCSCKE, ANY, BIG, t_cscke),
        c(Rule::tCSCKEH, ANY, BIG, t_csckeh),
        c(Rule::INIT_cs, ANY, BIG, init_cs),
        c(Rule::tCMDCKE, ANY, BIG, t_cmdcke),
        c(Rule::tMRWCKEL, ANY, BIG, t_mrwckel),
        c(Rule::RD_to_CKEL, ANY, BIG, rd_to_ckel),
        c(Rule::RD_to_CKEL, ANY, BIG, rd_to_ckel_15),
        c(Rule::PD_op, ANY, BIG, pd_op_pend),
        c(Rule::tCKCKEH, ANY, BIG, t_ckckeh),
        c(Rule::tCKELCK, ANY, BIG, t_ckelck),
        c(Rule::tXP, ANY, BIG, t_xp),
        c(Rule::tMRRI, ANY, BOTH, t_mrri),
        c(Rule::X_cke, ANY, BIG, x_cke),
        c(Rule::X_reset, ANY, BIG, x_reset),
        c(Rule::tINIT1, ANY, BIG, t_init1),
        c(Rule::tINIT3, ANY, BIG, t_init3_spi),
        c(Rule::tINIT3, ANY, BIG, t_init3_lp4),
        c(Rule::tLP4RH, ANY, BIG, t_lp4rh),
        c(Rule::tINIT4, ANY, BIG, t_init4),
        c(Rule::tINIT5, ANY, BIG, t_init5),
        c(Rule::tPW_RST, ANY, BIG, t_pw_rst),
        c(Rule::tCKE_DEVRST, ANY, BIG, t_cke_devrst),
        c(Rule::tSPR, ANY, BIG, t_spr),
        c(Rule::tLP4RP, ANY, BIG, t_lp4rp),
        c(Rule::tINIT2, ANY, BIG, t_init2),
    ]
}
