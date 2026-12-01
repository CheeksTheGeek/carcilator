// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4 (loopback): the rules of the loopback test modes (JESD270-4A §6.8, §13.5.7 - §13.5.14, Table 146 notes 11 and 16, Table 62). Every rule is run once
//! on the violating side (exactly this rule must be reported, nothing else) and once at the limit / on the legal side (nothing may be reported). The timed rules are
//! run at the femtosecond: one femtosecond inside the limit, then exactly at it.
mod common;
use common::Chg;
use common::ctx::*;
use common::lbh::*;
use hbm4::loopback::{T_CMISR_FS, T_SMISR_FS};
use hbm4::port1500::op;
use hbm4::{Rule, Stack};

macro_rules! chk {
    ($rule:path, $name:ident, $f:expr) => {
        #[test]
        fn $name() {
            let f: fn(i64) -> Vec<Rule> = $f;
            assert_eq!(f(-1), vec![$rule], "one step inside the limit");
            let at = f(0);
            assert!(at.is_empty(), "at the limit nothing may be reported: {at:?}");
        }
    };
}

fn rules_of(c: &Ctx) -> Vec<Rule> {
    let mut v: Vec<Rule> = c.h.viol.iter().map(|v| v.rule).collect();
    v.sort();
    v.dedup();
    v
}

/// A quiet port (events only) whose WRST_n pulse and first cycle lie 2 us after the power-down entry of `s`.
fn lb_port(s: &mut S) -> Port {
    let t0 = s.c.h.edge(s.c.b + s.p) + 2_000_000_000;
    let mut p = port_start_at(&mut s.c.h, t0);
    p.quiet = true;
    p
}

// DWORD_MISR captured `d` fs after the limit tSMISR (defined here) after the last data sample of a write
chk!(Rule::tSMISR, t_smisr, |d| {
    let mut s = S::new(mr7(3, false), true);
    let mut port = lb_port(&mut s);
    port.wir(&mut s.c.h, ALL | op::DWORD_MISR as u16);
    s.o = s.p + 12_000;
    let cyc = s.cyc();
    s.wr(0, &wdata(1));
    // UI 7 is sampled tWDQS2DQ_I after its WDQS edge
    let t_c = s.c.h.edge(2 * cyc) + s.c.wl * s.c.h.tck + 7 * s.c.h.ui + s.c.h.x_fs;
    port.t = (t_c as i64 + T_SMISR_FS as i64 + d) as u64;
    port.cyc(&mut s.c.h, false, true, false, false, false);
    s.o += 700;
    let _ = s.finish();
    rules_of(&s.c)
});

// the AWORD modes are enabled at the port update U; the first CK edge comes `d` fs after tCMISR (defined here)
chk!(Rule::tCMISR, t_cmisr, |d| {
    let mut a = Aw::new(0b100);
    let u = a.port.t - 20_000_000;
    a.restart_at((u as i64 + T_CMISR_FS as i64 + d) as u64);
    let beats = pattern_beats(4, 3);
    a.cycles(&beats);
    a.stop();
    a.finish();
    rules_of(&a.c)
});

// a column command in a DWORD loopback mode: RDA is not one of the allowed commands, RD is
chk!(Rule::lb_cmd, lb_command, |d| {
    let mut s = S::new(mr7(1, false), true);
    if d < 0 {
        let cyc = s.cyc();
        s.c.h.rd(cyc, 0, 0, 0, true);
        s.o += GAP;
    } else {
        s.rd(0);
    }
    let _ = s.finish();
    rules_of(&s.c)
});

// ... and an MRS to MR3 (not allowed) against MR14 (allowed: VREFD)
chk!(Rule::lb_cmd, lb_command_mrs, |d| {
    let mut s = S::new(mr7(1, false), true);
    let o = s.o;
    if d < 0 {
        s.c.mrs(o, 3, 24);
    } else {
        s.c.mrs(o, 14, 0x40);
    }
    s.o += GAP;
    let _ = s.finish();
    rules_of(&s.c)
});

// the AWORD modes enabled while MR7 enables the DWORD loopback
chk!(Rule::lb_both, lb_both, |d| {
    let mut a = Aw::new_with(0b100, if d < 0 { Some(mr7(0, false)) } else { None });
    a.finish();
    rules_of(&a.c)
});

// the DWORD loopback enabled through MODE_REGISTER_DUMP_SET while the AWORD modes are on (a negative only)
#[test]
fn lb_both_dump() {
    let mut a = Aw::new(0b100);
    a.port.wir(&mut a.c.h, ALL | op::MODE_REGISTER_DUMP_SET as u16);
    let mut w = vec![false; 1607];
    w[8 * 7] = true;
    a.port.wdr(&mut a.c.h, 1607, &w, false, true);
    a.finish();
    // the 1607-bit register takes 64 us to shift: the refresh debt and the power-down time are artefacts of the long port transfer
    let r = rules_of(&a.c);
    assert!(r.contains(&Rule::lb_both) && r.iter().all(|x| matches!(x, Rule::lb_both | Rule::tREFI_post | Rule::tPD_max)), "{r:?}");
}

// AWORD enabled outside power-down (CK stopped in normal operation)
chk!(Rule::aword_entry, aword_entry, |d| {
    if d < 0 {
        let mut c = ctx();
        let t0 = c.h.edge(c.b) + 3_000_000_000;
        let mut port = port_start_at(&mut c.h, t0);
        port.wir(&mut c.h, ALL | op::AWORD_MISR_CONFIG as u16);
        let w: Vec<bool> = (0..8).map(|i| 0b100u32 >> i & 1 == 1).collect();
        port.wdr(&mut c.h, 8, &w, false, true);
        rules_of(&c)
    } else {
        let mut a = Aw::new(0b100);
        a.finish();
        rules_of(&a.c)
    }
});

// ... and enabled while CK still toggles in power-down (the CK edges that follow also meet tCMISR: not exclusive)
#[test]
fn aword_entry_with_ck_toggling() {
    let mut c = ctx();
    c.pde(2);
    let e = 2 + 20_000;
    c.hold(4, e);
    let t0 = c.h.edge(c.b + 100) + 3_000_000_000;
    let mut port = port_start_at(&mut c.h, t0);
    port.quiet = true;
    port.wir(&mut c.h, ALL | op::AWORD_MISR_CONFIG as u16);
    let w: Vec<bool> = (0..8).map(|i| 0b100u32 >> i & 1 == 1).collect();
    port.wdr(&mut c.h, 8, &w, false, true);
    c.row_at(e, 0b1111);
    c.finish(e + 80);
    assert!(rules_of(&c).contains(&Rule::aword_entry), "{:?}", c.violations());
}

// a write with write parity on needs WDBI and ECC (MD) in a loopback mode (Table 62); DPAR is driven by the controller
chk!(Rule::lb_par, lb_parity, |d| {
    // MR0: WPAR (OP5) and WDBI (OP1); MR9 OP0 = MD only on the legal side
    let mut s = S::build(mr7(3, false), if d < 0 { 0x24 } else { 0x26 }, if d < 0 { None } else { Some(1) });
    s.wr(0, &wdata(5));
    let _ = s.finish();
    rules_of(&s.c)
});

#[test]
fn lb_wrst_resets_aword_mode_and_register_state_machine() {
    // WRST_n low ends the AWORD modes: a CK restart afterwards is processed as normal power-down (R0 high exits)
    let mut a = Aw::new(0b111);
    a.port.t += 0;
    let t = a.port.t + 300_000_000;
    a.c.h.at(t, Chg::WrstN(false));
    a.c.h.at(t + 200_000_000, Chg::WrstN(true));
    a.c.h.advance_to(t + 300_000_000);
    a.restart_at(t + 2_000_000_000);
    let hs = a.hs;
    let e = hs + 2 * even(a.c.t.tckpdx + 12) + 2;
    for hc in hs..e {
        a.c.h.row.insert(hc, 0b1010);
    }
    a.c.h.row.insert(e, 0b1111);
    a.c.h.run_to_hc(e + 80);
    assert_eq!(a.c.h.dev.mode(), hbm4::Mode::Normal, "the device left power-down: the AWORD modes were off");
    let _ = Stack::G24H8;
}
