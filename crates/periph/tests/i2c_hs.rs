// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! I2C Hs-mode (UM10204 5.3): the controller-code sequence S 0000 1XXX A Sr at F/S speed then Hs timing, back to F/S at the STOP,
//! checked by the dual checker, with the SCLH current source modelled as timing only.

use periph::i2c::checker::{Checker, Event, Rule};
use periph::i2c::{Bench, Cmd, Controller, ControllerCfg, Mode, RegBlock, Target, TargetCfg, Timing, Txn};
use periph::{MS, NS};

struct Rig {
    b: Bench,
    c: usize,
    ck: usize,
}

fn rig(cfg: ControllerCfg, hs: Mode, quantum: u64) -> Rig {
    let mut b = Bench::new();
    b.quantum = quantum;
    let fs = cfg.timing.mode;
    let c = b.add(Controller::new(cfg));
    b.add(Target::new(TargetCfg::seven(0x2A), RegBlock::new()));
    let ck = b.add(Checker::new_dual(Timing::for_mode(fs), Timing::for_mode(hs)));
    Rig { b, c, ck }
}

fn run(r: &mut Rig) {
    let c = r.c;
    r.b.run(200 * MS, |b| b.get::<Controller>(c).idle());
    assert!(r.b.get::<Controller>(c).idle(), "the controller did not finish");
}

fn script(r: &mut Rig) {
    let c = r.c;
    let ct = r.b.get::<Controller>(c);
    ct.push(Txn::hs_write(1, 0x2A, &[0x04, 0x11, 0x22]));
    ct.push(Txn::hs_write_read(2, 0x2A, &[0x04], 2));
    ct.push(Txn::write_read(0x2A, &[0x00], 1)); // back at F/S speed after the STOP
    ct.push(Txn::hs_read(0, 0x2A, 1));
}

#[test]
fn hs_sequence_runs_clean_and_returns_to_fs_at_the_stop() {
    for (hs, hz) in [(Mode::Hs100, 3_400_000), (Mode::Hs400, 1_700_000)] {
        let mut r = rig(ControllerCfg::fast().with_hs(hs, hz), hs, 0);
        script(&mut r);
        run(&mut r);
        let ck = r.b.get::<Checker>(r.ck);
        assert!(ck.violations.is_empty(), "{hs:?}: {:?}", ck.violations);
        assert!(!ck.hs_active(), "back to F/S at the last STOP");
        // into Hs at every controller code's repeated START, back at every STOP of an Hs transfer
        let sw: Vec<bool> = ck.hs_switches.iter().map(|s| s.1).collect();
        assert_eq!(sw, vec![true, false, true, false, true, false], "{hs:?}");
        let res = r.b.get::<Controller>(r.c).results.clone();
        assert_eq!(res[0].acks, vec![true; 4], "addr + pointer + 2 data bytes; the code's NACK is not an ack");
        assert!(!res[0].hs_code_acked && res[0].hs_switch_at.is_some());
        assert_eq!(res[1].data, vec![0x11, 0x22]);
        assert!(res[2].hs_switch_at.is_none(), "an ordinary transfer does not enter Hs");
        assert_eq!(res[2].data, vec![RegBlock::ID]);
        assert_eq!(res[3].data, vec![2], "the read pointer is where the last transfer left it: reg 1, the count of accepted data writes");
        assert!(!r.b.get::<Controller>(r.c).hs_active());
        assert!(!r.b.get::<Controller>(r.c).current_source());
    }
}

#[test]
fn decoded_events_show_code_nack_sr_and_the_stop() {
    let mut r = rig(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000), Mode::Hs100, 0);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::hs_write_read(3, 0x2A, &[0x02], 1));
    run(&mut r);
    let ev = r.b.get::<Checker>(r.ck).events.clone();
    let b = |value, ack| Event::Byte { value, ack };
    assert_eq!(
        ev,
        vec![Event::Start, b(0x0B, false), Event::Repeated, b(0x54, true), b(0x02, true), Event::Repeated, b(0x55, true), b(0x00, false), Event::Stop]
    );
}

/// The current source (timing only): enabled at tH, disabled after the repeated START, enabled when SCL is seen HIGH, disabled
/// after each acknowledge bit, disabled for good at the STOP.
#[test]
fn current_source_flag_follows_the_spec_instants() {
    let mut r = rig(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000), Mode::Hs100, 0);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::hs_write(1, 0x2A, &[0x04]));
    run(&mut r);
    let ct = r.b.get::<Controller>(c);
    let th = ct.results[0].hs_switch_at.expect("tH");
    assert_eq!(ct.cs_log.first(), Some(&(th, true)), "enabled at tH");
    assert_eq!(ct.cs_log.get(1).map(|e| e.1), Some(false), "disabled after the Sr");
    assert_eq!(ct.cs_log.last().map(|e| e.1), Some(false), "disabled at the STOP");
    assert!(ct.cs_log.windows(2).all(|w| w[0].1 != w[1].1), "the log holds changes only");
    let ons = ct.cs_log.iter().filter(|e| e.1).count();
    assert!(ons >= 4, "tH, then after the Sr and after each acknowledge, then for the STOP: {:?}", ct.cs_log);
}

#[test]
fn hs_scl_has_a_one_to_two_high_low_ratio() {
    let mut r = rig(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000), Mode::Hs100, 0);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::hs_write(1, 0x2A, &[0x04, 1, 2, 3]));
    run(&mut r);
    let th = r.b.get::<Controller>(r.c).results[0].hs_switch_at.expect("tH");
    let mut scl: Vec<(u64, bool)> = Vec::new();
    for e in r.b.trace.iter().filter(|e| e.0 > th + 400 * NS) {
        if scl.last().is_none_or(|l| l.1 != e.1) {
            scl.push((e.0, e.1));
        }
    }
    let mut highs = Vec::new();
    let mut lows = Vec::new();
    for w in scl.windows(2) {
        if w[0].1 && !w[1].1 {
            highs.push(w[1].0 - w[0].0);
        }
        if !w[0].1 && w[1].1 {
            lows.push(w[1].0 - w[0].0);
        }
    }
    assert!(highs.len() >= 8 && lows.len() >= 8);
    for h in &highs[..8] {
        assert!((90 * NS..110 * NS).contains(h), "HIGH {h} ps (a third of the 294 ns period)");
    }
    for l in &lows[..8] {
        assert!((180 * NS..210 * NS).contains(l), "LOW {l} ps");
    }
}

/// A device that acknowledges the controller code breaks 5.3.2: the checker reports I2C-P4, the controller does not enter Hs-mode.
#[test]
fn acknowledged_controller_code_is_reported_and_hs_is_not_entered() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000)));
    b.add(Target::new(TargetCfg::seven(0x04), RegBlock::new())); // address 0000 100: it acknowledges 0x08
    let ck = b.add(Checker::new_dual(Timing::for_mode(Mode::Fast), Timing::for_mode(Mode::Hs100)));
    b.get::<Controller>(c).push(Txn::hs_write(0, 0x2A, &[1]));
    b.run(50 * MS, |b| b.get::<Controller>(c).idle());
    let res = b.get::<Controller>(c).results[0].clone();
    assert!(res.hs_code_acked && res.hs_switch_at.is_none());
    let v: Vec<Rule> = b.get::<Checker>(ck).violations.iter().map(|v| v.rule).collect();
    assert_eq!(v, vec![Rule::HsCodeAcked]);
    assert!(b.get::<Checker>(ck).hs_switches.is_empty());
}

/// A controller that stays in Hs timing after the STOP is caught by the F/S rules (UM10204 5.3.3: the devices are back in F/S-mode
/// at tFS).
#[test]
fn staying_in_hs_after_the_stop_violates_the_fs_timing() {
    let mut cfg = ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000);
    cfg.hs_sticky = true;
    let mut r = rig(cfg, Mode::Hs100, 0);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::hs_write(1, 0x2A, &[0x04, 7]));
    r.b.get::<Controller>(c).push(Txn::write(0x2A, &[0x04, 8]));
    run(&mut r);
    let v: Vec<Rule> = r.b.get::<Checker>(r.ck).violations.iter().map(|v| v.rule).collect();
    assert!(v.contains(&Rule::Tlow), "{v:?}");
}

/// A second controller code after the Sr, and a controller that ignores the 1:2 ratio, are the two new rules.
#[test]
fn second_controller_code_and_bad_ratio_are_caught() {
    let mut r = rig(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000), Mode::Hs100, 0);
    let c = r.c;
    let mut t = Txn::hs_write(1, 0x2A, &[0x04]);
    // S code A Sr code2 A Sr addr ...: a second code in Hs-mode
    t.cmds.splice(3..3, [Cmd::HsCode(0x0A), Cmd::Start]);
    r.b.get::<Controller>(c).push(t);
    run(&mut r);
    let v: Vec<Rule> = r.b.get::<Checker>(r.ck).violations.iter().map(|v| v.rule).collect();
    assert_eq!(v, vec![Rule::HsCodeInHs]);

    let mut cfg = ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000);
    if let Some(h) = cfg.hs.as_mut() {
        h.scl_high = h.scl_low;
    }
    let mut r = rig(cfg, Mode::Hs100, 0);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::hs_write(1, 0x2A, &[0x04, 1]));
    run(&mut r);
    let v: Vec<Rule> = r.b.get::<Checker>(r.ck).violations.iter().map(|v| v.rule).collect();
    assert!(!v.is_empty() && v.iter().all(|x| *x == Rule::HsRatio), "{v:?}");
}

/// The same scenario at coarser evaluation granularity: equal results, checker clean.
#[test]
fn hs_cadence_independence() {
    let mut base = None;
    for q in [0u64, 1_000, 5_000, 10_000] {
        let mut r = rig(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000), Mode::Hs100, q);
        script(&mut r);
        run(&mut r);
        let ck = r.b.get::<Checker>(r.ck);
        assert!(ck.violations.is_empty(), "quantum {q}: {:?}", ck.violations);
        let res: Vec<_> = r.b.get::<Controller>(r.c).results.iter().map(|x| (x.acks.clone(), x.data.clone())).collect();
        match &base {
            None => base = Some(res),
            Some(b) => assert_eq!(b, &res, "quantum {q}"),
        }
    }
}

/// Two Hs-mode controllers on one bus (UM10204 5.3, 3.1.8, 3.1.9, 5.3.1): both start at the same time at F/S speed; their controller codes differ, so
/// the bus arbitrates inside the code (the loser drops out when it sends a 1 and sees a 0 and retries after the STOP), and the clocks of the two are
/// synchronised by the wired-AND SCL while the code is sent (here the two F/S clocks have different periods). Only the winner enters Hs-mode; the
/// loser's transfer follows, with its own controller code, once the bus is free. The dual checker stays clean throughout, and both transfers reach
/// the target.
#[test]
fn two_hs_controllers_arbitrate_in_the_controller_code_and_the_loser_retries() {
    for (code_a, code_b, slow_b) in [(1u8, 2u8, false), (2, 1, false), (1, 2, true), (5, 3, true)] {
        let mut b = Bench::new();
        let a = b.add(Controller::new(ControllerCfg::fast().with_hs(Mode::Hs100, 3_400_000)));
        let mut cb = if slow_b { ControllerCfg::new(Mode::Fast, 250_000) } else { ControllerCfg::fast() };
        cb = cb.with_hs(Mode::Hs100, 3_400_000);
        let bb = b.add(Controller::new(cb));
        let t = b.add(Target::new(TargetCfg::seven(0x2A), RegBlock::new()));
        let ck = b.add(Checker::new_dual(Timing::for_mode(Mode::Fast), Timing::for_mode(Mode::Hs100)));
        b.get::<Controller>(a).push(Txn::hs_write(code_a, 0x2A, &[0x04, 0x11, 0x12]));
        b.get::<Controller>(bb).push(Txn::hs_write(code_b, 0x2A, &[0x04, 0x21, 0x22]));
        b.run(500 * MS, |b| b.get::<Controller>(a).idle() && b.get::<Controller>(bb).idle());
        assert!(b.get::<Controller>(a).idle() && b.get::<Controller>(bb).idle(), "{code_a} {code_b}: a controller did not finish");
        let (ra, rb) = (b.get::<Controller>(a).results[0].clone(), b.get::<Controller>(bb).results[0].clone());
        // each transfer finished in Hs-mode (after the retry for the loser), all of its bytes acknowledged
        for (n, r) in [("a", &ra), ("b", &rb)] {
            assert!(!r.hs_code_acked && r.hs_switch_at.is_some(), "{code_a} {code_b} {n}: no Hs switch");
            assert_eq!(r.acks, vec![true; 4], "{code_a} {code_b} {n}: address, pointer and two data bytes acknowledged");
        }
        assert_eq!(ra.arb_lost + rb.arb_lost, 1, "{code_a} {code_b}: exactly one controller loses the arbitration inside the code");
        // the lower code (0 bits before the other's 1) wins: it never retries
        let (win, lose) = if code_a < code_b { (&ra, &rb) } else { (&rb, &ra) };
        assert_eq!((win.arb_lost, lose.arb_lost), (0, 1), "{code_a} {code_b}: the lower controller code wins");
        assert_eq!(b.get::<Target<RegBlock>>(t).beh.regs[1], 4, "four data bytes reached the target");
        let ckr = b.get::<Checker>(ck);
        assert!(ckr.violations.is_empty(), "{code_a} {code_b}: {:?}", ckr.violations);
        // two entries into Hs-mode and two returns to F/S, in alternation
        let sw: Vec<bool> = ckr.hs_switches.iter().map(|s| s.1).collect();
        assert_eq!(sw, vec![true, false, true, false], "{code_a} {code_b}");
    }
}
