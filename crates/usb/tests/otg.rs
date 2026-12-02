// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OTG 2.0 rules (SRP, HNP, ADP): a negative per rule, ps-exact limits, the bench against the Rust twin of the B-device. `OtgRule` is
//! matched exhaustively in `scenario`.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::otg::*;

fn ids(c: &OtgChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &OtgChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn one(f: impl FnOnce(&mut OtgChecker), end: Ps) -> OtgChecker {
    let mut c = OtgChecker::new();
    f(&mut c);
    c.finish(end);
    c
}

/// An SRP: VBUS low for `below`, SE0 for `se0`, the pulse `pulse` long, the A-device answers `resp` after the pulse's end.
fn srp(below: Ps, se0: Ps, pulse: Ps, resp: Ps) -> OtgChecker {
    one(
        |c| {
            let t0 = 3 * SEC;
            c.ev(&OtgEv::Vbus { t: 0, above: true });
            c.ev(&OtgEv::BPullup { t: 0, on: true });
            c.ev(&OtgEv::BPullup { t: 1, on: false });
            c.ev(&OtgEv::Vbus { t: t0 - below, above: false });
            c.ev(&OtgEv::Se0 { t: 0, on: false });
            c.ev(&OtgEv::Se0 { t: t0 - se0, on: true });
            c.ev(&OtgEv::BPullup { t: t0, on: true });
            c.ev(&OtgEv::BPullup { t: t0 + pulse, on: false });
            c.ev(&OtgEv::AVbusOn { t: t0 + resp });
            c.ev(&OtgEv::Vbus { t: t0 + resp + 20 * MS, above: true });
            c.ev(&OtgEv::BPullup { t: t0 + resp + 25 * MS, on: true });
        },
        20 * SEC,
    )
}

/// The HNP flow: B connected, the A-device enables HNP, suspends at `susp`, the B-device drops its pull-up `idle` later, the A-device
/// answers `acon` after that, the B-device resets `rst` after the A-device's pull-up, and the A-device drops its pull-up `bidl` after the
/// B-device stopped.
struct Hnp {
    idle: Ps,
    sample: Ps,
    acon: Ps,
    rst: Ps,
    bidl: Ps,
    resume: Option<Ps>,
}

impl Hnp {
    fn ok() -> Hnp {
        Hnp { idle: 10 * MS, sample: 30 * US, acon: 20 * MS, rst: 10 * MS, bidl: 170 * MS, resume: None }
    }
    fn run(&self) -> OtgChecker {
        one(
            |c| {
                let t = 2 * SEC;
                c.ev(&OtgEv::Vbus { t, above: true });
                c.ev(&OtgEv::BPullup { t: t + 5 * MS, on: true });
                c.ev(&OtgEv::BConnected { t: t + 5 * MS });
                c.ev(&OtgEv::HnpEnabled { t: t + 200 * MS });
                let s = t + 250 * MS;
                c.ev(&OtgEv::Idle { t: s, idle: true });
                if let Some(r) = self.resume {
                    c.ev(&OtgEv::AResume { t: s + r });
                }
                let off = s + self.idle;
                c.ev(&OtgEv::BPullup { t: off, on: false });
                c.ev(&OtgEv::Sample { t: off + self.sample, side: Side::B });
                let ap = off + self.acon;
                c.ev(&OtgEv::APullup { t: ap, on: true });
                let br = ap + self.rst;
                c.ev(&OtgEv::BReset { t: br, });
                let stop = br + 100 * MS;
                c.ev(&OtgEv::Idle { t: stop, idle: true });
                c.ev(&OtgEv::APullup { t: stop + self.bidl, on: false });
            },
            10 * SEC,
        )
    }
}

fn adp(side: Side, period: Ps, caps: [u32; 4], start: Ps) -> OtgChecker {
    one(
        |c| {
            let mut t = start;
            for k in caps {
                c.ev(&OtgEv::AdpProbe { t, side, cap_nf: k });
                t += period;
            }
        },
        60 * SEC,
    )
}

fn scenario(rule: OtgRule) -> (OtgChecker, OtgChecker) {
    use OtgRule::*;
    match rule {
        SrpInitial => (srp(1_500 * MS, SEC, 7 * MS, 300 * MS), srp(1_500 * MS, SEC - 1, 7 * MS, 300 * MS)),
        SrpPulse => (srp(2 * SEC, 2 * SEC, 7 * MS, 300 * MS), srp(2 * SEC, 2 * SEC, 11 * MS, 300 * MS)),
        SrpFail => (
            one(|c| {
                c.ev(&OtgEv::BPullup { t: 2 * SEC, on: true });
                c.ev(&OtgEv::BPullup { t: 2 * SEC + 7 * MS, on: false });
                c.ev(&OtgEv::SrpFailed { t: 2 * SEC + 7 * MS + 5_500 * MS });
            }, 20 * SEC),
            one(|c| {
                c.ev(&OtgEv::BPullup { t: 2 * SEC, on: true });
                c.ev(&OtgEv::BPullup { t: 2 * SEC + 7 * MS, on: false });
                c.ev(&OtgEv::SrpFailed { t: 2 * SEC + 7 * MS + 4_500 * MS });
            }, 20 * SEC),
        ),
        SvldBcon => (
            one(|c| {
                c.ev(&OtgEv::Vbus { t: 2 * SEC, above: true });
                c.ev(&OtgEv::BPullup { t: 2 * SEC + SEC, on: true });
            }, 20 * SEC),
            one(|c| {
                c.ev(&OtgEv::Vbus { t: 2 * SEC, above: true });
                c.ev(&OtgEv::BPullup { t: 2 * SEC + SEC + 1, on: true });
            }, 20 * SEC),
        ),
        SrpResponse => (srp(2 * SEC, 2 * SEC, 7 * MS, 4_900 * MS), srp(2 * SEC, 2 * SEC, 7 * MS, 4_900 * MS + 1)),
        VbusRise => (
            one(|c| {
                c.ev(&OtgEv::BAbsent { t: 0 });
                c.ev(&OtgEv::AVbusOn { t: SEC });
                c.ev(&OtgEv::Vbus { t: SEC + 100 * MS, above: true });
            }, 5 * SEC),
            one(|c| {
                c.ev(&OtgEv::BAbsent { t: 0 });
                c.ev(&OtgEv::AVbusOn { t: SEC });
                c.ev(&OtgEv::Vbus { t: SEC + 100 * MS + 1, above: true });
            }, 5 * SEC),
        ),
        WaitBcon => {
            let mk = |d: Ps| {
                one(|c| {
                    c.ev(&OtgEv::Vbus { t: SEC, above: true });
                    c.ev(&OtgEv::BPullup { t: SEC + 5 * MS, on: true });
                    c.ev(&OtgEv::AEndSession { t: SEC + d });
                }, 60 * SEC)
            };
            (mk(1_100 * MS), mk(1_100 * MS - 1))
        }
        BIdleBdis => (Hnp::ok().run(), Hnp { idle: 3_999 * US, ..Hnp::ok() }.run()),
        AIdleBdis => (Hnp { resume: Some(200 * MS), ..Hnp::ok() }.run(), Hnp { resume: Some(200 * MS - 1), ..Hnp::ok() }.run()),
        BdisAcon => (Hnp { acon: 150 * MS, ..Hnp::ok() }.run(), Hnp { acon: 150 * MS + 1, ..Hnp::ok() }.run()),
        LdisDschg => (Hnp { sample: 25 * US, ..Hnp::ok() }.run(), Hnp { sample: 25 * US - 1, ..Hnp::ok() }.run()),
        AconReset => (Hnp { rst: 150 * MS, ..Hnp::ok() }.run(), Hnp { rst: 150 * MS + 1, ..Hnp::ok() }.run()),
        BidlAdis => (Hnp { bidl: 155 * MS, ..Hnp::ok() }.run(), Hnp { bidl: 155 * MS - 1, ..Hnp::ok() }.run()),
        Ase0Brst => {
            let mk = |d: Ps| {
                one(|c| {
                    c.ev(&OtgEv::Vbus { t: SEC, above: true });
                    c.ev(&OtgEv::BPullup { t: SEC + 5 * MS, on: true });
                    c.ev(&OtgEv::HnpEnabled { t: 3 * SEC });
                    c.ev(&OtgEv::Idle { t: 3 * SEC, idle: true });
                    c.ev(&OtgEv::BPullup { t: 3 * SEC + 10 * MS, on: false });
                    c.ev(&OtgEv::HnpFailed { t: 3 * SEC + 10 * MS + d });
                }, 10 * SEC)
            };
            (mk(155 * MS), mk(155 * MS - 1))
        }
        AdpPeriod => (adp(Side::A, 1_350 * MS, [5, 5, 5, 5].map(|x| x * 1000), SEC), adp(Side::A, 1_350 * MS - 1, [5, 5, 5, 5].map(|x| x * 1000), SEC)),
        AdpChange => {
            let mk = |c3: u32, start_session: bool| {
                one(|c| {
                    c.ev(&OtgEv::AdpProbe { t: SEC, side: Side::B, cap_nf: 5_000 });
                    c.ev(&OtgEv::AdpProbe { t: 3 * SEC, side: Side::B, cap_nf: 5_000 });
                    c.ev(&OtgEv::AdpProbe { t: 5 * SEC, side: Side::B, cap_nf: c3 });
                    if start_session {
                        c.ev(&OtgEv::BPullup { t: 5 * SEC + 5 * SEC, on: true });
                    }
                }, 30 * SEC)
            };
            // the clean twin reacts at the limit (5 s after the probe); the defective one never starts the session
            (mk(6_000, true), mk(6_000, false))
        }
        DeviceCapacitance => (
            one(|c| c.ev(&OtgEv::DeviceAttached { t: SEC, cap_nf: C_RPB_MIN_NF }), 2 * SEC),
            one(|c| c.ev(&OtgEv::DeviceAttached { t: SEC, cap_nf: C_RPB_MIN_NF - 1 }), 2 * SEC),
        ),
        SsendPrb => {
            let mk = |d: Ps| {
                one(|c| {
                    c.ev(&OtgEv::Vbus { t: SEC, above: false });
                    c.ev(&OtgEv::AdpStart { t: SEC + d });
                }, 5 * SEC)
            };
            (mk(100 * MS), mk(100 * MS + 1))
        }
        OtgDescriptor => {
            let mk = |d: &[u8]| {
                let mut c = OtgChecker::new();
                c.descriptor(d, 0);
                c
            };
            (mk(&[5, 9, 0x07, 0x00, 0x02]), mk(&[5, 9, 0x06, 0x00, 0x02]))
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in OtgRule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in OtgRule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}", fmt(&bad));
    }
}

#[test]
fn hnp_and_wait_limits_both_sides() {
    let ok = |h: Hnp| assert!(h.run().violations().is_empty(), "{}", fmt(&h.run()));
    let bad = |h: Hnp, id: &str| assert_eq!(ids(&h.run()), vec![id.to_string().leak() as &str], "{}", fmt(&h.run()));
    ok(Hnp { idle: 150 * MS, ..Hnp::ok() });
    bad(Hnp { idle: 150 * MS + 1, ..Hnp::ok() }, "OTG-8");
    ok(Hnp { idle: 4 * MS, ..Hnp::ok() });
    ok(Hnp { bidl: 200 * MS, ..Hnp::ok() });
    bad(Hnp { bidl: 200 * MS + 1, ..Hnp::ok() }, "OTG-13");
    ok(Hnp { rst: T_B_ACON_DBNC, ..Hnp::ok() });
    bad(Hnp { rst: T_B_ACON_DBNC - 1, ..Hnp::ok() }, "OTG-12");
    let w = |d: Ps| one(|c| {
        c.ev(&OtgEv::Vbus { t: SEC, above: true });
        c.ev(&OtgEv::BPullup { t: SEC + 5 * MS, on: true });
        c.ev(&OtgEv::AEndSession { t: SEC + d });
    }, 60 * SEC);
    assert!(w(30 * SEC).violations().is_empty());
    assert_eq!(ids(&w(30 * SEC + 1)), vec!["OTG-7"]);
    // a B-device that connected frees the A-device from the wait
    let c = one(|c| {
        c.ev(&OtgEv::Vbus { t: SEC, above: true });
        c.ev(&OtgEv::BPullup { t: SEC + 5 * MS, on: true });
        c.ev(&OtgEv::BConnected { t: SEC + 5 * MS });
        c.ev(&OtgEv::AEndSession { t: SEC + 2 * MS * 100 });
    }, 10 * SEC);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

#[test]
fn adp_thresholds() {
    // below 200 nF is ignored (no session start is fine), above 900 nF is a change
    let ign = |d: u32, session: bool| {
        one(|c| {
            c.ev(&OtgEv::AdpProbe { t: SEC, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 1_500 * MS, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 3_000 * MS, side: Side::A, cap_nf: 5_000 + d });
            if session {
                c.ev(&OtgEv::AVbusOn { t: SEC + 3_050 * MS });
            }
        }, 30 * SEC)
    };
    assert!(ign(199, false).violations().is_empty());
    assert_eq!(ids(&ign(199, true)), vec!["OTG-16"]);
    assert!(ign(901, true).violations().is_empty());
    assert_eq!(ids(&ign(901, false)), vec!["OTG-16"]);
    // the A-device must drive VBUS within 200 ms of the probe
    let a = |dt: Ps| {
        one(|c| {
            c.ev(&OtgEv::AdpProbe { t: SEC, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 1_500 * MS, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 3_000 * MS, side: Side::A, cap_nf: 9_000 });
            c.ev(&OtgEv::AVbusOn { t: SEC + 3_000 * MS + dt });
        }, 30 * SEC)
    };
    assert!(a(200 * MS).violations().is_empty());
    assert_eq!(ids(&a(200 * MS + 1)), vec!["OTG-16"]);
}

// --------------------------------------------------------------------------------------------------------------------------
// the bench against the Rust twin of the B-device
// --------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

const TICK: Ps = 100 * US;

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus.split_whitespace().map(|kv| match kv.split_once('=') {
        Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
        None => (kv.trim_start_matches('+').to_string(), 1),
    }).collect());
    let mut b: Box<dyn TickBench + Send> = make(6, TICK, &a).unwrap();
    let mut dev = twin(6, TICK, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, TICK, 400_000);
    if std::env::var_os("OTG_DEBUG").is_some() {
        for x in &v {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_bench_against_the_rust_twin() {
    for (p, want) in [
        ("+OTG_SCEN=1", "hnps=1"),
        ("+OTG_SCEN=2", "adp_changes=1"),
        ("+OTG_SCEN=3", "probes="),
        ("+OTG_SCEN=1 +OTG_NORESP", "srp_fails=1"),
        ("+OTG_SCEN=1 +OTG_NOHNP", "hnps=1"),
        ("+OTG_SCEN=1 +OTG_NOCONNECT", "srp_pulses=1"),
        ("+OTG_SCEN=2 +OTG_SMALL", "adp_changes=0"),
    ] {
        let (ids, out) = bench_run(p);
        assert!(ids.is_empty(), "{p}: {ids:?} {out:?}");
        assert!(out.as_ref().unwrap().contains(want), "{p}: {out:?}");
    }
    let runs: [(&str, &str); 23] = [
        ("+OTG_SCEN=1 +FAULT=1", "OTG-1"),
        ("+OTG_SCEN=1 +FAULT=2", "OTG-2"),
        ("+OTG_SCEN=1 +OTG_NORESP +FAULT=3", "OTG-3"),
        ("+OTG_SCEN=1 +FAULT=4", "OTG-4"),
        ("+OTG_SCEN=1 +HFAULT=1", "OTG-5"),
        ("+OTG_SCEN=1 +HFAULT=2", "OTG-6"),
        ("+OTG_SCEN=1 +OTG_NOCONNECT +HFAULT=3", "OTG-7"),
        ("+OTG_SCEN=1 +FAULT=5", "OTG-8"),
        ("+OTG_SCEN=1 +FAULT=6", "OTG-8"),
        ("+OTG_SCEN=1 +HFAULT=6", "OTG-9"),
        ("+OTG_SCEN=1 +HFAULT=4", "OTG-10"),
        ("+OTG_SCEN=1 +FAULT=7", "OTG-11"),
        ("+OTG_SCEN=1 +FAULT=8", "OTG-12"),
        ("+OTG_SCEN=1 +HFAULT=5", "OTG-13"),
        ("+OTG_SCEN=1 +OTG_NOHNP +FAULT=9", "OTG-14"),
        ("+OTG_SCEN=2 +FAULT=10", "OTG-15"),
        ("+OTG_SCEN=3 +HFAULT=8", "OTG-15"),
        ("+OTG_SCEN=2 +FAULT=11 +OTG_SMALL", "OTG-16"),
        ("+OTG_SCEN=2 +FAULT=12", "OTG-16"),
        ("+OTG_SCEN=3 +HFAULT=10", "OTG-16"),
        ("+OTG_SCEN=2 +HFAULT=9", "OTG-17"),
        ("+OTG_SCEN=3 +HFAULT=7", "OTG-18"),
        ("+OTG_SCEN=1 +HFAULT=11", "OTG-19"),
    ];
    for (p, want) in runs {
        let (ids, out) = bench_run(p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}

#[test]
fn a_seed_sweep_never_raises_a_rule() {
    for seed in 1..=60u64 {
        let (ids, out) = bench_run(&format!("+SEED={seed}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?} {out:?}");
    }
}

#[test]
fn an_hnp_request_needs_the_enable_and_a_suspended_bus() {
    let mk = |enable: bool, idle: bool, active_again: bool| {
        one(
            |c| {
                c.ev(&OtgEv::BAbsent { t: 0 });
                c.ev(&OtgEv::Vbus { t: SEC, above: true });
                c.ev(&OtgEv::BPullup { t: SEC + 5 * MS, on: true });
                if enable {
                    c.ev(&OtgEv::HnpEnabled { t: 2 * SEC });
                }
                if idle {
                    c.ev(&OtgEv::Idle { t: 3 * SEC, idle: true });
                }
                if active_again {
                    c.ev(&OtgEv::Idle { t: 3 * SEC + MS, idle: false });
                }
                c.ev(&OtgEv::BPullup { t: 3 * SEC + 10 * MS, on: false });
            },
            10 * SEC,
        )
    };
    // the pull-up off is not an HNP request without b_hnp_enable, nor without a suspended bus
    for (e, i) in [(false, true), (true, false), (false, false)] {
        let c = mk(e, i, false);
        assert!(c.violations().is_empty(), "enable {e} idle {i}: {}", fmt(&c));
        assert_eq!(c.hnps, 0);
    }
    // enabled, the bus was suspended but is active again: a request without a suspended bus
    let c = mk(true, true, true);
    assert!(fmt(&c).contains("without a suspended bus"), "{}", fmt(&c));
    let c = mk(true, true, false);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    assert_eq!(c.hnps, 1);
}

#[test]
fn an_ignored_adp_change_must_not_start_a_session() {
    let c = one(
        |c| {
            c.ev(&OtgEv::AdpProbe { t: SEC, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 1_500 * MS, side: Side::A, cap_nf: 5_000 });
            c.ev(&OtgEv::AdpProbe { t: SEC + 3_000 * MS, side: Side::A, cap_nf: 5_100 });
            c.ev(&OtgEv::AVbusOn { t: SEC + 3_100 * MS });
        },
        30 * SEC,
    );
    assert!(fmt(&c).contains("below 200 nF"), "{}", fmt(&c));
}
