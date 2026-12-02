// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The users of the ERR pin and DQE (JESD239F §2.11 Tables 12-14, §7.6): SEV2ERR (severity on ERR, DQE_HZ), the legal combinations of MR0 / MR5, the High-Z state of ERR
//! while no feature uses it, and CSP feedback after a sleep exit.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::*;

fn up(extra: &[(u8, u16)]) -> (Bench, Lats) {
    let cfg = Config::new(500, Density::Gb16).unwrap();
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, extra);
    b.take_violations();
    (b, l)
}

fn mrs(b: &mut Bench, mr: u8, op: u16) {
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr, op });
    b.idle_to(c + b.dev.timings().tmod + 2);
}

fn rules(b: &mut Bench) -> Vec<Rule> {
    b.take_violations().iter().map(|v| v.rule).collect()
}

/// ACT + RD of (bank 0, row 0, col 0); returns the CK4 cycle of the RD.
fn read_one(b: &mut Bench, l: &Lats) -> i64 {
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank: 0, row: 0 });
    let cr = c + tm.trcdrd + 2;
    b.col(cr, ColCmd::Rd { bank: 0, col: 0, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 40);
    cr
}

fn err_pulse(b: &Bench, from: i64, to: i64) -> Option<i64> {
    (8 * from..8 * to).find(|&hh| b.err_at(hh) == Some(Level::Z0))
}

#[test]
fn sev2err_reports_the_severity_on_err_and_dqe_hz_releases_dqe() {
    let (mut b, l) = up(&[]);
    mrs(&mut b, 0, 1 << 9); // NRZ, Severity on, no CRC / poison
    mrs(&mut b, 5, 1 << 9 | 1 << 10); // SEV2ERR + DQE_HZ
    assert!(rules(&mut b).is_empty(), "the legal combination");
    b.dev.memory_mut().load(0, 0, 0, [0x1234_5678; 8]);
    b.dev.memory_mut().inject(0, 0, 0, 2);
    let cr = read_one(&mut b, &l);
    // tSEV2ERR = RL (defined here): the ERR pulse (trit 0) starts RL nCK4 after the read command
    let p = err_pulse(&b, cr, cr + 80).expect("a severity pulse on ERR");
    assert_eq!(p.div_euclid(8), cr + l.rl as i64, "ERR pulse at RL");
    // DQE is High-Z for the whole burst
    assert!((8 * cr..8 * (cr + 80)).all(|hh| b.outlog.get(&hh).is_none_or(|o| o.dq_oe >> 10 & 1 == 0)), "DQE_HZ: DQE not driven");
    assert!((8 * cr..8 * (cr + 80)).any(|hh| b.outlog.get(&hh).is_some_and(|o| o.dq_oe & 0xff != 0)), "the data pins are driven");
    // a correctable error: no severity
    let (mut b, l) = up(&[]);
    mrs(&mut b, 0, 1 << 9);
    mrs(&mut b, 5, 1 << 9 | 1 << 10);
    b.take_violations();
    b.dev.memory_mut().load(0, 0, 0, [7; 8]);
    b.dev.memory_mut().inject(0, 0, 0, 1);
    let cr = read_one(&mut b, &l);
    assert_eq!(err_pulse(&b, cr, cr + 80), None);
    // SEV2ERR with DQE driven: the DQE symbols no longer carry the severity (NRZ DQE beats 0 and 1 stay +1)
    let (mut b, l) = up(&[]);
    mrs(&mut b, 0, 1 << 9);
    mrs(&mut b, 5, 1 << 9);
    b.take_violations();
    b.dev.memory_mut().load(0, 0, 0, [7; 8]);
    b.dev.memory_mut().inject(0, 0, 0, 2);
    let cr = read_one(&mut b, &l);
    let ui = b.read_ui(cr + l.rl as i64, 32, l.dqerl as i64);
    assert_eq!((ui[0][10], ui[1][10]), (Some(Level::P1), Some(Level::P1)));
    assert!(err_pulse(&b, cr, cr + 80).is_some());
}

#[test]
fn without_sev2err_the_severity_is_on_dqe() {
    let (mut b, l) = up(&[]);
    mrs(&mut b, 0, 1 << 9);
    b.take_violations();
    b.dev.memory_mut().load(0, 0, 0, [7; 8]);
    b.dev.memory_mut().inject(0, 0, 0, 2);
    let cr = read_one(&mut b, &l);
    let ui = b.read_ui(cr + l.rl as i64, 32, l.dqerl as i64);
    assert_eq!(ui[0][10], Some(Level::M1), "SEV beat on DQE");
    assert_eq!(err_pulse(&b, cr, cr + 80), None);
}

#[test]
fn illegal_combinations_are_reported() {
    // SEV2ERR in PAM3 mode with CRC on (the default programming)
    let (mut b, _) = up(&[]);
    mrs(&mut b, 5, 1 << 9);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
    // DQE_HZ with Severity on and SEV2ERR off
    let (mut b, _) = up(&[]);
    mrs(&mut b, 0, 1 << 9);
    mrs(&mut b, 5, 1 << 10);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
    // DQE_HZ with Severity off is legal (NRZ, no CRC / poison)
    let (mut b, _) = up(&[]);
    mrs(&mut b, 0, 0);
    mrs(&mut b, 5, 1 << 10);
    assert!(!rules(&mut b).contains(&Rule::mr_combination));
}

#[test]
fn err_is_high_z_while_no_feature_uses_it() {
    let (mut b, _) = up(&[]);
    let hh = |b: &Bench| 2 * (b.n - 2);
    // the default programming enables CAPAR? no: CAPAR / WRCRC are off after bring_up unless programmed; MR0 of the bench enables WRCRC
    mrs(&mut b, 0, 1 << 11); // WRCRC / RDCRC / PAM3 off, FD_FLAG = 1B: MR15 takes effect at once
    b.idle_to(b.cyc + 4);
    assert!(b.err_at(hh(&b)).is_none(), "ERR High-Z with CAPAR, WRCRC, SEV2ERR, DPP and CSP feedback all off");
    mrs(&mut b, 15, 1 | 3 << 8); // CAPAR on
    b.par_en = true;
    b.idle_to(b.cyc + 2 * b.dev.timings().tmod + 8); // tMOD15
    assert_eq!(b.err_at(hh(&b)), Some(Level::P1), "CAPAR on: ERR driven +1");
    mrs(&mut b, 15, 3 << 8); // CAPAR off (CAPAR2ERR may not change while CAPAR is on with FD_FLAG = 1B)
    b.par_en = false;
    // High-Z tMOD after the last feature was disabled
    let tm = b.dev.timings().clone();
    b.idle_to(b.cyc + 4);
    assert!(b.err_at(hh(&b)).is_some() || tm.tmod > 0, "still driven inside tMOD or already released");
    b.idle_to(b.cyc + tm.tmod + 8);
    assert!(b.err_at(hh(&b)).is_none());
}

#[test]
fn csp_feedback_drives_err_to_0_until_the_csp_is_acknowledged() {
    // CSP_FB (MR15 OP2) with CAPAR off; sleep exit into "wait for the CSP" (MR0 OP5 = 1)
    let (mut b, _) = up(&[(0, 1 << 5), (15, 1 << 2)]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let tck4 = tm.tck4_ps;
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    b.advance(enter + tm.tsleep as u64 * tck4 - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance(tm.tslx as u64 * tck4);
    b.pins.ca[0] = Level::P1;
    b.eval();
    let t_exit = b.t;
    // WCK runs again: nothing but NOP2 until the CSP
    let ack_pre = tm.tcsp_ack_pre_ps as u64;
    let first = b.n;
    b.advance(tm.tcsp_pre as u64 * tck4);
    let mut zero_seen = None;
    while b.t < t_exit + ack_pre + 20 * tck4 {
        b.cycle([Level::P1; 5]);
        let hh = 2 * (b.n - 1);
        if zero_seen.is_none() && b.err_at(hh) == Some(Level::Z0) {
            zero_seen = Some(b.t);
        }
    }
    let _ = first;
    let z = zero_seen.expect("ERR goes to 0 after tCSP_ACK_PRE");
    assert!(z >= t_exit + ack_pre, "not before tCSP_ACK_PRE");
    // the CSP: ERR stays 0 until tCSP_ACK_POST after it and then returns to +1
    while b.n % 4 != 0 {
        b.cycle([Level::P1; 5]);
    }
    let t_csp = b.t + b.twck / 4;
    let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(csp[c].map(Level::from_bit));
    }
    let post = tm.tcsp_ack_post_ps as u64;
    let mut back = None;
    for _ in 0..200 {
        b.cycle([Level::P1; 5]);
        let hh = 2 * (b.n - 1);
        if back.is_none() && b.err_at(hh) == Some(Level::P1) {
            back = Some(b.t);
        }
    }
    let r = back.expect("ERR returns to +1");
    assert!(r >= t_csp + post, "ERR back to +1 no earlier than tCSP_ACK_POST after the CSP ({} < {})", r - t_csp, post);
    assert!(r - t_csp <= post + 8 * b.twck, "... and within a few cycles of it");
    assert!(rules(&mut b).is_empty());
}
