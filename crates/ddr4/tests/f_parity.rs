// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CA parity (JESD79-4C §4.17): parity function KATs, scenarios, the error flow (ignore, log, status, ALERT_n, window,
//! precharge, recovery), persistent mode and the mode-register rules.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::features::ca_parity::{ParityLog, compute_par};
use ddr4::{Bits, Density, RankState, Rule, Width};

#[test]
fn parity_function_kat() {
    // Even parity: PAR makes the total number of ones even over ACT_n, A, BG, BA.
    assert!(!compute_par(Width::X8, false, 0, 0, 0));
    assert!(compute_par(Width::X8, true, 0, 0, 0), "ACT_n high is a one");
    assert!(compute_par(Width::X8, false, 1, 0, 0));
    assert!(!compute_par(Width::X8, false, 3, 0, 0));
    assert!(compute_par(Width::X8, false, 0, 1, 0));
    assert!(compute_par(Width::X8, false, 0, 0, 2));
    assert!(!compute_par(Width::X8, false, 0x1ffff, 0, 0) == (17 % 2 == 0));
    // A17 is covered on x4 only; BG1 on x4 and x8 only (the unused pins count as 0).
    assert!(compute_par(Width::X4, false, 1 << 17, 0, 0));
    assert!(!compute_par(Width::X8, false, 1 << 17, 0, 0));
    assert!(compute_par(Width::X8, false, 0, 2, 0));
    assert!(!compute_par(Width::X16, false, 0, 2, 0));
    // RAS_n/CAS_n/WE_n (A16:A14) are covered like every address pin.
    assert!(compute_par(Width::X16, false, 1 << 16, 0, 0));
    // Exhaustive single-pin flips toggle the parity.
    for b in 0..17 {
        assert_ne!(
            compute_par(Width::X8, false, 0x1234, 1, 2),
            compute_par(Width::X8, false, 0x1234 ^ (1 << b), 1, 2)
        );
    }
}

#[test]
fn parity_log_layout() {
    // Table 76: MPR0 = A7..A0, MPR1 = CAS_n/A15, WE_n/A14, A13..A8, MPR2 = PAR, ACT_n, BG1, BG0, BA1, BA0, A17, RAS_n/A16.
    let g = ParityLog {
        a: 0x2a5c9,
        act_n: true,
        bg: 0b10,
        ba: 0b01,
        par: true,
        c: 0,
    };
    assert_eq!(g.mpr_byte(0), 0xc9);
    assert_eq!(g.mpr_byte(1), 0xa5);
    // PAR 1, ACT_n 1, BG1 1, BG0 0, BA1 0, BA0 1, A17 1, A16 0.
    assert_eq!(g.mpr_byte(2), 0b1110_0110);
}

fn plcode(bin: &str) -> u32 {
    match Config::bin_tck_ps(bin).unwrap() {
        t if t >= 937 => 1,
        t if t >= 750 => 2,
        _ => 3,
    }
}

use ddr4::Config;

fn par_h_at(width: Width, bin: &str) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, bin);
    h.init(&MrSetup::default());
    let pl = plcode(bin);
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", pl));
    h.assert_clean();
    h
}

fn par_h() -> Harness {
    par_h_at(Width::X8, "DDR4-2400R")
}

#[test]
fn commands_with_parity_every_width_and_grade() {
    for (width, bin) in [
        (Width::X4, "DDR4-2400R"),
        (Width::X8, "DDR4-2400R"),
        (Width::X16, "DDR4-2400R"),
        (Width::X8, "DDR4-1600J"),
        (Width::X8, "DDR4-3200AA"),
    ] {
        let mut h = par_h_at(width, bin);
        let pl = h.dev.latency().pl as u64;
        assert_eq!(pl, [4, 5, 6][plcode(bin) as usize - 1], "{bin}");
        h.open(1, 2, 7);
        let dq = data8(width, 3);
        h.write_x(
            Cmd::Wr {
                bg: 1,
                ba: 2,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &dq,
            &WriteOpts::default(),
        );
        h.des_x(40);
        h.take_reads();
        let r = h.tick_ex(
            Cmd::Rd {
                bg: 1,
                ba: 2,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            Ex::default(),
        );
        h.des_x(40);
        let got = h.take_reads();
        // RL includes PL (§4.24.5): the first beat is on the bus RL clocks after the command.
        assert_eq!(got[0].0, r + h.dev.latency().rl() as u64, "{bin} {width:?}");
        assert_eq!(h.dev.latency().rl(), h.dev.latency().cl + pl as i64);
        let vals: Vec<Bits> = got.iter().map(|x| x.1).collect();
        assert_eq!(vals.len(), 8, "{}", h.fmt_viol());
        assert!(h.rules().is_empty(), "{bin} {width:?}\n{}", h.fmt_viol());
        for (i, v) in vals.iter().enumerate() {
            assert_eq!(*v, Bits::known(dq[i]), "{bin} {width:?} beat {i}");
        }
        h.assert_clean();
    }
}

#[test]
fn good_parity_everywhere_is_clean() {
    let mut h = par_h();
    let c = h.open(0, 0, 1);
    let _ = c;
    for i in 1..12u32 {
        h.tick_ex(
            Cmd::Act {
                bg: i % 4,
                ba: i / 4,
                row: i + 3,
            },
            Ex::default(),
        );
        h.des_x(10);
    }
    h.assert_clean();
    assert!(!h.dev.outputs().alert_oe);
}

/// Send an ACT with wrong parity; returns (cycle of the error, time of its edge).
fn bad_act(h: &mut Harness) -> (u64, u64) {
    let c = h.dev.cycle() + 1;
    let t = h.rise_time(c);
    h.tick_ex(
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 9,
        },
        Ex::bad_par(),
    );
    (c, t)
}

#[test]
fn parity_error_flow() {
    for (width, bin) in [
        (Width::X8, "DDR4-2400R"),
        (Width::X8, "DDR4-1600J"),
        (Width::X4, "DDR4-3200AA"),
        (Width::X16, "DDR4-2400R"),
    ] {
        let mut h = par_h_at(width, bin);
        let tm = h.dev.timings().clone();
        let pl = h.dev.latency().pl as u64;
        h.open(2, 1, 5);
        assert_ne!(h.dev.bank_state(2, 1), ddr4::BankState::Idle);
        trace_on();
        let (_, t_err) = bad_act(&mut h);
        // A command inside the window is ignored too (no violation, no state change).
        h.tick_ex(
            Cmd::Act {
                bg: 1,
                ba: 0,
                row: 4,
            },
            Ex::default(),
        );
        h.des_x(2);
        assert_eq!(
            h.dev.bank_state(0, 0),
            ddr4::BankState::Idle,
            "the errant ACT is ignored"
        );
        assert_eq!(
            h.dev.bank_state(1, 0),
            ddr4::BankState::Idle,
            "no command is executed in the window"
        );
        h.des_x(400);
        let tr = trace_take();
        assert_eq!(
            h.rules(),
            [Rule::ca_parity_error].into(),
            "{bin}\n{}",
            h.fmt_viol()
        );
        // ALERT_n: low within tPAR_ALERT_ON = PL + 6 ns, for a width inside [tPAR_ALERT_PW min, max].
        let a = tr
            .iter()
            .find(|x| x.2.alert_oe)
            .unwrap_or_else(|| panic!("no ALERT_n at {bin}"))
            .0;
        let r = tr.iter().find(|x| x.0 > a && !x.2.alert_oe).unwrap().0;
        assert!(
            a - t_err <= pl * h.tck + 6000,
            "{bin}: tPAR_ALERT_ON {} ps",
            a - t_err
        );
        let pw_min = tm.t("tPAR_ALERT_PW").nck as u64;
        let pw_max = ddr4::features::max_time(&tm, "tPAR_ALERT_PW").unwrap().nck as u64;
        let nck = (r - a) as f64 / h.tck as f64;
        assert!(
            nck >= pw_min as f64 && nck <= pw_max as f64,
            "{bin}: tPAR_ALERT_PW {nck} nCK ({pw_min}..{pw_max})"
        );
        // Status, log, precharge.
        assert!(h.fs().parity.error_status());
        assert_eq!(h.dev.mode_registers().op[5] >> 4 & 1, 1);
        let g = h.fs().parity.log().unwrap();
        assert_eq!(
            (g.act_n, g.a & 0x3fff, g.bg, g.ba),
            (false, 9, 0, 0),
            "{g:?}"
        );
        assert_eq!(
            h.dev.bank_state(2, 1),
            ddr4::BankState::Idle,
            "all pages are closed"
        );
        assert_eq!(h.dev.rank_state(), RankState::Idle);
        h.clear();
        // The device accepts commands again but parity checking is off: a bad-parity ACT executes silently.
        let (_, _) = bad_act(&mut h);
        h.des_x(2);
        assert_ne!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
        h.assert_clean();
        h.des_x(60);
        h.tick_ex(Cmd::Prea, Ex::default());
        h.des_x(40);
        // Clearing the status bit (MR5 A4 = 0) re-enables the check.
        h.mrs_set(5, |op| op & !(1 << 4));
        assert!(!h.fs().parity.error_status());
        assert!(h.fs().parity.log().is_none());
        h.assert_clean();
        let (_, _) = bad_act(&mut h);
        h.des_x(2);
        assert_eq!(h.rules(), [Rule::ca_parity_error].into());
        assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
    }
}

#[test]
fn only_a_zero_can_be_written_to_the_status_bit() {
    let mut h = par_h();
    h.mrs_set(5, |op| op | 1 << 4);
    assert_eq!(
        h.dev.mode_registers().op[5] >> 4 & 1,
        0,
        "the DRAM blocks a 1"
    );
    assert!(!h.fs().parity.error_status());
    h.assert_clean();
}

#[test]
fn persistent_mode_keeps_checking_and_keeps_the_first_log() {
    let mut h = par_h();
    h.mrs_set(5, |op| op | 1 << 9);
    bad_act(&mut h);
    h.des_x(400);
    assert_eq!(h.rules(), [Rule::ca_parity_error].into());
    h.clear();
    // Checking continues: a second error is reported although the status bit is still 1; the first log is kept.
    h.tick_ex(
        Cmd::Act {
            bg: 3,
            ba: 3,
            row: 0x55,
        },
        Ex::bad_par(),
    );
    h.des_x(400);
    assert_eq!(h.rules(), [Rule::ca_parity_error].into());
    let g = h.fs().parity.log().unwrap();
    assert_eq!((g.bg, g.ba), (0, 0), "the first errant frame stays logged");
    assert_eq!(h.fs().parity.errors(), 2);
}

#[test]
fn an_errant_self_refresh_entry_becomes_power_down() {
    // Fig 60: the erroneous SRE is masked and the DRAM enters (precharge) power-down instead.
    let mut h = par_h();
    h.cke = false;
    h.tick_ex(Cmd::Ref { bg0: false }, Ex::bad_par());
    h.des_x(4);
    assert_eq!(h.dev.rank_state(), RankState::PrechargePowerDown);
    assert_eq!(h.rules(), [Rule::ca_parity_error].into());
}

#[test]
fn x_on_par_is_an_error() {
    let mut h = par_h();
    h.tick_ex(
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 1,
        },
        Ex {
            par: ParMode::X,
            ..Ex::default()
        },
    );
    h.des_x(2);
    assert!(
        h.rules().contains(&Rule::ca_parity_error),
        "{}",
        h.fmt_viol()
    );
}

#[test]
fn mode_register_rules() {
    // PL may change only from disabled; the parity status must be 0 when enabling; no DLL-off; PL >= the grade's PL.
    let mut h = par_h();
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 3));
    assert_eq!(h.rules(), [Rule::mr_combination].into());
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 1));
    assert_eq!(h.rules(), [Rule::mr_combination].into(), "PL4 at DDR4-2400");
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.mrs_set(5, |op| set(op, 5, "C/A Parity Latency", 2) | 1 << 4);
    assert_eq!(
        h.rules(),
        [Rule::mr_combination].into(),
        "enabled with the status bit set"
    );
    let mut h = par_h();
    h.mrs_set(1, |op| op & !1);
    assert!(
        h.rules().contains(&Rule::mr_combination),
        "parity with the DLL off"
    );
}

#[test]
fn commands_in_the_unknown_window_are_executed() {
    // tPAR_UNKNOWN = PL nCK: commands up to PL clocks before the error are not guaranteed to execute; the model takes
    // the "executed" outcome (and the controller must not rely on either).
    let mut h = par_h();
    let pl = h.dev.latency().pl;
    let tm = h.dev.timings().clone();
    let f = match tm.param("tPAR_UNKNOWN").unwrap().max {
        ddr4::Value::Formula(f) => f,
        v => panic!("{v:?}"),
    };
    assert_eq!(tm.eval(f, h.dev.latency()).unwrap().nck, pl);
    h.tick_ex(
        Cmd::Act {
            bg: 2,
            ba: 2,
            row: 3,
        },
        Ex::default(),
    );
    bad_act(&mut h);
    h.des_x(2);
    assert_ne!(
        h.dev.bank_state(2, 2),
        ddr4::BankState::Idle,
        "the command before the error executed"
    );
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
}
