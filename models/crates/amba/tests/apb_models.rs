// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! APB Requester + Completer + checker back to back: every version, widths, wait states, errors, noise, wake-up gating; plus
//! defects the scoreboard or the checker must catch.

use amba::apb::*;

fn run(cfg: ApbCfg, seed: u64, f: impl FnOnce(&mut ReqCfg, &mut CmpCfg)) -> (Pair, Report) {
    let mut r = ReqCfg::new(cfg.clone());
    r.seed = seed;
    r.n_ops = 400;
    let mut c = CmpCfg::new(cfg);
    c.seed = seed + 1;
    f(&mut r, &mut c);
    let mut p = Pair::new(r, c);
    let rep = p.run(3, 200_000);
    (p, rep)
}

fn clean(p: &Pair, r: &Report) {
    assert!(r.clean(), "{:?} {:?} mem {:?} finished {}", r.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>(), r.scoreboard.iter().take(3).collect::<Vec<_>>(), r.memory_mismatch, r.finished);
    assert!(p.req.stats.writes > 50 && p.req.stats.reads > 50);
}

#[test]
fn all_versions_and_widths_are_clean() {
    for v in [Version::Apb2, Version::Apb3, Version::Apb4, Version::Apb5] {
        for bytes in [1usize, 2, 4] {
            let (p, r) = run(ApbCfg::new(v, bytes), 7 + bytes as u64, |r, c| {
                if v >= Version::Apb3 {
                    c.waits = (0, 3);
                }
                r.addr_hi = 0x100;
            });
            clean(&p, &r);
            if v >= Version::Apb4 && bytes > 1 {
                assert!(p.req.stats.sparse_writes > 0, "{v:?} {bytes}: sparse writes not exercised");
            }
            if v >= Version::Apb3 {
                assert!(p.ck.stats.wait_cycles > 0, "wait states not exercised");
            }
            assert!(p.ck.stats.back_to_back > 0, "back-to-back transfers not exercised");
        }
    }
}

#[test]
fn errors_and_noise() {
    let (p, r) = run(ApbCfg::new(Version::Apb4, 4), 3, |r, c| {
        let w = ErrWin { lo: 0x40, hi: 0x80, read: true, write: true };
        r.err = vec![w.clone()];
        c.err = vec![w];
        c.noise = true;
        c.waits = (0, 2);
        c.err_rdata = 0xdead_beef;
    });
    clean(&p, &r);
    assert!(p.req.stats.errors > 5 && p.ck.stats.errors == p.req.stats.errors);
}

#[test]
fn read_only_error_window() {
    let (p, r) = run(ApbCfg::new(Version::Apb3, 4), 4, |r, c| {
        let w = ErrWin { lo: 0x0, hi: 0x100, read: false, write: true };
        r.err = vec![w.clone()];
        c.err = vec![w];
    });
    // writes in the window fail, so reads of it never see data: the memory comparison is skipped when errors are configured
    assert!(r.violations.is_empty() && r.scoreboard.is_empty() && r.finished, "{:?}", r.scoreboard);
    assert!(p.req.stats.errors > 0);
}

#[test]
fn apb5_wakeup_user_pnse() {
    let mut cfg = ApbCfg::new(Version::Apb5, 4);
    cfg.wakeup = true;
    cfg.pnse = true;
    cfg.user_req_bits = 12;
    cfg.user_data_bits = 16;
    cfg.user_resp_bits = 4;
    for wait_wake in [false, true] {
        let (p, r) = run(cfg.clone(), 9, |r, c| {
            r.wake_lead = 2;
            c.waits = (0, 2);
            c.wait_wakeup = wait_wake;
        });
        clean(&p, &r);
    }
    // no lead at all: PWAKEUP rises in the SETUP cycle itself and a gating Completer must still complete
    let (p, r) = run(cfg, 10, |r, c| {
        r.wake_lead = 0;
        c.wait_wakeup = true;
    });
    clean(&p, &r);
}

#[test]
fn completer_defect_is_caught_by_the_scoreboard() {
    let cfg = ApbCfg::new(Version::Apb4, 4);
    let mut r = ReqCfg::new(cfg.clone());
    r.n_ops = 200;
    r.addr_hi = 0x40;
    let c = CmpCfg::new(cfg);
    let mut p = Pair::new(r, c);
    // a Completer whose memory is corrupted behind the Requester's back
    p.cmp.mem.write_byte(0x10, 0x5a);
    let rep = p.run(2, 100_000);
    assert!(!rep.clean(), "corrupted memory went unnoticed");
    assert!(!rep.scoreboard.is_empty() || rep.memory_mismatch.is_some());
}

#[test]
fn requester_defect_is_caught_by_the_checker() {
    // a Requester that changes PWDATA in the ACCESS phase: wrap the models by hand
    let cfg = ApbCfg::new(Version::Apb4, 4);
    let mut r = Requester::new(ReqCfg::new(cfg.clone()));
    r.cfg.n_ops = 0;
    r.push(ApbOp { write: true, addr: 0x10, data: 0x1234, strb: 0xf, ..Default::default() });
    let mut c = Completer::new({
        let mut cc = CmpCfg::new(cfg.clone());
        cc.waits = (2, 2);
        cc
    });
    let mut ck = Checker::new(cfg);
    for cyc in 0..30 {
        let (mut m, s) = (r.sig.clone(), c.sig.clone());
        if m.psel && m.penable && cyc % 2 == 0 {
            m.pwdata ^= 0x100;
        }
        ck.sample(cyc >= 2, &m, &s, &ApbXf::default());
        r.clock(cyc >= 2, &s);
        c.clock(cyc >= 2, &m);
    }
    assert!(ck.fired(Rule::PwdataChange), "{:?}", ck.violations);
}

#[test]
fn deterministic_per_seed() {
    let a = run(ApbCfg::new(Version::Apb4, 4), 5, |_, c| c.waits = (0, 3)).1.cycles;
    let b = run(ApbCfg::new(Version::Apb4, 4), 5, |_, c| c.waits = (0, 3)).1.cycles;
    let d = run(ApbCfg::new(Version::Apb4, 4), 6, |_, c| c.waits = (0, 3)).1.cycles;
    assert_eq!(a, b);
    assert_ne!(a, d);
}
