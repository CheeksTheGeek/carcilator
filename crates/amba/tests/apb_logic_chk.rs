// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the APB monitor (`amba::apb`): the transfer state machine over every pair of consecutive samples, the stability rules of each signal,
//! the configuration checks, the reset handling, `finish` and the statistics. Oracle: IHI0024 (APB) as cited in `docs/ref/apb/rules.md`.

#![allow(clippy::type_complexity)]

use amba::apb::*;

const X: ApbXf = ApbXf { sel: false, enable: false, ready: false, ctl: false, wdata: false, rdata: false, err: false };

fn m(psel: bool, penable: bool) -> ApbM {
    ApbM { psel, penable, ..Default::default() }
}

fn rdy(r: bool) -> ApbS {
    ApbS { pready: r, ..Default::default() }
}

fn smp(c: &mut Checker, mm: &ApbM, s: &ApbS) {
    c.sample(true, mm, s, &X);
}

fn rst(c: &mut Checker, n: usize) {
    for _ in 0..n {
        c.sample(false, &m(false, false), &rdy(true), &X);
    }
}

fn fresh(cfg: ApbCfg) -> Checker {
    let mut c = Checker::new(cfg);
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &rdy(true));
    c
}

fn count(c: &Checker, r: Rule) -> usize {
    c.violations.iter().filter(|v| v.rule == r).count()
}

fn names(c: &Checker) -> Vec<String> {
    c.violations.iter().map(|v| v.to_string()).collect()
}

fn apb4() -> ApbCfg {
    ApbCfg::new(Version::Apb4, 4)
}

#[test]
fn a_fresh_monitor_numbers_samples_from_one_and_has_no_reset_behind_it() {
    // PSEL at the very first sample of a bus that was never reset is not "the first edge after reset"
    let mut c = Checker::new(apb4());
    smp(&mut c, &m(true, false), &rdy(true));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // the cycle of a report
    let mut c = Checker::new(apb4());
    smp(&mut c, &m(false, true), &rdy(true));
    smp(&mut c, &m(false, false), &rdy(true));
    smp(&mut c, &m(false, true), &rdy(true));
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(c.stats.samples, 3);
    // the watchdog counts from the first sample
    for timeout in [1u32, 3] {
        let mut k = apb4();
        k.timeout = timeout;
        let mut c = Checker::new(k);
        smp(&mut c, &m(true, false), &rdy(false));
        let mut first = None;
        for i in 1..=20u32 {
            smp(&mut c, &m(true, true), &rdy(false));
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(timeout + 1), "timeout {timeout}");
        assert_eq!(count(&c, Rule::Timeout), 1);
    }
    // finish on a fresh monitor
    let mut c = Checker::new(apb4());
    c.finish();
    assert!(c.violations.is_empty());
}

#[test]
fn configuration_is_checked_once_and_described() {
    let mut c = Checker::new(ApbCfg::new(Version::Apb4, 3));
    for _ in 0..4 {
        smp(&mut c, &m(false, false), &rdy(true));
    }
    assert_eq!(count(&c, Rule::DataWidth), 1);
    assert!(c.violations[0].msg.starts_with("data width is 24 bits"), "{}", c.violations[0].msg);
    for (bytes, bad) in [(1usize, false), (2, false), (4, false), (3, true), (8, true)] {
        let mut c = Checker::new(ApbCfg::new(Version::Apb4, bytes));
        smp(&mut c, &m(false, false), &rdy(true));
        assert_eq!(count(&c, Rule::DataWidth), usize::from(bad), "{bytes} bytes");
    }
    // APB5 properties on an older interface: each alone
    let mods: Vec<(&str, Box<dyn Fn(&mut ApbCfg)>)> = vec![
        ("wakeup", Box::new(|k| k.wakeup = true)),
        ("pnse", Box::new(|k| k.pnse = true)),
        ("user_req", Box::new(|k| k.user_req_bits = 1)),
        ("user_data", Box::new(|k| k.user_data_bits = 1)),
        ("user_resp", Box::new(|k| k.user_resp_bits = 1)),
        ("none", Box::new(|_| {})),
    ];
    for v in [Version::Apb3, Version::Apb4, Version::Apb5] {
        for (what, f) in &mods {
            let mut k = ApbCfg::new(v, 4);
            f(&mut k);
            let mut c = Checker::new(k);
            smp(&mut c, &m(false, false), &rdy(true));
            let want = v != Version::Apb5 && *what != "none";
            assert_eq!(count(&c, Rule::FeatureVersion), usize::from(want), "{v:?} {what}");
        }
    }
    // PNSE needs PPROT
    for (pnse, pprot, bad) in [(true, false, true), (true, true, false), (false, false, false)] {
        let mut k = ApbCfg::new(Version::Apb5, 4);
        k.pnse = pnse;
        k.pprot = pprot;
        let mut c = Checker::new(k);
        smp(&mut c, &m(false, false), &rdy(true));
        assert_eq!(count(&c, Rule::PnseNeedsPprot), usize::from(bad));
    }
}

#[test]
fn the_state_machine_over_every_pair_of_consecutive_samples() {
    for pp in [false, true] {
        for pe in [false, true] {
            for pr in [false, true] {
                for cp in [false, true] {
                    for ce in [false, true] {
                        for addr_change in [false, true] {
                            let mut c = fresh(apb4());
                            smp(&mut c, &ApbM { paddr: 0x10, ..m(pp, pe) }, &rdy(pr));
                            let before: Vec<usize> = [Rule::SetupNotOneCycle, Rule::AccessAbandoned, Rule::AccessNoSetup, Rule::PaddrChange, Rule::EnableWithoutSel].iter().map(|r| count(&c, *r)).collect();
                            smp(&mut c, &ApbM { paddr: if addr_change { 0x14 } else { 0x10 }, ..m(cp, ce) }, &rdy(true));
                            let d = |i: usize, r: Rule| count(&c, r) - before[i];
                            let (p_setup, p_access) = (pp && !pe, pp && pe);
                            let access = cp && ce;
                            let p_busy = p_setup || (p_access && !pr);
                            let what = format!("previous (psel {pp}, penable {pe}, pready {pr}) then (psel {cp}, penable {ce}), address change {addr_change}");
                            assert_eq!(d(0, Rule::SetupNotOneCycle), usize::from(p_setup && !access), "{what}");
                            assert_eq!(d(1, Rule::AccessAbandoned), usize::from(p_access && !pr && !access), "{what}");
                            assert_eq!(d(2, Rule::AccessNoSetup), usize::from(access && !p_busy), "{what}");
                            assert_eq!(d(3, Rule::PaddrChange), usize::from(p_busy && access && addr_change), "{what}");
                            assert_eq!(d(4, Rule::EnableWithoutSel), usize::from(ce && !cp), "{what}");
                            let b2b = (cp && !ce) && p_access && pr;
                            assert_eq!(c.stats.back_to_back, u64::from(b2b), "{what}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn every_signal_of_a_transfer_is_stable_from_setup_to_access() {
    let mut k = ApbCfg::new(Version::Apb5, 4);
    k.pnse = true;
    k.wakeup = true;
    k.user_req_bits = 4;
    k.user_data_bits = 4;
    let base = ApbM { pwrite: true, paddr: 0x10, pwdata: 5, pstrb: 0xf, pprot: 1, pnse: false, pauser: 1, pwuser: 1, pwakeup: true, ..m(true, false) };
    let ch: Vec<(&str, Rule, Box<dyn Fn(&mut ApbM)>)> = vec![
        ("paddr", Rule::PaddrChange, Box::new(|x| x.paddr = 0x14)),
        ("pwrite", Rule::PwriteChange, Box::new(|x| x.pwrite = false)),
        ("pwdata", Rule::PwdataChange, Box::new(|x| x.pwdata = 6)),
        ("pstrb", Rule::PstrbChange, Box::new(|x| x.pstrb = 0x7)),
        ("pprot", Rule::PprotChange, Box::new(|x| x.pprot = 2)),
        ("pnse", Rule::PprotChange, Box::new(|x| x.pnse = true)),
        ("pauser", Rule::PauserChange, Box::new(|x| x.pauser = 2)),
        ("pwuser", Rule::PwuserChange, Box::new(|x| x.pwuser = 2)),
    ];
    for (what, rule, f) in ch {
        let mut c = fresh(k.clone());
        smp(&mut c, &base, &rdy(false));
        let mut acc = ApbM { penable: true, ..base.clone() };
        f(&mut acc);
        smp(&mut c, &acc, &rdy(true));
        assert_eq!(count(&c, rule), 1, "{what}: {:?}", names(&c));
    }
    // PWDATA and PWUSER are only part of a write
    let rd = ApbM { pwrite: false, pstrb: 0, ..base.clone() };
    for f in [&(|x: &mut ApbM| x.pwdata = 9) as &dyn Fn(&mut ApbM), &|x| x.pwuser = 9] {
        let mut c = fresh(k.clone());
        smp(&mut c, &rd, &rdy(false));
        let mut acc = ApbM { penable: true, ..rd.clone() };
        f(&mut acc);
        smp(&mut c, &acc, &rdy(true));
        assert_eq!(count(&c, Rule::PwdataChange) + count(&c, Rule::PwuserChange), 0, "{:?}", names(&c));
    }
    // signals the interface does not have are not compared
    let mut c = fresh(ApbCfg::new(Version::Apb3, 4));
    smp(&mut c, &base, &rdy(false));
    smp(&mut c, &ApbM { penable: true, pstrb: 1, pprot: 3, pauser: 3, pwuser: 3, ..base.clone() }, &rdy(true));
    assert_eq!(count(&c, Rule::PstrbChange) + count(&c, Rule::PprotChange) + count(&c, Rule::PauserChange) + count(&c, Rule::PwuserChange), 0, "{:?}", names(&c));
    let mut c = fresh(apb4());
    smp(&mut c, &base, &rdy(false));
    smp(&mut c, &ApbM { penable: true, pauser: 3, pwuser: 3, pnse: true, ..base.clone() }, &rdy(true));
    assert_eq!(count(&c, Rule::PauserChange) + count(&c, Rule::PwuserChange) + count(&c, Rule::PprotChange), 0, "no user signals, no PNSE: {:?}", names(&c));
    // PWAKEUP stays HIGH until the transfer completes
    let wk = |ready_prev: bool, access_prev: bool, wake_now: bool| {
        let mut c = fresh(k.clone());
        let p = ApbM { pwakeup: true, penable: access_prev, ..m(true, false) };
        smp(&mut c, &p, &rdy(ready_prev));
        smp(&mut c, &ApbM { pwakeup: wake_now, penable: true, ..m(true, true) }, &rdy(true));
        count(&c, Rule::WakeupDropped)
    };
    assert_eq!(wk(false, false, false), 1, "dropped in the setup cycle");
    assert_eq!(wk(false, false, true), 0);
    assert_eq!(wk(false, true, false), 1, "dropped while PREADY was LOW");
    assert_eq!(wk(true, true, false), 0, "dropped after the transfer completed");
    let mut c = fresh(k.clone());
    smp(&mut c, &ApbM { pwakeup: true, ..m(false, false) }, &rdy(true));
    smp(&mut c, &m(false, false), &rdy(true));
    assert_eq!(count(&c, Rule::WakeupDropped), 0, "PSEL was low");
    let mut c = fresh(apb4());
    smp(&mut c, &ApbM { pwakeup: true, ..m(true, false) }, &rdy(false));
    smp(&mut c, &m(true, true), &rdy(true));
    assert_eq!(count(&c, Rule::WakeupDropped), 0, "no PWAKEUP on this interface");
}

#[test]
fn reset_clears_the_previous_sample_the_stall_count_and_arms_the_first_edge_check() {
    // a SETUP cycle before the reset is not followed by an ACCESS cycle after it
    let mut c = fresh(apb4());
    smp(&mut c, &m(true, false), &rdy(true));
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &rdy(true));
    assert_eq!(count(&c, Rule::SetupNotOneCycle), 0, "{:?}", names(&c));
    // each reset period has a first edge that must show PSEL / PENABLE LOW
    let mut c = fresh(apb4());
    rst(&mut c, 2);
    smp(&mut c, &m(true, false), &rdy(true));
    assert_eq!(count(&c, Rule::ResetNotIdle), 1, "{:?}", names(&c));
    // PSEL / PENABLE during the reset itself
    for (psel, penable) in [(true, false), (false, true), (true, true), (false, false)] {
        let mut c = Checker::new(apb4());
        c.sample(false, &m(psel, penable), &rdy(true), &X);
        assert_eq!(count(&c, Rule::ResetNotIdle), usize::from(psel || penable));
    }
    // the stall count restarts
    for timeout in [1u32, 3] {
        let mut k = apb4();
        k.timeout = timeout;
        let mut c = fresh(k);
        smp(&mut c, &m(true, false), &rdy(false));
        for _ in 0..timeout {
            smp(&mut c, &m(true, true), &rdy(false));
        }
        rst(&mut c, 2);
        smp(&mut c, &m(false, false), &rdy(true));
        smp(&mut c, &m(true, false), &rdy(false));
        smp(&mut c, &m(true, true), &rdy(false));
        assert_eq!(count(&c, Rule::Timeout), 0, "timeout {timeout}: {:?}", names(&c));
    }
    // after the reset the stall count starts from zero even without an idle sample in between
    let mut k = apb4();
    k.timeout = 3;
    let mut c = fresh(k);
    smp(&mut c, &m(true, false), &rdy(false));
    for _ in 0..3 {
        smp(&mut c, &m(true, true), &rdy(false));
    }
    rst(&mut c, 2);
    for _ in 0..3 {
        smp(&mut c, &m(true, true), &rdy(false));
    }
    assert_eq!(count(&c, Rule::Timeout), 0, "{:?}", names(&c));
}

#[test]
fn finish_reports_a_transfer_in_progress() {
    for psel in [false, true] {
        for penable in [false, true] {
            for pready in [false, true] {
                let mut c = fresh(apb4());
                smp(&mut c, &m(psel, penable), &rdy(pready));
                c.finish();
                let want = (psel && !penable) || (psel && penable && !pready);
                assert_eq!(count(&c, Rule::OutstandingAtEnd), usize::from(want), "psel {psel} penable {penable} pready {pready}");
            }
        }
    }
    // an interface without PREADY is always ready
    let mut c = fresh(ApbCfg::new(Version::Apb2, 4));
    smp(&mut c, &m(true, false), &rdy(false));
    smp(&mut c, &m(true, true), &rdy(false));
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0);
}

#[test]
fn statistics_are_exact() {
    let mut c = fresh(apb4());
    // a write with two wait states, a read, an erroring read, back to back
    smp(&mut c, &ApbM { pwrite: true, ..m(true, false) }, &rdy(true));
    smp(&mut c, &ApbM { pwrite: true, ..m(true, true) }, &rdy(false));
    smp(&mut c, &ApbM { pwrite: true, ..m(true, true) }, &rdy(false));
    smp(&mut c, &ApbM { pwrite: true, ..m(true, true) }, &rdy(true));
    assert_eq!((c.stats.writes, c.stats.reads, c.stats.wait_cycles, c.stats.back_to_back), (1, 0, 2, 0));
    smp(&mut c, &m(true, false), &rdy(true));
    assert_eq!(c.stats.back_to_back, 1);
    smp(&mut c, &m(true, true), &rdy(true));
    assert_eq!((c.stats.writes, c.stats.reads, c.stats.errors), (1, 1, 0));
    smp(&mut c, &m(true, false), &rdy(true));
    smp(&mut c, &m(true, true), &ApbS { pready: true, pslverr: true, ..Default::default() });
    assert_eq!((c.stats.writes, c.stats.reads, c.stats.errors, c.stats.back_to_back), (1, 2, 1, 2));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // PSLVERR on an interface without it is not an error
    let mut c = fresh(ApbCfg::new(Version::Apb2, 4));
    smp(&mut c, &m(true, false), &rdy(true));
    smp(&mut c, &m(true, true), &ApbS { pready: true, pslverr: true, ..Default::default() });
    assert_eq!((c.stats.reads, c.stats.errors), (1, 0));
    // an ACCESS cycle with PREADY LOW is a wait cycle only inside an ACCESS cycle
    let mut c = fresh(apb4());
    smp(&mut c, &m(true, false), &rdy(false));
    assert_eq!(c.stats.wait_cycles, 0);
}

#[test]
fn feature_checks_count_user_bits_of_every_kind_together_and_alone() {
    for (req, data, resp) in [(1u32, 1u32, 0u32), (1, 0, 1), (0, 1, 1), (1, 1, 1), (2, 0, 0), (0, 0, 3)] {
        let mut k = apb4();
        k.user_req_bits = req;
        k.user_data_bits = data;
        k.user_resp_bits = resp;
        let mut c = Checker::new(k);
        smp(&mut c, &m(false, false), &rdy(true));
        assert_eq!(count(&c, Rule::FeatureVersion), 1, "user bits {req} {data} {resp}");
    }
}

#[test]
fn one_bit_user_signals_are_signals() {
    let mut k = ApbCfg::new(Version::Apb5, 4);
    k.user_req_bits = 1;
    k.user_data_bits = 1;
    let base = ApbM { pwrite: true, pauser: 0, pwuser: 0, pprot: 0, pstrb: 0xf, ..m(true, false) };
    let mut c = fresh(k.clone());
    smp(&mut c, &base, &rdy(false));
    smp(&mut c, &ApbM { penable: true, pauser: 1, ..base.clone() }, &rdy(true));
    assert_eq!(count(&c, Rule::PauserChange), 1);
    let mut c = fresh(k);
    smp(&mut c, &base, &rdy(false));
    smp(&mut c, &ApbM { penable: true, pwuser: 1, ..base.clone() }, &rdy(true));
    assert_eq!(count(&c, Rule::PwuserChange), 1);
}

#[test]
fn a_stall_ends_with_any_cycle_that_is_not_an_access_wait() {
    let mut k = apb4();
    k.timeout = 3;
    let mut c = fresh(k.clone());
    smp(&mut c, &m(true, false), &rdy(true));
    smp(&mut c, &m(true, true), &rdy(false));
    smp(&mut c, &m(true, true), &rdy(false));
    smp(&mut c, &m(true, true), &rdy(true));
    smp(&mut c, &m(true, false), &rdy(true));
    smp(&mut c, &m(true, true), &rdy(false));
    smp(&mut c, &m(true, true), &rdy(false));
    smp(&mut c, &m(true, true), &rdy(false));
    assert_eq!(count(&c, Rule::Timeout), 0, "{:?}", names(&c));
    // a fresh monitor whose very first sample is an ACCESS wait cycle has counted one stall, not two
    let mut k1 = apb4();
    k1.timeout = 1;
    let mut c = Checker::new(k1);
    smp(&mut c, &m(true, true), &rdy(false));
    assert_eq!(count(&c, Rule::Timeout), 0);
    smp(&mut c, &m(true, true), &rdy(false));
    assert_eq!(count(&c, Rule::Timeout), 1);
}
