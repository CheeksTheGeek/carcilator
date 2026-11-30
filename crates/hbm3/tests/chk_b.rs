// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM3 (b): power modes, clock and command/address pin timing, strobes and data, parity, initialization.
#![allow(clippy::field_reassign_with_default)]
#[macro_use]
mod common;
use common::*;
use hbm3::command::BankAddr;
use hbm3::{Bits, Rule};

fn k(pc: u8, sid: u8, ba: u8) -> BankAddr {
    bank(pc, sid, ba)
}

/// Enter power-down (or self refresh) at `p` and leave at `e`.
fn pd(b: &mut Bench, p: u64, e: u64, sr: bool) {
    if sr {
        b.sre(p);
    } else {
        b.pde(p);
    }
    pd_hold(b, p, e);
}

// ---------------------------------------------------------------------------------------------------- power-down
chk!(t_pd, Rule::tPD, [], |bad| {
    let mut b = rdy();
    let p = b.cur;
    let e = p + pick(lim(&b, Rule::tPD), bad, 0);
    pd(&mut b, p, e, false);
    fin(&mut b, e + 40);
    b
});

chk!(t_pd_max, Rule::tPD_max, [Rule::tREFI_postpone], |bad| {
    let mut b = rdy();
    let p = b.cur;
    let g = 9 * 3_900_000u64 / b.half;
    let g = g - g % 2 + 2 * bad as u64;
    pd(&mut b, p, p + g, false);
    fin(&mut b, p + g + 40);
    b
});

chk!(t_xp, Rule::tXP, [], |bad| {
    let mut b = rdy();
    let p = b.cur;
    let e = p + 36;
    pd(&mut b, p, e, false);
    let g = pick(lim(&b, Rule::tXP), bad, 0);
    b.act(e + g, k(0, 0, 0), 1);
    fin(&mut b, e + g + 40);
    b
});

fn clock_stop(bad_x: Option<bool>, bad_e: Option<bool>, sr: bool) -> Bench {
    let mut b = rdy();
    let p = b.cur;
    let x = p + if bad_x == Some(true) { 25 } else { 27 };
    let s = x + 1;
    let e = s + if bad_e == Some(true) { 8 } else { 10 };
    pd(&mut b, p, e, sr);
    b.run_to(x);
    b.skip(1_000_000);
    fin(&mut b, e + 60);
    b
}
chk!(t_ckpde, Rule::tCKPDE, [], |bad| clock_stop(Some(bad), None, false));
chk!(t_ckpdx, Rule::tCKPDX, [], |bad| clock_stop(None, Some(bad), false));
chk!(t_cksre, Rule::tCKSRE, [], |bad| clock_stop(Some(bad), None, true));
chk!(t_cksrx, Rule::tCKSRX, [], |bad| clock_stop(None, Some(bad), true));

chk!(t_cksr, Rule::tCKSR, [], |bad| {
    let mut b = rdy();
    let p = b.cur;
    let e = p + pick(lim(&b, Rule::tCKSR), bad, 0);
    pd(&mut b, p, e, true);
    fin(&mut b, e + 40);
    b
});

chk!(t_cpded, Rule::tCPDED, [], |bad| {
    let mut b = rdy();
    let p = b.cur;
    pd(&mut b, p, p + 36, false);
    if bad {
        b.row_beat(p + 2, 0b1110);
    }
    fin(&mut b, p + 80);
    b
});

chk!(pd_command, Rule::pd_command, [], |bad| {
    let mut b = rdy();
    let p = b.cur;
    pd(&mut b, p, p + 36, false);
    if bad {
        b.col_beat(p, 0b0);
    }
    fin(&mut b, p + 80);
    b
});

fn pde_after(bad: bool, rule: Rule, setup: impl Fn(&mut Bench, u64) -> u64) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    let base = setup(&mut b, a);
    let p = base + pick(lim(&b, rule), bad, 0);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, p + 80);
    b
}

chk!(t_mrspde, Rule::tMRSPDE, [], |bad| pde_after(bad, Rule::tMRSPDE, |b, a| {
    b.mrs(a, 3, 24);
    a
}));
chk!(t_rdpde, Rule::tRDPDE, [], |bad| pde_after(bad, Rule::tRDPDE, |b, a| {
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    rd_full(b, a + 102, bk, 0, false);
    b.pre(a + 110, bk);
    a + 102
}));
chk!(t_wrpde, Rule::tWRPDE, [Rule::tPRPDEF], |bad| pde_after(bad, Rule::tWRPDE, |b, a| {
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    wr_full(b, a + 52, bk, 0, false);
    b.pre(a + 52 + 61, bk);
    a + 52
}));
chk!(t_wrapde, Rule::tWRAPDE, [], |bad| pde_after(bad, Rule::tWRAPDE, |b, a| {
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    wr_full(b, a + 52, bk, 0, true);
    a + 52
}));

// the half-cycle lattice cannot undershoot these: PDE starts on a rising edge, two half cycles after a rising-edge command
chk_pos!(t_actpde, Rule::tACTPDE, [], |_| {
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    let p = a + 2 + lim(&b, Rule::tACTPDE);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, a + 100);
    b
});
chk_pos!(t_prpder, Rule::tPRPDER, [], |_| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 110;
    b.pre(r, bk);
    let p = r + lim(&b, Rule::tPRPDER);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, p + 80);
    b
});
chk_pos!(t_refpde, Rule::tREFPDE, [], |_| {
    let mut b = rdy();
    let a = b.cur;
    b.refab(a, 0);
    let p = a + lim(&b, Rule::tREFPDE);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, p + 80);
    b
});
chk_pos!(t_refpbpde, Rule::tREFPBPDE, [], |_| {
    let mut b = rdy();
    let a = b.cur;
    b.refpb(a, k(0, 0, 0));
    let p = a + lim(&b, Rule::tREFPBPDE);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, p + 80);
    b
});

#[test]
fn pde_on_a_falling_edge_is_not_a_command() {
    // the reason the four rules above cannot be undershot
    let mut b = rdy();
    let a = b.cur;
    b.row_beat(a + 1, 0b1010);
    b.row_beat(a + 2, 0b1010);
    fin(&mut b, a + 30);
    assert!(b.has(Rule::cmd_illegal));
}

chk!(t_prpdef, Rule::tPRPDEF, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let f = a + 109;
    b.pre(f, bk);
    let p = f + pick(lim(&b, Rule::tPRPDEF), bad, 1);
    pd(&mut b, p, p + 36, false);
    fin(&mut b, p + 80);
    b
});

// ---------------------------------------------------------------------------------------------------- self refresh
chk!(t_rdsre, Rule::tRDSRE, [Rule::tRP], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 102;
    rd_full(&mut b, r, bk, 0, true);
    let p = r + pick(lim(&b, Rule::tRDSRE), bad, 0);
    pd(&mut b, p, p + 40, true);
    fin(&mut b, p + 80);
    b
});

chk!(pd_entry, Rule::pd_entry, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    if bad {
        b.act(a, k(0, 0, 0), 1);
    }
    pd(&mut b, a + 10, a + 10 + 40, true);
    fin(&mut b, a + 100);
    b
});

chk_neg!(pd_entry_read_in_progress, Rule::pd_entry, |_| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 102;
    rd_full(&mut b, r, bk, 0, false);
    pd(&mut b, r + 36, r + 36 + 40, false);
    fin(&mut b, r + 200);
    b
});

fn sr_exit_case(bad: bool, rule: Rule, freq: bool, mk: impl Fn(&mut Bench, u64, u64)) -> Bench {
    let mut b = rdy();
    let p = b.cur;
    let (x, s) = (p + 27, p + 28);
    let e = if freq { s + 10 } else { p + 40 };
    pd(&mut b, p, e, true);
    if freq {
        b.run_to(x);
        b.skip(1_000_000);
        b.half = 330;
        b.tck = 660;
    }
    let g = pick(lim(&b, rule), bad, 0);
    mk(&mut b, e, g);
    fin(&mut b, e + g + 60);
    b
}
chk!(t_xs, Rule::tXS, [], |bad| sr_exit_case(bad, Rule::tXS, false, |b, e, g| b.act(e + g, k(0, 0, 0), 1)));
chk!(t_xsmrs, Rule::tXSMRS, [], |bad| sr_exit_case(bad, Rule::tXSMRS, false, |b, e, g| b.mrs(e + g, 3, 24)));
chk!(t_xsmrsf, Rule::tXSMRSF, [], |bad| sr_exit_case(bad, Rule::tXSMRSF, true, |b, e, g| b.mrs(e + g, 3, 24)));

// ---------------------------------------------------------------------------------------------------- clock and CA pins
fn clock_widths(hi: u64, lo: u64) -> Bench {
    let mut b = rdy();
    b.hi = Some(hi);
    b.lo = Some(lo);
    let a = b.cur;
    fin(&mut b, a + 40);
    b
}
chk!(t_ck_min, Rule::tCK_min, [], |bad| clock_widths(312, if bad { 312 } else { 313 }));
chk!(t_ch_abs, Rule::tCH_abs, [Rule::tCL_abs], |bad| if bad { clock_widths(282, 346) } else { clock_widths(283, 345) });
chk!(t_cl_abs, Rule::tCL_abs, [Rule::tCH_abs], |bad| if bad { clock_widths(346, 282) } else { clock_widths(345, 283) });

chk!(t_ck_max, Rule::tCK_max, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.run_to(a + 4);
    b.skip(20_000 + bad as u64 - b.half);
    fin(&mut b, a + 40);
    b
});

fn pin_case(f: impl Fn(&mut Bench, u64)) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    f(&mut b, a);
    fin(&mut b, a + 30);
    b
}
chk!(t_is, Rule::tIS, [], |bad| pin_case(|b, _| b.q = b.ch.config().rate.tis_ps as u64 - bad as u64));
chk!(t_ih, Rule::tIH, [], |bad| pin_case(|b, _| b.q = b.half - (b.ch.config().rate.tih_ps as u64 - bad as u64)));
chk!(t_cipw, Rule::tCIPW, [], |bad| pin_case(|b, a| {
    let te = b.edge(a + 10);
    let w = b.ch.config().rate.tcipw_ps as u64 - bad as u64;
    b.at(te - 100, |p| p.r = Bits::known(p.r.val | 512));
    b.at(te - 100 + w, |p| p.r = Bits::known(p.r.val & !512));
}));
chk!(x_cmd, Rule::x_cmd, [], |bad| pin_case(|b, a| {
    if bad {
        let te = b.edge(a + 10);
        b.at(te - 100, |p| p.r = Bits::x(10));
    }
}));
chk!(x_clock, Rule::x_clock, [], |bad| pin_case(|b, a| {
    if bad {
        let te = b.edge(a + 10);
        b.at(te + 20, |p| p.ck_t = Bits::x(1));
        b.at(te + 40, |p| p.ck_t = Bits::known(p.ck_c.val ^ 1));
    }
}));

// ---------------------------------------------------------------------------------------------------- strobes and data
fn write_with(f: impl Fn(&mut WData)) -> Bench {
    write_on(rdy(), f)
}
fn write_on(mut b: Bench, f: impl Fn(&mut WData)) -> Bench {
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let w = a + 34;
    b.wr(w, bk, 0, false);
    let mut d = WData::pattern(3);
    f(&mut d);
    b.write_data(0, w, &d);
    fin(&mut b, w + 100);
    b
}

chk!(t_dqss, Rule::tDQSS, [], |bad| write_with(|d| d.off = 125 + bad as i64));
chk_neg!(t_dqss_early, Rule::tDQSS, |_| write_with(|d| d.off = -126));
#[test]
fn t_dqss_early_at_limit() {
    write_with(|d| d.off = -125).assert_clean();
}
chk!(t_wdqs, Rule::tWDQS, [], |bad| write_with(|d| d.pitch = Some(156 - bad as u64)));
chk!(t_wqs_abs, Rule::tWQS_abs, [], |bad| write_with(|d| d.fall_delay = 15 + bad as i64));
chk!(t_wpre1, Rule::tWPRE1, [], |bad| write_with(|d| if bad { d.drop = vec![0, 1] }));
chk_neg!(t_wpre1_long, Rule::tWPRE1, |_| write_with(|d| d.extra = vec![-2, -1]));
chk!(t_wpst1, Rule::tWPST1, [], |bad| write_with(|d| if bad { d.drop = vec![14, 15] }));
chk_neg!(t_wpst1_long, Rule::tWPST1, |_| write_with(|d| d.extra = vec![16, 17]));
chk!(wdqs_edge_hole, Rule::wdqs_edge, [], |bad| write_with(|d| if bad { d.drop = vec![6] }));
chk!(x_data, Rule::x_data, [], |bad| write_with(|d| if bad { d.dqx[3] = 1 }));
chk!(t_divw, Rule::tDIVW, [], |bad| write_with(|d| d.data_shift = 54 + bad as i64));
chk!(t_divw_after, Rule::tDIVW, [], |bad| write_with(|d| d.data_shift = -55 - bad as i64));
chk!(t_dipw, Rule::tDIPW, [], |bad| write_with(|d| {
    for q in d.dq.iter_mut() {
        *q &= !1;
    }
    d.glitch = Some((3, 87 - bad as u64));
}));

#[test]
fn wdqs_stray_toggle_is_reported() {
    let mut b = rdy();
    let a = b.cur;
    let t = b.edge(a) + 1000;
    b.wdqs_toggle(0, t, true);
    b.wdqs_toggle(0, t + 157, false);
    fin(&mut b, a + 40);
    assert!(b.has(Rule::wdqs_edge));
}

fn read_with(f: impl Fn(&mut Bench, u64) -> Option<(u64, Vec<usize>)>) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 102;
    b.rd(r, bk, 0, false);
    match f(&mut b, r) {
        Some((off, drop)) => {
            b.read_strobe_x(0, r, off as i64, false, &drop);
        }
        None => {
            b.read_strobe(0, r, 0, false);
        }
    }
    fin(&mut b, r + 100);
    b
}
chk!(t_wpre2, Rule::tWPRE2, [], |bad| read_with(|_, _| if bad { Some((0, vec![6, 7])) } else { None }));
chk!(t_wpst2, Rule::tWPST2, [], |bad| read_with(|_, _| if bad { Some((0, vec![18, 19])) } else { None }));
chk_neg!(t_wpst2_long, Rule::tWPST2, |_| read_with(|b, r| {
    let rl = b.ch.mode_registers().rl() as u64;
    let anchor = b.edge(r) + (rl - 2) * b.tck;
    b.wdqs_toggle(0, anchor + 20 * b.ui, true);
    b.wdqs_toggle(0, anchor + 21 * b.ui, false);
    None
}));

// ---------------------------------------------------------------------------------------------------- parity
chk!(data_parity_error, Rule::data_parity_error, [], |bad| {
    let mut b = Bench::new(cfg_default());
    b.mr.pl = 2;
    b.mr.mr0 |= 0x20;
    b.init();
    write_on(b, |d| d.parity = Some(if bad { 1 << 2 } else { 0 }))
});

chk!(ca_parity_error, Rule::ca_parity_error, [], |bad| {
    let mut b = Bench::new(cfg_default());
    b.mr.mr0 |= 0x40;
    b.init();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    if bad {
        b.bad_apar.insert(a + 5);
    }
    fin(&mut b, a + 30);
    b
});

// ---------------------------------------------------------------------------------------------------- initialization
fn init_with(f: impl Fn(&mut InitKnobs)) -> Bench {
    let mut b = Bench::new(cfg_default());
    let mut kn = InitKnobs::default();
    f(&mut kn);
    b.init_with(&kn);
    let a = b.cur;
    fin(&mut b, a + 20);
    b
}
chk!(t_init1, Rule::tINIT1, [], |bad| init_with(|k| k.reset_low_ps = 200_000_000 - bad as u64));
chk!(t_init2, Rule::tINIT2, [], |bad| init_with(|k| k.ck_static_ps = 10_000 - bad as u64));
chk!(t_init3, Rule::tINIT3, [], |bad| init_with(|k| k.tinit3_ps = 4_000_000_000 - bad as u64));
chk!(t_init4, Rule::tINIT4, [], |bad| init_with(|k| k.rises = 11 - bad as u64));
chk!(t_init5, Rule::tINIT5, [], |bad| init_with(|k| {
    k.mrs_delay_ps = 200_000;
    k.mrs_early = bad;
}));
chk!(t_init7, Rule::tINIT7, [], |bad| init_with(|k| k.pattern_ps = 1256 - bad as u64));
chk!(t_pw_reset, Rule::tPW_RESET, [], |bad| {
    let mut b = rdy();
    let mut kn = InitKnobs::default();
    kn.again = true;
    kn.reset_low_ps = 1_000_000 - bad as u64;
    kn.ck_static_ps = kn.reset_low_ps;
    b.clear();
    b.init_with(&kn);
    let a = b.cur;
    fin(&mut b, a + 20);
    b
});

// ---------------------------------------------------------------------------------------------------- boundaries pinned from the other side
// (added by the mutation run: tools/hbm3/mutate.sh, docs/ref/hbm3/mutation-report.md)

/// The clock stops after a RISING edge (CK high): the restart edge is falling.
fn clock_stop_high(sr: bool, x_off: u64) -> Bench {
    let mut b = rdy();
    let p = b.cur;
    let x = p + x_off;
    let s = x + 1;
    let e = s + 11;
    pd(&mut b, p, e, sr);
    b.run_to(x);
    b.skip(1_000_000);
    fin(&mut b, e + 60);
    b
}
chk!(t_ckpde_ck_high, Rule::tCKPDE, [], |bad| clock_stop_high(false, 26 - 2 * bad as u64));
chk!(t_cksre_ck_high, Rule::tCKSRE, [], |bad| clock_stop_high(true, 26 - 2 * bad as u64));

chk!(t_cpded_last_beat, Rule::tCPDED, [], |bad| {
    // the hold covers the half cycles up to tCPDED - 1 after the entry beat
    let mut b = rdy();
    let p = b.cur;
    pd(&mut b, p, p + 36, false);
    if bad {
        b.row_beat(p + lim(&b, Rule::tCPDED) - 1, 0b1110);
    }
    fin(&mut b, p + 80);
    b
});

chk!(t_ch_abs_hi, Rule::tCH_abs, [Rule::tCL_abs], |bad| if bad { clock_widths(346, 282) } else { clock_widths(345, 283) });
chk!(t_cl_abs_hi, Rule::tCL_abs, [Rule::tCH_abs], |bad| if bad { clock_widths(282, 346) } else { clock_widths(283, 345) });
chk!(t_wqs_abs_lo, Rule::tWQS_abs, [], |bad| write_with(|d| d.fall_delay = -15 - bad as i64));
chk!(t_wdqs_alternating_periods, Rule::tWDQS, [], |bad| write_with(|d| {
    d.pitch = Some(156);
    d.wiggle = bad as i64;
}));

/// A CK rising edge exactly `extra` ps after `epoch + limit`: the rule needs a strict excess.
fn refresh_age_exact(extra: u64) -> Bench {
    let mut b = rdy();
    let epoch = b.edges[25];
    let target = epoch + 9 * 3_900_000 + extra;
    let h = b.align_rising(target, 30);
    b.run_to(h);
    b.flush();
    b
}
chk!(refresh_age_to_the_ps, Rule::tREFI_postpone, [Rule::tCL_abs], |bad| refresh_age_exact(bad as u64));

fn tras_max_exact(extra: u64) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let ref_t = b.edge(a + 2);
    let target = ref_t + 9 * 3_900_000 + extra;
    let h = b.align_rising(target, a + 1000);
    b.pre(h, bk);
    b.run_to(h);
    b.flush();
    b
}
chk!(tras_max_to_the_ps, Rule::tRAS_max, [Rule::tREFI_postpone, Rule::tCL_abs], |bad| tras_max_exact(bad as u64));

fn pd_max_exact(extra: u64) -> Bench {
    let mut b = rdy();
    let p = b.cur;
    let (x, s) = (p + 27, p + 28);
    let e = s + 10;
    pd(&mut b, p, e, false);
    let entry_t = b.edge(p);
    b.run_to(x);
    let target = entry_t + 9 * 3_900_000 + extra;
    // the restart edge s so that the exit edge e = s + 10 sits exactly at `target`
    b.align_edge(s, target - 10 * b.half);
    b.run_to(e);
    b.flush();
    b
}
chk!(tpd_max_to_the_ps, Rule::tPD_max, [Rule::tREFI_postpone], |bad| pd_max_exact(bad as u64));

chk!(t_init5_to_the_ps, Rule::tINIT5, [Rule::tCL_abs], |bad| {
    let mut b = Bench::new(cfg_default());
    let mut kn = InitKnobs::default();
    kn.mrs_delay_ps = 200_000;
    kn.mrs_align = Some(-(bad as i64));
    b.init_with(&kn);
    let a = b.cur;
    fin(&mut b, a + 20);
    b
});
