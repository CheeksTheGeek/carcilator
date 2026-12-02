// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 LS / FS L0 signalling (eUSB2 1.2 3.3.3, 4.2.3): a negative per rule (`L0Rule` is matched exhaustively), ps-exact limits of the digital
//! ping, the glitch width and the EOP window, the scenarios against the Rust twin of the RTL and its defects.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::eusb2_l0::*;
use usb::eusb2_l0_bench::{L0_TICK_PS, tt};

const UI: Ps = 83_333;
/// Three FS UI (250 000 ps exactly: the window of the receiver).
const U3: Ps = 250_000;

fn ids(c: &L0Checker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &L0Checker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

/// The pin events of two lines given by their edges `(t, level)` (both start low).
fn pins(eop: &[(Ps, bool)], data: &[(Ps, bool)], ls: bool) -> Vec<L0Ev> {
    let mut times: Vec<Ps> = eop.iter().chain(data.iter()).map(|e| e.0).collect();
    times.sort_unstable();
    times.dedup();
    let level = |v: &[(Ps, bool)], t: Ps| v.iter().rfind(|e| e.0 <= t).is_some_and(|e| e.1);
    times
        .into_iter()
        .map(|t| {
            let (e, d) = (level(eop, t), level(data, t));
            if ls { L0Ev::Pin { t, dp: d, dm: e } } else { L0Ev::Pin { t, dp: e, dm: d } }
        })
        .collect()
}

/// A native host packet that ends with an EOP of phases `ph` at 0 (E = 0, t0 = ph, t1 = 2 ph, t2 = 3 ph) and the ping `(start, end)`.
fn ping_run(cfg: L0Cfg, ph: Ps, ping: Option<(Ps, Ps)>, device: bool, declare: bool, second_packet: bool) -> L0Checker {
    let eop = [(0, true), (ph, false), (2 * ph, true), (3 * ph, false)];
    let mut data = Vec::new();
    if let Some((s, e)) = ping {
        data.push((s, true));
        data.push((e, false));
    }
    let mut c = L0Checker::new(cfg);
    c.ev(&L0Ev::Device { t: 0, present: device });
    c.ev(&L0Ev::Tx { t: 0, host: true });
    let mut ev = pins(&eop, &data, cfg.ls);
    // the pulses are shifted by a long gap so that nothing precedes them
    for e in ev.drain(..) {
        c.ev(&e);
    }
    if declare {
        c.ev(&L0Ev::Declared { t: 3 * ph + 6 * UI });
    }
    if second_packet {
        c.ev(&L0Ev::Tx { t: 3 * ph + 8 * UI, host: true });
    }
    c.finish(3 * ph + 20 * UI);
    c
}

fn fs() -> L0Cfg {
    L0Cfg::fs_native()
}

fn scenario(rule: L0Rule) -> (L0Checker, L0Checker) {
    use L0Rule::*;
    let t1 = 2 * UI;
    match rule {
        PingStart => (ping_run(fs(), UI, Some((t1 - T_DPING_SU, 2 * UI + 10_000)), true, false, false), ping_run(fs(), UI, Some((t1 - T_DPING_SU + 1, 2 * UI + 10_000)), true, false, false)),
        PingEnd => (ping_run(fs(), UI, Some((UI + 5_000, 2 * UI + 1)), true, false, false), ping_run(fs(), UI, Some((UI + 5_000, 2 * UI)), true, false, false)),
        PingPresent => (ping_run(fs(), UI, Some((UI + 5_000, 2 * UI + 10_000)), true, false, false), ping_run(fs(), UI, None, true, false, false)),
        DisconnectDeclare => (ping_run(fs(), UI, None, false, true, true), ping_run(fs(), UI, None, false, false, true)),
        EopPulse => {
            let mk = |w: Ps| {
                let mut c = L0Checker::new(L0Cfg { native: false, ..fs() });
                for e in pins(&[(0, true), (w, false)], &[], false) {
                    c.ev(&e);
                }
                c.finish(10 * UI);
                c
            };
            (mk(UI), mk(UI / 2))
        }
        EopFilter => (rx_run(T_FST + 1, T_FST + 1 + 6_000, UI), rx_run(T_FST, T_FST, UI)),
        EopDeclare => (rx_run(U3, U3, 2 * UI), rx_run(U3 + 1, U3 + 1, 2 * UI)),
    }
}

/// A receiver: an EOP-line pulse of `width` from 0, an EOP declared `decl` after its start (None: never: `decl` > 4 UI is read as none).
fn rx_run(decl: Ps, _unused: Ps, width: Ps) -> L0Checker {
    let mut c = L0Checker::new(L0Cfg { native: false, receiver: true, ..fs() });
    for e in pins(&[(0, true), (width, false)], &[], false) {
        match e {
            L0Ev::Pin { t, .. } if t >= decl => {
                c.ev(&L0Ev::EopDeclared { t: decl });
                c.ev(&e);
            }
            _ => c.ev(&e),
        }
    }
    if width < decl {
        c.ev(&L0Ev::EopDeclared { t: decl });
    }
    c.finish(10 * UI);
    c
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in L0Rule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in L0Rule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}: {}", r.id(), fmt(&bad));
    }
}

#[test]
fn the_ping_window_is_exact_to_the_ps() {
    let t0 = UI;
    let t1 = 2 * UI;
    let t2 = 3 * UI;
    let run = |s: Ps, e: Ps| ping_run(fs(), UI, Some((s, e)), true, false, false);
    // start: not before the first falling edge, not later than 0.75 UI before the second rising edge
    assert!(run(t0, t1 + 1).violations().is_empty());
    assert_eq!(ids(&run(t0 - 1, t1 + 1)), vec!["EUSB-38"]);
    assert!(run(t1 - T_DPING_SU, t1 + 1).violations().is_empty());
    assert_eq!(ids(&run(t1 - T_DPING_SU + 1, t1 + 1)), vec!["EUSB-38"]);
    // end: after the second rising edge, up to and including the last falling edge
    assert_eq!(ids(&run(t0 + 6_944, t1)), vec!["EUSB-39"]);
    assert!(run(t0 + 6_944, t1 + 1).violations().is_empty());
    assert!(run(t0 + 6_944, t2).violations().is_empty());
    assert_eq!(ids(&run(t0 + 6_944, t2 + 1)), vec!["EUSB-39"]);
    // the EOResume of an FS link has LS timing: the same edges, a longer window
    let ph = 666_667;
    let r2 = |s: Ps, e: Ps| ping_run(fs(), ph, Some((s, e)), true, false, false);
    assert!(r2(ph + 6_944, 2 * ph + 28_000).violations().is_empty());
    assert!(r2(2 * ph - T_DPING_SU, 2 * ph + 1).violations().is_empty());
    assert_eq!(ids(&r2(2 * ph - T_DPING_SU + 1, 2 * ph + 1)), vec!["EUSB-38"]);
    // LS: the data line is eD+, the EOP line eD-
    let ls = L0Cfg { ls: true, ..fs() };
    assert!(ping_run(ls, 666_667, Some((666_667 + 6_944, 2 * 666_667 + 1)), true, false, false).violations().is_empty());
    assert_eq!(ids(&ping_run(ls, 666_667, None, true, false, false)), vec!["EUSB-40"]);
}

#[test]
fn a_ping_is_owed_after_the_host_packet_only() {
    // a device packet needs no ping; a repeater (no native mode) owes none either
    let mut c = L0Checker::new(fs());
    c.ev(&L0Ev::Tx { t: 0, host: false });
    for e in pins(&[(0, true), (UI, false), (2 * UI, true), (3 * UI, false)], &[], false) {
        c.ev(&e);
    }
    c.finish(40 * UI);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let rep = L0Cfg { native: false, ..fs() };
    assert!(ping_run(rep, UI, None, true, false, false).violations().is_empty());
}

#[test]
fn glitch_width_and_the_eop_pulse_are_exact() {
    let pulse = |w: Ps, ls: bool| {
        let mut c = L0Checker::new(L0Cfg { native: false, ls, judge_pulses: true, receiver: false });
        for e in pins(&[(0, true), (w, false)], &[], ls) {
            c.ev(&e);
        }
        c.finish(40 * UI);
        c
    };
    assert!(pulse(T_FST, false).violations().is_empty());
    assert_eq!(ids(&pulse(T_FST + 1, false)), vec!["EUSB-42"]);
    assert!(pulse(UI, false).violations().is_empty());
    assert!(pulse(2 * UI, false).violations().is_empty());
    assert_eq!(ids(&pulse(2 * UI + 1_000, false)), vec!["EUSB-42"]);
    // LS: TLST 210 ns
    assert!(pulse(T_LST, true).violations().is_empty());
    assert_eq!(ids(&pulse(T_LST + 1, true)), vec!["EUSB-42"]);
    assert!(pulse(666_667, true).violations().is_empty());
}

#[test]
fn the_receiver_declares_after_the_glitch_width_and_within_three_ui() {
    // a long pulse: declared after more than TFST and within 3 UI of its start
    assert!(rx_run(T_FST + 1, 0, UI).violations().is_empty());
    assert_eq!(ids(&rx_run(T_FST, 0, UI)), vec!["EUSB-43"]);
    assert!(rx_run(U3, 0, 2 * UI).violations().is_empty());
    assert_eq!(ids(&rx_run(U3 + 1, 0, 2 * UI)), vec!["EUSB-44"]);
    // a glitch: no declaration is clean, a declaration is EUSB-43
    let g = |declare: bool| {
        let mut c = L0Checker::new(L0Cfg { native: false, receiver: true, ..fs() });
        for e in pins(&[(0, true), (T_FST, false)], &[], false) {
            c.ev(&e);
        }
        if declare {
            c.ev(&L0Ev::EopDeclared { t: T_FST + 5_000 });
        }
        c.finish(40 * UI);
        c
    };
    assert!(g(false).violations().is_empty());
    assert_eq!(ids(&g(true)), vec!["EUSB-43"]);
    // a pulse that was long enough but never declared: EUSB-44 at 3 UI
    let mut c = L0Checker::new(L0Cfg { native: false, receiver: true, ..fs() });
    for e in pins(&[(0, true), (UI, false)], &[], false) {
        c.ev(&e);
    }
    c.finish(40 * UI);
    assert_eq!(ids(&c), vec!["EUSB-44"]);
}

#[test]
fn data_toggles_inside_the_eop_window_are_not_data() {
    let mk = |bit_at: Ps| {
        let mut c = L0Checker::new(L0Cfg { native: false, receiver: true, ..fs() });
        for e in pins(&[(0, true), (UI, false)], &[], false) {
            c.ev(&e);
        }
        c.ev(&L0Ev::EopDeclared { t: 30_000 });
        c.ev(&L0Ev::RxBit { t: bit_at });
        c.finish(40 * UI);
        c
    };
    // a bit at the end of a glitch is data; one inside an EOP window is not, up to 3 UI after its start
    assert!(mk(U3 + 1).violations().is_empty());
    assert_eq!(ids(&mk(U3)), vec!["EUSB-44"]);
    assert_eq!(ids(&mk(UI / 2)), vec!["EUSB-44"]);
}

// ------------------------------------------------------------------------------------------------------------------------------
// the bench against the twin
// ------------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect());
    let mut b: Box<dyn TickBench + Send> = make(10, L0_TICK_PS, &a).unwrap();
    let mut dev = twin(10, L0_TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, L0_TICK_PS, 100_000);
    if std::env::var_os("L0_DEBUG").is_some() {
        for x in v.iter().take(20) {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_scenarios_against_the_twin_are_clean() {
    for s in 1..=5 {
        let (ids, out) = bench_run(&format!("+L0_SCEN={s}"));
        assert!(ids.is_empty(), "scen {s}: {ids:?} {out:?}");
        out.unwrap_or_else(|e| panic!("scen {s}: {e}"));
    }
    for seed in 1..=20u64 {
        let (ids, out) = bench_run(&format!("+SEED={seed}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?} {out:?}");
    }
    let _ = tt(1);
}

#[test]
fn the_receiver_rules_name_their_sites() {
    let rx = || L0Checker::new(L0Cfg { native: false, receiver: true, ..fs() });
    let pin = |t: Ps, e: bool| L0Ev::Pin { t, dp: e, dm: false };
    // a pulse still high that was declared after 3 UI + 1 ps
    let mut c = rx();
    c.ev(&pin(0, true));
    c.ev(&L0Ev::EopDeclared { t: U3 + 1 });
    c.ev(&pin(4 * UI, false));
    assert!(fmt(&c).contains("after the start of the pulse (3 UI"), "{}", fmt(&c));
    let mut c = rx();
    c.ev(&pin(0, true));
    c.ev(&pin(2 * UI, false));
    c.ev(&L0Ev::EopDeclared { t: U3 });
    c.finish(10 * UI);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // a data bit more than TFST into a pulse
    let mut c = rx();
    c.ev(&pin(0, true));
    c.ev(&L0Ev::RxBit { t: T_FST + 1 });
    assert!(fmt(&c).contains("into an EOP pulse"), "{}", fmt(&c));
    let mut c = rx();
    c.ev(&pin(0, true));
    c.ev(&L0Ev::RxBit { t: T_FST });
    c.ev(&pin(T_FST, false));
    c.finish(10 * UI);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // a bit reported inside the pulse that turns out to be an EOP
    let mut c = rx();
    c.ev(&pin(0, true));
    c.ev(&L0Ev::RxBit { t: 5_000 });
    c.ev(&pin(UI, false));
    c.ev(&L0Ev::EopDeclared { t: 30_000 });
    assert!(fmt(&c).contains("inside the EOP window"), "{}", fmt(&c));
    // a silent disconnect that is never declared: the end of the run says so
    let c = ping_run(fs(), UI, None, false, false, false);
    assert_eq!(ids(&c), vec!["EUSB-41"]);
    assert!(fmt(&c).contains("never declared"), "{}", fmt(&c));
    // the FS EOResume pulses are 1 - 2 LS UI (666 - 1333 ns): 1.5 LS UI is fine, 2.5 LS UI is not
    let pulse = |w: Ps| {
        let mut c = L0Checker::new(L0Cfg { native: false, ..fs() });
        for e in pins(&[(0, true), (w, false)], &[], false) {
            c.ev(&e);
        }
        c.finish(40 * UI);
        c
    };
    assert!(pulse(1_000_000).violations().is_empty());
    assert_eq!(ids(&pulse(1_666_667)), vec!["EUSB-42"]);
}

#[test]
fn the_silent_disconnect_is_declared_by_the_host() {
    let (ids, _) = bench_run("+L0_SCEN=2");
    assert!(ids.is_empty(), "{ids:?}");
    let (ids, out) = bench_run("+L0_SCEN=2 +HFAULT=1");
    assert_eq!(ids, vec!["EUSB-41"], "{out:?}");
}

#[test]
fn the_device_faults_are_caught_by_their_rule() {
    for (f, scen, want) in [(1, 1, "EUSB-38"), (2, 1, "EUSB-38"), (3, 1, "EUSB-39"), (4, 1, "EUSB-39"), (5, 1, "EUSB-40"), (6, 4, "EUSB-42"), (7, 4, "EUSB-42"), (8, 5, "EUSB-43"), (9, 5, "EUSB-44"), (10, 5, "EUSB-44")] {
        let (ids, out) = bench_run(&format!("+L0_SCEN={scen} +FAULT={f}"));
        assert_eq!(ids, vec![want], "fault {f}: {out:?}");
    }
}
