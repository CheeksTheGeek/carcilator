// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The OTG A-device state machine (OTG and EH 3.0 supplement 6.1 - 6.4, OTG 2.0 7.1): a negative per rule, ps-exact timers and debounce, the
//! scripted scenarios and a random sweep against the Rust twin of the RTL. `AdevRule` is matched exhaustively in `scenario`.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::otg_a::*;

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn args(s: &str) -> A {
    A(s
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect())
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = args(plus);
    let mut b: Box<dyn TickBench + Send> = make(12, TICK_PS, &a).unwrap();
    let mut dev = twin(12, TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, TICK_PS, 80_000_000);
    if std::env::var_os("OTGA_DEBUG").is_some() {
        for x in v.iter().take(30) {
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
    for s in [1, 2, 3, 5] {
        let (ids, out) = bench_run(&format!("+OTGA_SCEN={s}"));
        assert!(ids.is_empty(), "scen {s}: {ids:?} {out:?}");
        out.unwrap_or_else(|e| panic!("scen {s}: {e}"));
    }
}

#[test]
fn the_random_sweep_agrees_with_the_reference_function() {
    for seed in 1..=3u64 {
        let (ids, out) = bench_run(&format!("+OTGA_SCEN=4 +SEED={seed}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?} {out:?}");
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// the rules one by one (`AdevRule` is matched exhaustively)
// ------------------------------------------------------------------------------------------------------------------------------

fn ids(c: &AChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &AChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn inp(bits: &[u32]) -> u64 {
    bits.iter().fold(0u64, |a, b| a | (1u64 << b))
}

/// A report of the state with the outputs the supplement gives.
fn d(s2: S2, s3: S3) -> Dut {
    let (dv, cs, ss, lc, ls) = outputs(s2, s3);
    Dut { s2, s3, dv, cs: cs.unwrap_or(false), ss, lc, ls, b_conn: false, req: false, rsp_en: false, tm: 0, ev_sf_rel: false, ev_ntf_conf: false, ev_wreset: false, ev_busreset: false }
}

fn run(steps: &[(Ps, u64, Dut)], end: Ps) -> AChecker {
    let mut c = AChecker::new();
    for (t, i, x) in steps {
        c.step(*t, *i, x);
    }
    c.finish(end);
    c
}

const T1: Ps = 1_000_000;

/// One transition of `prev` under `inp` to `now`, a microsecond apart.
fn one(prev: Dut, bits: &[u32], now: Dut) -> AChecker {
    run(&[(0, 0, prev), (T1, inp(bits), now)], 2 * T1)
}

fn scenario(rule: AdevRule) -> (AChecker, AChecker) {
    use AdevRule::*;
    match rule {
        Usb2States => {
            let mut host = d(S2::Host, S3::None);
            host.b_conn = true;
            let mut sus = d(S2::Suspend, S3::None);
            sus.b_conn = true;
            let mut h2 = host;
            h2.b_conn = true;
            (one(host, &[i::OTG, i::A_VBUS_VLD], sus), one(host, &[i::OTG, i::A_VBUS_VLD], h2))
        }
        DownstreamStates => (
            one(d(S2::WaitBcon, S3::DsHost), &[i::OTG, i::A_VBUS_VLD, i::A3_PORT_CFG_ERROR], d(S2::WaitBcon, S3::DsError)),
            one(d(S2::WaitBcon, S3::DsHost), &[i::OTG, i::A_VBUS_VLD, i::A3_PORT_CFG_ERROR], d(S2::WaitBcon, S3::DsHost)),
        ),
        UpstreamStates => (
            one(d(S2::WaitBcon, S3::UsTraining), &[i::OTG, i::A_VBUS_VLD, i::A3_US_TRAINING_SUCCESS], d(S2::WaitBcon, S3::UsPeripheral)),
            one(d(S2::WaitBcon, S3::UsTraining), &[i::OTG, i::A_VBUS_VLD, i::A3_US_TRAINING_SUCCESS], d(S2::WaitBcon, S3::UsError)),
        ),
        AllStates => (
            one(d(S2::WaitBcon, S3::DsHost), &[i::OTG, i::A_VBUS_VLD, i::A_BUS_DROP], d(S2::WaitVfall, S3::None)),
            one(d(S2::WaitBcon, S3::DsHost), &[i::OTG, i::A_VBUS_VLD, i::A_BUS_DROP], d(S2::WaitVfall, S3::DsHost)),
        ),
        Outputs => {
            let good = d(S2::WaitBcon, S3::DsTraining);
            let mut bad = good;
            bad.cs = true;
            (one(good, &[i::OTG, i::A_VBUS_VLD], good), one(good, &[i::OTG, i::A_VBUS_VLD], bad))
        }
        Timers => (vrise_at(T_A_VBUS_RISE), vrise_at(T_A_VBUS_RISE - 1)),
        Debounce => (sdb_at(2_500_000), sdb_at(2_499_999)),
        RspTiming => (rsp_enable_at(T_RSP_ENABLE), rsp_enable_at(T_RSP_ENABLE + 1)),
    }
}

/// a_wait_vrise_tmr reported at `at` ps after the entry.
fn vrise_at(at: Ps) -> AChecker {
    let w = d(S2::WaitVrise, S3::None);
    let mut t = w;
    t.tm = tm::VRISE;
    // after the timeout the state leaves: the report at the same time is the flag, the next one the state change
    run(&[(0, 0, w), (at, inp(&[i::OTG]), t)], at + 2)
}

/// The pull-up seen at 0 (a_wait_bcon entered at 0), b_conn reported `at` ps later.
fn sdb_at(at: Ps) -> AChecker {
    let w = d(S2::WaitBcon, S3::None);
    let mut bc = w;
    bc.b_conn = true;
    run(&[(0, 0, w), (1_000, inp(&[i::OTG, i::A_VBUS_VLD]), w), (2_000, inp(&[i::OTG, i::A_VBUS_VLD, i::BPU]), w), (1_000 + at, inp(&[i::OTG, i::A_VBUS_VLD, i::BPU]), bc)], at + 3_000)
}

/// CFG_SEL rises at 0 (inside a SuperSpeed session), a3_set_b3_rsp_en is reported `at` ps later.
fn rsp_enable_at(at: Ps) -> AChecker {
    let w = d(S2::WaitBcon, S3::DsHost);
    let mut e = w;
    e.rsp_en = true;
    run(&[(0, 0, w), (1_000, inp(&[i::OTG, i::A_VBUS_VLD, i::CFG_SEL]), w), (at, inp(&[i::OTG, i::A_VBUS_VLD, i::CFG_SEL]), e)], at + 2)
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in AdevRule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in AdevRule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}", fmt(&bad));
    }
}

#[test]
fn timers_are_exact_to_the_ps_both_ways() {
    // a_wait_vrise_tmr: not before 100 ms, not after 101 ms (one percent, defined here)
    assert!(vrise_at(T_A_VBUS_RISE).violations().is_empty());
    assert!(vrise_at(T_A_VBUS_RISE + T_A_VBUS_RISE / 100).violations().is_empty());
    let late = vrise_at(T_A_VBUS_RISE + T_A_VBUS_RISE / 100 + 1);
    assert_eq!(ids(&late), vec!["OTG-25"]);
    assert!(fmt(&late).contains("(maximum"), "{}", fmt(&late));
    let early = vrise_at(T_A_VBUS_RISE - 1);
    assert_eq!(ids(&early), vec!["OTG-25"]);
    assert!(fmt(&early).contains("(minimum"), "{}", fmt(&early));
    // the debounce: 2.5 us
    assert!(sdb_at(T_A_BCON_SDB).violations().is_empty());
    assert_eq!(ids(&sdb_at(T_A_BCON_SDB - 1)), vec!["OTG-26"]);
    // RSP: 2 s
    assert!(rsp_enable_at(T_RSP_ENABLE).violations().is_empty());
    assert_eq!(ids(&rsp_enable_at(T_RSP_ENABLE + 1)), vec!["OTG-27"]);
}

#[test]
fn a_timer_that_never_times_out_is_late() {
    let w = d(S2::WaitVrise, S3::None);
    let at = T_A_VBUS_RISE + T_A_VBUS_RISE / 100 + 1;
    let c = run(&[(0, 0, w), (at, inp(&[i::OTG]), w), (at + T1, inp(&[i::OTG]), w)], at + 2 * T1);
    assert_eq!(ids(&c), vec!["OTG-25"]);
    assert_eq!(c.violations().len(), 1, "{}", fmt(&c));
    assert!(fmt(&c).contains("had not timed out"), "{}", fmt(&c));
    let ok = run(&[(0, 0, w), (T_A_VBUS_RISE + T_A_VBUS_RISE / 100, inp(&[i::OTG]), w)], T1);
    assert!(ok.violations().is_empty(), "{}", fmt(&ok));
}

#[test]
fn a_flag_where_no_such_timer_runs_is_reported_once() {
    let w = d(S2::WaitVrise, S3::None);
    for flag in [tm::POLL, tm::VFALL, tm::BIDL] {
        let mut x = w;
        x.tm = flag;
        let c = run(&[(0, 0, w), (T1, inp(&[i::OTG]), x), (2 * T1, inp(&[i::OTG]), x)], 3 * T1);
        assert_eq!(ids(&c), vec!["OTG-25"], "{flag:#x}");
        assert_eq!(c.violations().len(), 1, "{flag:#x}: {}", fmt(&c));
        assert!(fmt(&c).contains("no such timer"), "{}", fmt(&c));
    }
    let mut x = w;
    x.tm = tm::POLL;
    let mut y = w;
    y.tm = tm::POLL | tm::VFALL;
    let c = run(&[(0, 0, w), (T1, inp(&[i::OTG]), x), (2 * T1, inp(&[i::OTG]), y)], 3 * T1);
    assert_eq!(c.violations().len(), 2, "{}", fmt(&c));
}

#[test]
fn b_conn_needs_a_pull_up_and_the_deadlines_are_judged_at_the_end() {
    let w = d(S2::WaitBcon, S3::None);
    let mut bc = w;
    bc.b_conn = true;
    let c = run(&[(0, 0, w), (T1, inp(&[i::OTG, i::A_VBUS_VLD]), bc)], 2 * T1);
    assert_eq!(ids(&c), vec!["OTG-26"]);
    assert!(fmt(&c).contains("without a B-device pull-up"), "{}", fmt(&c));
    let s = d(S2::WaitBcon, S3::DsHost);
    let c = run(&[(0, 0, s), (T1, inp(&[i::OTG, i::A_VBUS_VLD, i::CFG_SEL]), s)], 3 * SEC);
    assert_eq!(ids(&c), vec!["OTG-27"]);
    assert!(fmt(&c).contains("end of the run"), "{}", fmt(&c));
    let c = run(&[(0, 0, s), (T1, inp(&[i::OTG, i::A_VBUS_VLD, i::CFG_SEL]), s)], SEC);
    assert!(c.violations().is_empty());
}
