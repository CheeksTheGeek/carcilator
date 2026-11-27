// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CS to command/address latency (CAL, §4.15) and gear-down (§4.18): scenarios with the pin-level harness, one
//! negative and one boundary positive per feature-owned rule.

mod common;
mod featutil;
use common::*;
use ddr4::features::gear_down::{GearDown, Mode};
use ddr4::{Addr, Bits, Density, Rule, Width, mr};
use featutil::*;

// ------------------------------------------------------------------------------------------------ CAL helpers

/// MR4 CAL field code of a latency in clocks (Table 72).
fn cal_code(cal: u32) -> u32 {
    match cal {
        0 => 0,
        3 => 1,
        4 => 2,
        5 => 3,
        6 => 4,
        8 => 5,
        _ => panic!("no CAL code for {cal}"),
    }
}

fn mr4_cal(h: &Harness, cal: u32) -> Cmd {
    mrs_with(h, 4, |op| {
        mr::encode_field(mr::field(4, "CS to CMD"), op, cal_code(cal))
    })
}

/// CS_n low pulse (DES-looking pins) at the next edge.
fn pulse(h: &mut Harness) -> u64 {
    h.tick_raw(Cmd::Des, |p| p.cs_n = Bits::known(0))
}

/// `c` under CAL = `cal`: a CS_n pulse, then DES, then the command pins `cal` edges after the pulse (CS_n high).
/// Returns the command edge.
fn cal_cmd(h: &mut Harness, cal: u64, c: Cmd) -> u64 {
    h.cs_high = true;
    pulse(h);
    for _ in 1..cal {
        h.tick(Cmd::Des);
    }
    h.tick(c)
}

/// Enable CAL = `cal` (the MRS itself is sampled the plain way); returns the MRS edge.
fn enable_cal(h: &mut Harness, cal: u32) -> u64 {
    let c = mr4_cal(h, cal);
    h.cs_high = false;
    let m = h.tick(c);
    h.cs_high = true;
    m
}

fn disable_cal(h: &mut Harness, cal: u64) -> u64 {
    let c = mr4_cal(h, 0);
    cal_cmd(h, cal, c)
}

// ------------------------------------------------------------------------------------------------ CAL scenarios

#[test]
fn cal_samples_command_after_cs() {
    for &cal in &[5u32, 6, 8] {
        let mut h = ready24();
        let m = enable_cal(&mut h, cal);
        assert_eq!(h.dev.mode_registers().cal(), Some(cal));
        let ready = m + nck(&h, "tMOD") + cal as u64;
        h.until(ready);
        h.assert_clean();
        let a = cal_cmd(&mut h, cal as u64, act0());
        assert_eq!(a, ready + cal as u64, "the command is sampled CAL edges after its CS_n pulse");
        let trcd = h.dev.timings().core.trcd.nck as u64;
        h.until(a + trcd);
        h.dev.memory_mut().backdoor_write(
            Addr {
                bg: 0,
                ba: 0,
                row: 1,
                col: 0,
            },
            &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        );
        let rd = cal_cmd(&mut h, cal as u64, Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        });
        h.des(40);
        h.assert_clean();
        let reads = h.take_reads();
        let rl = h.dev.latency().rl() as u64;
        assert!(!reads.is_empty());
        // The first beat appears RL after the command edge (not after the CS_n edge).
        assert_eq!(reads[0].0, rd + rl, "CAL = {cal}");
        assert_eq!(reads[0].1.val, 0x11);
    }
}

#[test]
fn cal_back_to_back_pulses() {
    // CS_n low for two consecutive edges makes two commands tCAL later.
    let mut h = ready24();
    let cal = 5u64;
    let m = enable_cal(&mut h, cal as u32);
    h.until(m + nck(&h, "tMOD") + cal);
    h.cs_high = true;
    let j = pulse(&mut h);
    pulse(&mut h);
    for _ in 2..cal {
        h.tick(Cmd::Des);
    }
    let e1 = h.tick(act0());
    // The second pulse gives a second command at e1 + 1: a DES-looking encoding with CS_n high is DES decoded as
    // a command with pins a = 0 / act_n = 1 = MRS (A16..A14 = 000).
    assert_eq!(e1, j + cal);
    let e2 = h.tick(Cmd::Prea);
    assert_eq!(e2, e1 + 1);
    h.des(4);
    // ACT at e1 and PREA at e1 + 1: PREA before tRAS is a tRAS violation only; both commands arrived.
    assert_eq!(h.rules(), [Rule::tRAS].into_iter().collect());
}

/// Self refresh entry and exit with CAL (Fig 45): CS_n pulse, the SRE command pins `tCAL` later with CKE low, SRX
/// with CS_n high, the next valid command with its own CS_n pulse.
#[test]
fn cal_self_refresh_entry_exit() {
    let cal = 5u64;
    let build = |extra: u64| {
        let mut h = ready24();
        let m = enable_cal(&mut h, cal as u32);
        h.until(m + nck(&h, "tMOD") + cal);
        // SRE: CKE falls with the command pins of REF, CS_n low `cal` edges earlier.
        pulse(&mut h);
        for _ in 1..cal {
            h.tick(Cmd::Des);
        }
        h.cke = false;
        let sre = h.tick(Cmd::Ref { bg0: false });
        h.until(sre + nck(&h, "tCKESR") + 3);
        h.cke = true;
        let srx = h.tick(Cmd::Des);
        // The first command that needs no locked DLL: tXS after SRX, its CS_n pulse tCAL earlier.
        let txs = nck(&h, "tXS");
        h.until(srx + txs - extra - cal);
        let a = cal_cmd(&mut h, cal, act0());
        assert_eq!(a, srx + txs - extra);
        h.des(4);
        h
    };
    build(0).assert_clean();
    assert_eq!(build(1).rules(), [Rule::tXS].into_iter().collect());
}

/// Power-down entry and exit with CAL (Figs 46/47): an ACT under CAL, PDE with DES, PDX, a command after tXP.
#[test]
fn cal_power_down_entry_exit() {
    let mut h = ready24();
    let cal = 5u64;
    let m = enable_cal(&mut h, cal as u32);
    h.until(m + nck(&h, "tMOD") + cal);
    let a = cal_cmd(&mut h, cal, act0());
    // PDE after tACTPDEN with DES on the command bus (CS_n high).
    h.until(a + 2);
    h.cke = false;
    let pde = h.tick(Cmd::Des);
    h.until(pde + nck(&h, "tPD") + 2);
    h.cke = true;
    let pdx = h.tick(Cmd::Des);
    let txp = nck(&h, "tXP");
    h.until(pdx + txp - cal);
    let r = cal_cmd(&mut h, cal, Cmd::Pre { bg: 0, ba: 0 });
    assert_eq!(r, pdx + txp);
    h.des(4);
    // PRE soon after the ACT violates tRAS only; the power-down handshake is clean.
    assert_eq!(h.rules(), [Rule::tRAS].into_iter().collect());
}

/// A command without its CS_n pulse does not execute: ACT pins with CS_n high everywhere leave the bank idle.
#[test]
fn cal_command_needs_its_cs_pulse() {
    let mut h = ready24();
    let cal = 5u64;
    let m = enable_cal(&mut h, cal as u32);
    h.until(m + nck(&h, "tMOD") + cal);
    h.cs_high = true;
    h.tick(act0()); // pins only, no CS_n pulse
    h.des(10);
    h.assert_clean();
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
}

// ------------------------------------------------------------------------------------------------ CAL CHK

fn cal_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The programmed CAL is at least tCAL(min) = max(3 nCK, 3.748 ns) = 5 nCK at 833 ps.
    case!(Rule::tCAL, &[], |bad| {
        let mut h = ready24();
        let min = nck(&h, "tCAL") as u32;
        assert_eq!(min, 5);
        let c = mr4_cal(&h, if bad { min - 1 } else { min });
        h.tick(c);
        h.cs_high = true;
        h.des(60);
        h
    });
    // The next command after an MRS that enables CAL: tMOD + tCAL.
    case!(Rule::tMOD_tCAL, &[], |bad| {
        let mut h = ready24();
        let cal = 5u64;
        let m = enable_cal(&mut h, cal as u32);
        let t = nck(&h, "tMOD") + cal;
        h.until(gap(m, t, bad) - cal);
        let a = cal_cmd(&mut h, cal, act0());
        assert_eq!(a, gap(m, t, bad));
        h.des(4);
        h
    });
    // The next MRS after an MRS that enables CAL: tMRD_CAL = tMOD + tCAL.
    case!(Rule::tMRD_tCAL, &[], |bad| {
        let mut h = ready24();
        let cal = 5u64;
        let m = enable_cal(&mut h, cal as u32);
        let t = nck(&h, "tMOD") + cal;
        h.until(gap(m, t, bad) - cal);
        let c = mrs_with(&h, 4, |op| op);
        let e = cal_cmd(&mut h, cal, c);
        assert_eq!(e, gap(m, t, bad));
        h.des(4);
        h
    });
    v
}

#[test]
fn chk_cal_rules() {
    run_cases_both(cal_cases);
}

#[test]
fn chk_cal_rules_are_covered() {
    assert_covers(
        &cal_cases(),
        &[Rule::tCAL, Rule::tMOD_tCAL, Rule::tMRD_tCAL],
    );
}

/// With CAL disabled again by an MRS the plain tMOD applies.
#[test]
fn cal_disable_returns_to_plain_timing() {
    let mut h = ready24();
    let cal = 5u64;
    let m = enable_cal(&mut h, cal as u32);
    h.until(m + nck(&h, "tMOD") + cal);
    let d = disable_cal(&mut h, cal);
    h.cs_high = false;
    h.until(d + nck(&h, "tMOD"));
    h.tick(act0());
    h.des(4);
    h.assert_clean();
}

/// An MRS that keeps CAL on still needs tMOD + tCAL before the next command (Figs 42/44: "computed on the new
/// setting").
#[test]
fn cal_mrs_with_cal_on_needs_tmod_plus_tcal() {
    let mut h = ready24();
    let cal = 5u64;
    let m = enable_cal(&mut h, cal as u32);
    h.until(m + nck(&h, "tMOD") + cal);
    // An MRS that changes MR1 (an RTT_NOM-free write of the same value is exempt only when nothing changes).
    let c = mrs_with(&h, 2, |op| op ^ (1 << 12)); // write CRC bit toggled: a real change
    let e = cal_cmd(&mut h, cal, c);
    h.until(e + nck(&h, "tMOD") + cal - 1 - cal);
    cal_cmd(&mut h, cal, act0());
    h.des(2);
    assert_eq!(h.rules(), [Rule::tMOD_tCAL].into_iter().collect());
}
