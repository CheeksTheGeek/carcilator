// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR4 (part 3): CKE# rules (power-down, self refresh), initialization rules, DLL (tDL) and bus snooping state.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]
mod common;
use common::*;
use gddr4::{Bits, CaFrame, Cmd, Rule};

/// CKE# high for cycles s..x (exclusive); the command (NOP, or `first` for the entry cycle) is driven on each.
fn cke_high(b: &mut Bench, s: u64, x: u64) {
    for i in s..x {
        b.cke(i, true);
    }
}

#[test]
fn chk_tcke_high_pulse() {
    bnd(Rule::tCKE, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let s = c + 3;
        let x = cy(s + t.tcke as u64, d);
        cke_high(&mut b, s, x);
        b.run_cycles(x + 20);
        b
    });
}

#[test]
fn chk_tcke_low_pulse() {
    bnd(Rule::tCKE, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let s = c + 3;
        let x = s + 10;
        cke_high(&mut b, s, x);
        // CKE# low from x for tCKE cycles, then high again
        let s2 = cy(x + t.tcke as u64, d);
        cke_high(&mut b, s2, s2 + 10);
        b.run_cycles(s2 + 30);
        b
    });
}

#[test]
fn chk_tpdix() {
    bnd(Rule::tPDIX, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let s = c + 3;
        let x = s + 10;
        cke_high(&mut b, s, x);
        b.act(cy(x + t.tpdix as u64, d), 0, 1);
        b.run_cycles(x + t.tpdix as u64 + 8);
        b
    });
}

#[test]
fn chk_cke_access_read() {
    bnd(Rule::CKE_access, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.act(c, 0, 1);
        let r = c + t.trcdrd as u64;
        b.rd(r, 0, 0, false);
        // power-down entry once the read postamble is complete: CL + 5 clocks after the READ
        let s = cy(r + b.cl as u64 + 5, d);
        cke_high(&mut b, s, s + 6);
        b.run_cycles(s + 12);
        b
    });
}

#[test]
fn chk_cke_access_write() {
    let (mut b, c) = ready();
    let t = tm(&b);
    b.act(c, 0, 1);
    let w = c + t.trcdwr as u64 + 2;
    b.write(w, 0, 0, false, &DATA);
    // CKE# high in the middle of the write burst
    cke_high(&mut b, w + 5, w + 9);
    b.run_cycles(w + 30);
    assert!(b.has(Rule::CKE_access), "{}", b.report());
    // after the postamble: allowed
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.write(w - 1, 0, 0, false, &DATA);
    let s = w - 1 + b.wl as u64 + 8;
    cke_high(&mut b, s, s + 6);
    b.run_cycles(s + 12);
    assert!(!b.has(Rule::CKE_access), "{}", b.report());
}

#[test]
fn chk_cke_entry_and_exit_commands() {
    // CKE# rising with an ACTIVE
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.cke(c, true);
    b.run_cycles(c + 6);
    assert!(b.has(Rule::CKE_entry), "{}", b.report());
    // CKE# rising between the two cycles of a command
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    b.cke(c + 1, true);
    b.cke(c + 2, true);
    b.run_cycles(c + 8);
    assert!(b.has(Rule::CKE_entry), "{}", b.report());
    // power-down exit registered with a command
    let (mut b, c) = ready();
    cke_high(&mut b, c + 2, c + 10);
    b.act(c + 10, 0, 1);
    b.run_cycles(c + 20);
    assert!(b.has(Rule::CKE_exit), "{}", b.report());
}

fn sre(b: &mut Bench, s: u64, x: u64) {
    // AUTO REFRESH encoding with CKE# rising = self refresh entry; CKE# high until x, then low with a NOP
    b.aref(s);
    b.cke(s, true);
    cke_high(b, s + 1, x);
}

#[test]
fn chk_sre_needs_idle_banks() {
    let (mut b, c) = ready();
    b.act(c, 0, 1);
    sre(&mut b, c + 30, c + 60);
    b.run_cycles(c + 80);
    assert!(b.has(Rule::SRE_state), "{}", b.report());
    let (mut b, c) = ready();
    sre(&mut b, c + 2, c + 20);
    b.run_cycles(c + 30);
    assert!(!b.has(Rule::SRE_state), "{}", b.report());
}

#[test]
fn chk_txsnr() {
    bnd(Rule::tXSNR, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let x = c + 30;
        sre(&mut b, c + 2, x);
        let a = cy(x + t.txsnr as u64, d);
        b.act(a, 0, 1);
        b.run_cycles(a + 8);
        b
    });
}

#[test]
fn chk_txsrd() {
    bnd(Rule::tXSRD, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        let x = c + 30;
        sre(&mut b, c + 2, x);
        b.act(x + t.txsnr as u64, 0, 1);
        let r = cy(x + t.txsrd as u64, d);
        b.rd(r, 0, 0, false);
        b.run_cycles(r + 50);
        b
    });
}

#[test]
fn chk_self_refresh_resets_refresh_interval() {
    // a long self refresh does not make the refresh overdue at the exit
    let (mut b, c) = ready();
    b.keep_log = false;
    let t = tm(&b);
    let n = t.trefc / t.tck_ps;
    let x = c + 2 * n;
    sre(&mut b, c + 2, x);
    b.act(x + t.txsnr as u64, 0, 1);
    b.run_cycles(x + t.txsnr as u64 + 8);
    assert!(b.viol.is_empty(), "{}", b.report());
    // power-down for longer than tREFC: the first command afterwards is reported
    let (mut b, c) = ready();
    b.keep_log = false;
    let x = c + 2 * n;
    cke_high(&mut b, c + 2, x);
    b.act(x + t.tpdix as u64, 0, 1);
    b.run_cycles(x + t.tpdix as u64 + 8);
    assert!(b.only(Rule::tREFC), "{}", b.report());
}

#[test]
fn chk_dtd_in_low_power() {
    let (mut b, c) = ready();
    let s = c + 3;
    cke_high(&mut b, s, s + 8);
    // DATA TERMINATOR DISABLE on the pins while CKE# is high
    let (cs, ras, cas, we) = Cmd::Dtd.pins();
    b.drive(
        s + 4,
        CycleDrive {
            cs,
            ras,
            cas,
            we,
            a: Bits::known(0),
            cke_hi: true,
        },
    );
    b.run_cycles(s + 14);
    assert!(b.only(Rule::DTD_state), "{}", b.report());
}

#[test]
fn chk_pre_all_then_trp() {
    bnd(Rule::tRP, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.pre_all(c);
        b.aref(cy(c + t.trp as u64, d));
        b.run_cycles(c + t.trp as u64 + 6);
        b
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// DLL
// ---------------------------------------------------------------------------------------------------------------------------------
#[test]
fn chk_tdl_after_dll_reset() {
    bnd(Rule::tDL, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.mrs(c, 0, gddr4::mr::mr_opcode(b.cl, b.wl, b.wr, true));
        b.act(c + 8, 0, 1);
        let r = cy(c + t.tdl as u64, d);
        b.rd(r, 0, 0, false);
        b.run_cycles(r + 50);
        b
    });
}

#[test]
fn chk_tdl_after_dll_enable() {
    // DLL off, then on again: tDL before the first READ
    bnd(Rule::tDL, |d| {
        let (mut b, c) = ready();
        let t = tm(&b);
        b.mrs(
            c,
            1,
            gddr4::mr::emr_opcode(1, 2, false, false, false, false),
        );
        // a clock of 8 ns would be needed for DLL-off operation; the model only tracks the state here, so go straight back on
        let m2 = c + 2 + t.tmrd as u64;
        b.mrs(
            m2,
            1,
            gddr4::mr::emr_opcode(1, 2, true, false, false, false),
        );
        b.act(m2 + 8, 0, 1);
        let r = cy(m2 + t.tdl as u64, d);
        b.rd(r, 0, 0, false);
        b.run_cycles(r + 50);
        // the intermediate DLL-off state with a fast clock reports tCK on every cycle: only judge tDL
        let mut b2 = Bench::new(cfg("GDDR4-3200", 625), 1);
        b2.viol = b
            .viol
            .iter()
            .filter(|v| v.rule == Rule::tDL)
            .cloned()
            .collect();
        b2
    });
}

// ---------------------------------------------------------------------------------------------------------------------------------
// initialization (s3)
// ---------------------------------------------------------------------------------------------------------------------------------
/// Bench powered up with RESET released after `reset_ps`; CKE# / A0 per `(cke_hi, a0)`. Returns (bench, release time, first cycle).
fn pu(reset_ps: u64, cke_hi: bool, a0: bool) -> (Bench, u64, u64) {
    let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
    b.keep_log = false;
    let (t_rel, first) = b.power_up(reset_ps, 2_000_000, 10_000, 10_000, cke_hi, a0);
    (b, t_rel, first)
}

#[test]
fn chk_init_reset_low_time() {
    // power-on at t = 0, RESET released at base + reset_ps: >= 2 us (the model's shortened 200 us)
    bnd(Rule::INIT_reset, |d| {
        let (mut b, t_rel, _) = pu((1_990_000 + d) as u64, false, true);
        b.run_until(t_rel + 20_000);
        b
    });
}

#[test]
fn chk_init_tats() {
    // CKE# and A0 change at the setup event of cycle ca; RESET rises tATS (+d) later
    bnd(Rule::tATS, |d| {
        let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
        b.keep_log = false;
        let tats = 10_000u64;
        let ca = 3200u64;
        for c in 0..ca {
            b.drive(
                c,
                CycleDrive {
                    cke_hi: true,
                    a: Bits::known(1),
                    ..CycleDrive::nop()
                },
            );
        }
        let ts = b.rise(ca) - 156;
        let t_rel = (ts as i64 + tats as i64 + d) as u64;
        for c in ca..ca + 40 {
            b.drive(
                c,
                CycleDrive {
                    cke_hi: false,
                    a: Bits::known(1),
                    ..CycleDrive::nop()
                },
            );
        }
        b.at(t_rel, |p| p.reset = Bits::known(1));
        b.run_until(t_rel + 60_000);
        // the reset low time is fine (>= 2 us)
        assert!(t_rel > 2_000_000);
        b
    });
}

#[test]
fn chk_init_tath() {
    bnd(Rule::tATH, |d| {
        let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
        b.keep_log = false;
        let tath = 10_000u64;
        let cb = 3300u64;
        for c in 0..cb {
            b.drive(
                c,
                CycleDrive {
                    cke_hi: true,
                    a: Bits::known(1),
                    ..CycleDrive::nop()
                },
            );
        }
        // the pins change at the setup event of cycle cb: RESET rose tATH (+d) earlier
        let ts = b.rise(cb) - 156;
        let t_rel = (ts as i64 - tath as i64 - d) as u64;
        for c in cb..cb + 40 {
            b.drive(
                c,
                CycleDrive {
                    cke_hi: false,
                    a: Bits::known(1),
                    ..CycleDrive::nop()
                },
            );
        }
        b.at(t_rel, |p| p.reset = Bits::known(1));
        b.run_until(ts + 60_000);
        b
    });
}

#[test]
fn chk_init_termination_rfu_code() {
    let (mut b, t_rel, _) = pu(2_000_000, false, false);
    b.run_until(t_rel + 20_000);
    assert!(b.only(Rule::INIT_termination), "{}", b.report());
    for (cke, a0) in [(false, true), (true, true), (true, false)] {
        let (mut b, t_rel, _) = pu(2_000_000, cke, a0);
        b.run_until(t_rel + 20_000);
        assert!(b.viol.is_empty(), "{}", b.report());
    }
}

#[test]
fn chk_init_wait() {
    // a command before the 200 us (shortened to 2 us) wait is over
    let (mut b, t_rel, first) = pu(2_000_000, false, true);
    let c = (t_rel + 20_000 - b.base) / b.tck + 2;
    assert!(c < first - 10);
    b.pre_all(c);
    b.run_cycles(first + 4);
    assert!(b.only(Rule::INIT_wait), "{}", b.report());
}

fn init_steps(b: &mut Bench, first: u64, steps: &[(&str, u8, u16)]) -> u64 {
    let t = b.dev.timings().clone();
    let mut c = first;
    for (name, reg, op) in steps {
        match *name {
            "nop" => {}
            "pre" => b.pre_all(c),
            "mrs" => b.mrs(c, *reg, *op),
            "aref" => b.aref(c),
            "act" => b.act(c, 0, 1),
            _ => panic!(),
        }
        c += 2 + match *name {
            "pre" => t.trp as u64,
            "mrs" => t.tmrd as u64,
            "aref" => t.trfc as u64 + 2,
            _ => 1,
        };
    }
    c
}

fn mr_ops() -> [(&'static str, u8, u16); 4] {
    let m = modes_for("GDDR4-3200", 625);
    [
        ("mrs", 0, gddr4::mr::mr_opcode(m.cl, m.wl, m.wr, false)),
        (
            "mrs",
            1,
            gddr4::mr::emr_opcode(1, 2, true, false, false, false),
        ),
        ("mrs", 2, 0),
        ("mrs", 3, 0),
    ]
}

#[test]
fn chk_init_order() {
    let [m0, m1, m2, m3] = mr_ops();
    let ar = ("aref", 0u8, 0u16);
    let pre = ("pre", 0u8, 0u16);
    let nop = ("nop", 0u8, 0u16);
    // a legal sequence (the registers in another order) is clean
    let run = |steps: Vec<(&str, u8, u16)>| {
        let (mut b, _t, first) = pu(2_000_000, false, true);
        let steps: Vec<_> = std::iter::repeat_n(nop, 4).chain(steps).collect();
        let end = init_steps(&mut b, first, &steps);
        b.run_cycles(end + 4);
        b
    };
    let b = run(vec![pre, m3, m2, m1, m0, ar, ar]);
    assert!(b.viol.is_empty(), "{}", b.report());
    assert!(b.dev.init_done());
    // first command is a MODE REGISTER SET
    let b = run(vec![m0]);
    assert!(b.has(Rule::INIT_order), "{}", b.report());
    // AUTO REFRESH before all four registers
    let b = run(vec![pre, m0, m1, ar]);
    assert!(b.has(Rule::INIT_order), "{}", b.report());
    // MRS after the AUTO REFRESH
    let b = run(vec![pre, m0, m1, m2, m3, ar, m0]);
    assert!(b.has(Rule::INIT_order), "{}", b.report());
    // PRECHARGE ALL after fewer than two NOPs
    let (mut b, t_rel, first) = pu(2_000_000, false, true);
    let wait_end = t_rel - 10_000 + 2_000_000;
    let c_over = (wait_end - b.base).div_ceil(b.tck);
    assert!(c_over + 1 < first + 2);
    b.pre_all(c_over + 1);
    b.run_cycles(first + 4);
    assert!(b.has(Rule::INIT_order), "{}", b.report());
    // ACTIVE before initialization is complete
    let b = run(vec![pre, m0, m1, m2, m3, ("act", 0, 0)]);
    assert!(b.has(Rule::INIT_incomplete), "{}", b.report());
}

#[test]
fn chk_init_trp_and_tmrd_inside_the_sequence() {
    let [m0, ..] = mr_ops();
    let (mut b, _t, first) = pu(2_000_000, false, true);
    let c = first + 4;
    b.pre_all(c);
    // the first MRS one clock early after PRECHARGE ALL
    b.mrs(c + b.dev.timings().trp as u64 - 1, m0.1, m0.2);
    b.run_cycles(c + 40);
    assert!(b.has(Rule::tRP), "{}", b.report());
}

#[test]
fn chk_mrs_tmrd_between_registers_in_init() {
    let [m0, m1, ..] = mr_ops();
    let (mut b, _t, first) = pu(2_000_000, false, true);
    let c = first + 4;
    b.pre_all(c);
    let c1 = c + 2 + b.dev.timings().trp as u64;
    b.mrs(c1, m0.1, m0.2);
    b.mrs(c1 + b.dev.timings().tmrd as u64 - 1, m1.1, m1.2);
    b.run_cycles(c1 + 40);
    assert!(b.has(Rule::tMRD), "{}", b.report());
}

#[test]
fn reset_during_operation_restarts_initialization() {
    let (mut b, c) = ready();
    assert!(b.dev.init_done());
    let t = b.rise(c);
    b.at(t, |p| p.reset = Bits::known(0));
    b.run_cycles(c + 2);
    assert!(!b.dev.init_done());
    let _ = CaFrame::new(Cmd::Nop, 0, 0);
}
