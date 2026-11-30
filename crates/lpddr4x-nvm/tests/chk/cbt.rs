// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of command bus training (§4.14), read preamble training (§4.17) and ZQ calibration (§4.20).
use crate::*;
use lpddr4x_nvm::command::Fields;

fn span(e: &E, a: u64, first: u64, ps: u64, n: u64, ok: bool) -> u64 {
    let tck = e.tck();
    let rn = if n == 0 { a } else { first + (n - 1) * tck };
    if ok {
        return (a + ps).max(rn + 1);
    }
    if a + ps > rn {
        a + ps - 1
    } else {
        assert!(rn > a + ps, "the two arms coincide");
        rn - 1
    }
}

/// Asynchronous event `u` ps before the rise R1, command at R_j (see pd.rs).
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
        assert!(n >= 2 && (n - 2) * tck + tck > ps, "inexpressible");
        (tck - 1, n - 1)
    }
}

fn dq(code: u32) -> Bits {
    Bits::new(code & 0x7F, 0xFF80)
}

fn dqs_idle(b: &mut Bench) {
    b.p.dqs_t = Bits::new(0, 0b10);
    b.p.dqs_c = Bits::new(1, 0b10);
    b.ev();
}

fn dqs_level(b: &mut Bench, high: bool) {
    b.p.dqs_t = Bits::new(high as u32, 0b10);
    b.p.dqs_c = Bits::new(!high as u32, 0b10);
    b.ev();
}

/// A bench with the DQS idle, MR13 OP0 written and CKE low: returns it at a clock rise with the time of the CKE fall.
fn cbt_entered(e: &E, mr12_fsp1: Option<u8>) -> (Bench, u64) {
    let mut b = e.bench();
    if let Some(v) = mr12_fsp1 {
        b.mrw(13, 0x40);
        b.idle(100_000.max(12 * e.tck()));
        b.mrw(12, v);
        b.idle(400_000.max(12 * e.tck()));
        b.mrw(13, 0x00);
        b.idle(100_000.max(12 * e.tck()));
    }
    dqs_idle(&mut b);
    b.idle(50_000.max(12 * e.tck()));
    b.mrw(13, 0x01);
    b.idle(60_000.max(12 * e.tck()));
    b.quiet(3);
    let f = b.t + b.tck / 8;
    b.advance_to(f);
    b.cke_set(false);
    (b, f)
}

/// Drive DQ[6:0] = `code` at time `at` (hold until changed).
fn drive_dq(b: &mut Bench, at: u64, code: u32) {
    b.advance_to(at);
    b.p.dq = dq(code);
    b.ev();
}

fn tdqscke(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(13, 0x01);
    b.idle(60_000.max(12 * e.tck()));
    b.quiet(3);
    let a = b.t + b.tck / 8;
    b.advance_to(a);
    dqs_idle(&mut b);
    let t = span(e, a, b.next_rise, 10_000, 0, ok);
    b.advance_to(t);
    b.cke_set(false);
    b.advance_to(t + 300_000);
    b
}

fn tcaent(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    drive_dq(&mut b, f + 100_000, 0x5E);
    let t = span(e, f, b.next_rise, 250_000, 0, ok);
    b.advance_to(t);
    dqs_level(&mut b, true);
    b.advance_to(t + 10_000);
    b
}

/// First strobe edge `lead` ps after the DQ drive; the DQ then changes `hold` ps after the strobe edge.
fn tds(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    let d0 = f + 300_000;
    drive_dq(&mut b, d0, 0x5E);
    let t = span(e, d0, b.next_rise, 2000, 0, ok);
    b.advance_to(t);
    dqs_level(&mut b, true);
    b.advance_to(t + 10_000);
    b
}

fn tdh(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    let d0 = f + 300_000;
    drive_dq(&mut b, d0, 0x5E);
    b.advance_to(d0 + 5_000);
    dqs_level(&mut b, true);
    let edge = b.t;
    let t = span(e, edge, b.next_rise, 2000, 0, ok);
    b.advance_to(t);
    b.p.dq = dq(0x5D);
    b.ev();
    b.advance_to(t + 10_000);
    b
}

fn x_dqs(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    let d0 = f + 300_000;
    if ok {
        drive_dq(&mut b, d0, 0x5E);
    } else {
        b.advance_to(d0);
    }
    b.advance_to(d0 + 5_000);
    dqs_level(&mut b, true);
    b.advance_to(b.t + 10_000);
    b
}

/// CA capture `ps` after the strobe crossing that sets the VREFCA to `code`.
fn vrefca(e: &E, ok: bool, code: u32, ps: u64) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    let d0 = f + 300_000;
    drive_dq(&mut b, d0, code);
    b.advance_to(d0 + 5_000);
    b.quiet(1);
    let (u, j) = a2r(e, ps, 1, ok);
    let edge = b.next_rise - u;
    b.advance_to(edge);
    dqs_level(&mut b, true);
    b.des(j as u32 - 1);
    b.cycle(true, 0b10_1010);
    b.des(4);
    b
}

fn vref_short(e: &E, ok: bool) -> Bench {
    vrefca(e, ok, 0x5E, 100_000)
}

fn vref_long(e: &E, ok: bool) -> Bench {
    vrefca(e, ok, 0x1D, 250_000)
}

/// A trained state: VREFCA set and settled, CA captured once at the returned rise.
fn trained(e: &E) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    drive_dq(&mut b, f + 300_000, 0x1D);
    b.advance_to(f + 310_000);
    dqs_level(&mut b, true);
    b.advance_to(f + 700_000);
    b.quiet(1);
    b.cycle(true, 0b10_1010);
    b
}

fn cbt_seq(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    if ok {
        drive_dq(&mut b, f + 300_000, 0x1D);
        b.advance_to(f + 310_000);
        dqs_level(&mut b, true);
    }
    b.advance_to(f + 700_000);
    b.quiet(1);
    b.cycle(true, 0b10_1010);
    b.des(4);
    b
}

fn tcacd(e: &E, ok: bool) -> Bench {
    let mut b = trained(e);
    let g = 20_000u64.div_ceil(e.tck());
    let g = if ok { g } else { g - 1 };
    b.des(g as u32 - 1);
    b.cycle(true, 0b10_1010);
    b.des(4);
    b
}

fn tcs_vref(e: &E, ok: bool) -> Bench {
    let mut b = trained(e);
    let rc = b.next_rise - b.tck;
    let t = span(e, rc, rc + b.tck, 0, 2, ok);
    b.advance_to(t);
    dqs_level(&mut b, false);
    b.advance_to(t + 10_000);
    b
}

fn tckprecs(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    drive_dq(&mut b, f + 300_000, 0x1D);
    b.advance_to(f + 310_000);
    dqs_level(&mut b, true);
    b.advance_to(f + 700_000);
    b.flush_half();
    b.wait_ps(100_000);
    // restart; the capture is the rise j clocks after the restart edge
    let tck = e.tck();
    let n = 7u64.max((7500 + 2 * tck).div_ceil(tck));
    let j = if ok { n } else { n - 1 };
    b.cycle(false, 0);
    b.des(j as u32 - 1);
    b.cycle(true, 0b10_1010);
    b.des(4);
    b
}

fn tckpstcs(e: &E, ok: bool) -> Bench {
    let mut b = trained(e);
    let tck = e.tck();
    let n = 5u64.max(7500u64.div_ceil(tck));
    let j = if ok { n } else { n - 1 };
    b.des(j as u32);
    b.wait_ps(100_000);
    b.des(8);
    b
}

/// CBT exit: CKE high, then the MRW that clears OP0 `ps` / `n` after it.
fn txcbt(e: &E, ok: bool, fsp1: Option<u8>, ps: u64) -> Bench {
    let (mut b, f) = cbt_entered(e, fsp1);
    drive_dq(&mut b, f + 300_000, 0x5E);
    b.advance_to(f + 310_000);
    dqs_level(&mut b, true);
    b.advance_to(f + 700_000.max(40 * e.tck()));
    b.quiet(1);
    let (u, j) = a2r(e, ps, 6, ok);
    let a = b.next_rise - u;
    b.advance_to(a);
    b.cke_set(true);
    b.des(j as u32 - 1);
    b.mrw(13, 0x00);
    b.des(10);
    b
}

fn txcbt_short(e: &E, ok: bool) -> Bench {
    txcbt(e, ok, None, 200_000)
}

fn txcbt_middle(e: &E, ok: bool) -> Bench {
    txcbt(e, ok, Some(0x5F), 200_000)
}

fn txcbt_long(e: &E, ok: bool) -> Bench {
    txcbt(e, ok, Some(0x1D), 250_000)
}

fn tckehdqs(e: &E, ok: bool) -> Bench {
    let (mut b, f) = cbt_entered(e, None);
    drive_dq(&mut b, f + 300_000, 0x5E);
    b.advance_to(f + 310_000);
    dqs_level(&mut b, true);
    b.advance_to(f + 700_000);
    b.quiet(1);
    let a = b.t + b.tck / 8;
    b.advance_to(a);
    b.cke_set(true);
    let t = span(e, a, b.next_rise, 10_000, 0, ok);
    b.advance_to(t);
    dqs_level(&mut b, false);
    b.advance_to(t + 10_000);
    b
}

// ---------------------------------------------------------------------------------------------------------------- read preamble training, ZQ
fn tsdo(e: &E, ok: bool) -> Bench {
    let req = e.rq(20_000, 12) + 3;
    let gap = if ok { req } else { req - 1 };
    let mut b = e.bench();
    b.mrw(13, 0x02);
    b.des(gap as u32 - 4);
    b.mpc_dqcal();
    b.des(30);
    b
}

fn zq_seq(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.mpc(0b100_1111);
        b.idle(1_100_000);
    }
    b.mpc(0b101_0001);
    b.des(30);
    b
}

fn tzqcal(e: &E, ok: bool) -> Bench {
    let g = 1_000_000u64.div_ceil(e.tck());
    let g = if ok { g } else { g - 1 };
    let mut b = e.bench();
    b.mpc(0b100_1111);
    b.des(g as u32 - 2);
    b.mpc(0b101_0001);
    b.des(30);
    b
}

fn tzqlat(e: &E, ok: bool) -> Bench {
    let req = e.rq(30_000, 8);
    let gap = if ok { req } else { req - 1 };
    let mut b = e.bench();
    b.mpc(0b100_1111);
    b.idle(1_100_000);
    b.mpc(0b101_0001);
    b.des(gap as u32 - 2);
    b.mpc(0);
    b.des(10);
    b
}

fn tzqreset(e: &E, ok: bool) -> Bench {
    let req = e.rq(50_000, 3);
    let gap = if ok { req } else { req - 1 };
    let mut b = e.bench();
    b.mrw(10, 0x01);
    b.des(gap as u32 - 4);
    b.mpc(0);
    b.des(10);
    b
}

pub fn cases() -> Vec<Case> {
    let c = Case::new;
    let _ = Fields::default();
    vec![
        c(Rule::tDQSCKE, ANY, BIG, tdqscke),
        c(Rule::tCAENT, ANY, BIG, tcaent),
        c(Rule::tDStrain, ANY, BIG, tds),
        c(Rule::tDHtrain, ANY, BIG, tdh),
        c(Rule::X_dqs, ANY, BIG, x_dqs),
        c(Rule::tVREFCA_SHORT, ANY, BIG, vref_short),
        c(Rule::tVREFCA_LONG, ANY, BIG, vref_long),
        c(Rule::CBT_seq, ANY, BIG, cbt_seq),
        c(Rule::tCACD, ANY, BIG, tcacd),
        c(Rule::tCS_VREF, ANY, BIG, tcs_vref),
        c(Rule::tCKPRECS, ANY, BIG, tckprecs),
        c(Rule::tCKPSTCS, ANY, BIG, tckpstcs),
        c(Rule::tXCBT_Short, ANY, BIG, txcbt_short),
        c(Rule::tXCBT_Middle, ANY, BIG, txcbt_middle),
        c(Rule::tXCBT_Long, ANY, BIG, txcbt_long),
        c(Rule::tCKEHDQS, ANY, BIG, tckehdqs),
        c(Rule::tSDO, ANY, BIG, tsdo),
        c(Rule::ZQ_seq, ANY, BIG, zq_seq),
        c(Rule::tZQCAL, ANY, BIG, tzqcal),
        c(Rule::tZQLAT, ANY, BIG, tzqlat),
        c(Rule::tZQRESET, ANY, BIG, tzqreset),
    ]
}
