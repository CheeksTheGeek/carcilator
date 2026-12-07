// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules O1 - O13 (OOB signalling and the power-on sequence): a negative, an at-limit and a picosecond-exact test of each.
//! The ps-exact tests move the limit by one ps in both directions and assert the exact time stamp of the violation.

mod common;
use common::*;
use sata::checker::*;
use sata::fis::Dir;
use sata::oob::*;
use sata::phy::Tx;
use sata::rules::Rule;
use sata::Ps;

const T0: Ps = 10_000_000;

fn new() -> Checker {
    Checker::new(CheckCfg { device_present: false, ..Default::default() })
}

fn run(f: impl FnOnce(&mut Checker)) -> Checker {
    let mut c = new();
    f(&mut c);
    c.finish(2_000_000_000_000);
    c
}

fn ids(c: &Checker) -> Vec<&'static str> {
    c.ids()
}

/// Exactly rule `r` at time `t`.
fn only(c: &Checker, r: Rule, t: Ps) {
    assert_eq!(ids(c), vec![r.id()], "{:#?}", c.violations);
    assert_eq!(c.violations[0].t, t, "{:#?}", c.violations);
}

fn clean(c: &Checker) {
    assert!(c.violations.is_empty(), "{:#?}", c.violations);
}

#[test]
fn o1_burst_length() {
    for (len, bad) in [(BURST_MIN - 1, true), (BURST_MIN, false), (BURST_NOM, false), (BURST_MAX, false), (BURST_MAX + 1, true)] {
        let c = run(|c| {
            oob(c, Dir::H2D, T0, 6, len, RESET_GAP_NOM);
        });
        if bad {
            only(&c, Rule::BurstLength, T0);
        } else {
            clean(&c);
        }
        // COMWAKE and the device direction obey the same limit
        let c = run(|c| {
            oob(c, Dir::D2H, T0, 6, len, WAKE_GAP_NOM);
        });
        assert_eq!(ids(&c).is_empty(), !bad, "{len}");
    }
}

#[test]
fn o2_reset_gap() {
    for (gap, bad) in [(RESET_GAP_MIN - 1, true), (RESET_GAP_MIN, false), (RESET_GAP_NOM, false), (RESET_GAP_MAX, false), (RESET_GAP_MAX + 1, true)] {
        let c = run(|c| {
            oob(c, Dir::H2D, T0, 6, BURST_NOM, gap);
        });
        if bad {
            only(&c, Rule::ResetGap, T0 + BURST_NOM + gap);
        } else {
            clean(&c);
        }
    }
    // a 400 ns gap is still a COMRESET gap that is too long (the signal ends at 525 ns)
    let c = run(|c| {
        oob(c, Dir::D2H, T0, 6, BURST_NOM, 400_000);
    });
    assert_eq!(ids(&c), vec!["SATA-O2"]);
}

#[test]
fn o3_wake_gap() {
    for (gap, bad) in [(WAKE_GAP_MIN - 1, true), (WAKE_GAP_MIN, false), (WAKE_GAP_NOM, false), (WAKE_GAP_MAX, false), (WAKE_GAP_MAX + 1, true)] {
        let c = run(|c| {
            oob(c, Dir::D2H, T0, 6, BURST_NOM, gap);
        });
        if bad {
            only(&c, Rule::WakeGap, T0 + BURST_NOM + gap);
        } else {
            clean(&c);
        }
    }
}

#[test]
fn o4_signal_bursts() {
    for n in 1..=18usize {
        let c = run(|c| {
            oob(c, Dir::H2D, T0, n, BURST_NOM, RESET_GAP_NOM);
        });
        // the host COMRESET is a multiple of six bursts, at least six
        if n % 6 == 0 {
            clean(&c);
        } else {
            only(&c, Rule::SignalBursts, T0);
        }
    }
    // COMINIT / COMWAKE: at least six, any number
    for n in 1..=9usize {
        let c = run(|c| {
            oob(c, Dir::D2H, T0, n, BURST_NOM, RESET_GAP_NOM);
        });
        assert_eq!(ids(&c).is_empty(), n >= 6, "COMINIT {n}");
        let c = run(|c| {
            oob(c, Dir::H2D, T0, n, BURST_NOM, WAKE_GAP_NOM);
        });
        assert_eq!(ids(&c).is_empty(), n >= 6, "COMWAKE {n}");
    }
}

#[test]
fn o5_idle_after_comreset() {
    for (idle, bad) in [(IDLE_AFTER_RESET - 1, true), (IDLE_AFTER_RESET, false), (IDLE_AFTER_RESET + 1, false)] {
        let c = run(|c| {
            let e = oob(c, Dir::H2D, T0, 6, BURST_NOM, RESET_GAP_NOM);
            c.tx(Dir::H2D, e + idle, Tx::D102(Speed::G1));
        });
        if bad {
            only(&c, Rule::IdleAfterReset, T0 + 5 * (BURST_NOM + RESET_GAP_NOM) + BURST_NOM + idle);
        } else {
            clean(&c);
        }
    }
}

#[test]
fn o6_idle_after_comwake() {
    for (idle, bad) in [(IDLE_AFTER_WAKE - 1, true), (IDLE_AFTER_WAKE, false), (IDLE_AFTER_WAKE + 1, false)] {
        let c = run(|c| {
            let e = oob(c, Dir::H2D, T0, 6, BURST_NOM, WAKE_GAP_NOM);
            c.tx(Dir::H2D, e + idle, Tx::D102(Speed::G1));
        });
        if bad {
            only(&c, Rule::IdleAfterWake, T0 + 5 * (BURST_NOM + WAKE_GAP_NOM) + BURST_NOM + idle);
        } else {
            clean(&c);
        }
    }
}

#[test]
fn o7_device_wake_idle() {
    for (idle, bad) in [(WAKE_IDLE_DEVICE_MAX - 1, false), (WAKE_IDLE_DEVICE_MAX, false), (WAKE_IDLE_DEVICE_MAX + 1, true)] {
        let c = run(|c| {
            let e = oob(c, Dir::D2H, T0, 6, BURST_NOM, WAKE_GAP_NOM);
            c.tx(Dir::D2H, e + idle, Tx::Align(Speed::G3));
        });
        if bad {
            only(&c, Rule::DeviceWakeIdle, T0 + 5 * (BURST_NOM + WAKE_GAP_NOM) + BURST_NOM + idle);
        } else {
            clean(&c);
        }
    }
    // the host may stay idle longer (the limit is the device's)
    let c = run(|c| {
        let e = oob(c, Dir::H2D, T0, 6, BURST_NOM, WAKE_GAP_NOM);
        c.tx(Dir::H2D, e + WAKE_IDLE_DEVICE_MAX + 1000, Tx::D102(Speed::G1));
    });
    clean(&c);
}

#[test]
fn o8_cominit_response() {
    let limit = |e: Ps| e + IDLE_AFTER_RESET + MS10;
    for (delta, bad) in [(-1i64, false), (0, false), (1, true)] {
        let mut c = Checker::new(CheckCfg::default());
        let e = oob(&mut c, Dir::H2D, T0, 6, BURST_NOM, RESET_GAP_NOM);
        let t = (limit(e) as i64 + delta) as Ps;
        oob(&mut c, Dir::D2H, t, 6, BURST_NOM, RESET_GAP_NOM);
        c.finish(2_000_000_000_000);
        if bad {
            let e = T0 + 5 * (BURST_NOM + RESET_GAP_NOM) + BURST_NOM;
            only(&c, Rule::ComInitResponse, limit(e) + 1);
        } else {
            clean(&c);
        }
    }
    // no COMINIT at all, a device on the cable
    let mut c = Checker::new(CheckCfg::default());
    let e = oob(&mut c, Dir::H2D, T0, 6, BURST_NOM, RESET_GAP_NOM);
    c.finish(2_000_000_000_000);
    only(&c, Rule::ComInitResponse, e + IDLE_AFTER_RESET + MS10);
    // no device: no rule
    let c = run(|c| {
        oob(c, Dir::H2D, T0, 6, BURST_NOM, RESET_GAP_NOM);
    });
    clean(&c);
}

#[test]
fn o9_host_d102_start() {
    for (delta, bad) in [(-1i64, false), (0, false), (1, true)] {
        let c = run(|c| {
            let e = oob(c, Dir::D2H, T0, 6, BURST_NOM, WAKE_GAP_NOM);
            let t = (e as i64 + IDLE_AFTER_WAKE as i64 + HOST_D102_START_MAX as i64 + delta) as Ps;
            c.tx(Dir::H2D, t, Tx::D102(Speed::G1));
        });
        if bad {
            let e = T0 + 5 * (BURST_NOM + WAKE_GAP_NOM) + BURST_NOM;
            only(&c, Rule::HostD102Start, e + IDLE_AFTER_WAKE + HOST_D102_START_MAX + 1);
        } else {
            clean(&c);
        }
    }
}

fn align_run(c: &mut Checker, t: Ps, s: Speed, dwell: Ps, then: Tx) -> Ps {
    c.tx(Dir::D2H, t, Tx::Align(s));
    c.tx(Dir::D2H, t + dwell, then);
    t + dwell
}

#[test]
fn o10_align_dwell() {
    for (dwell, bad) in [(ALIGN_DWELL - 1, true), (ALIGN_DWELL, false), (ALIGN_DWELL + 1, false)] {
        let c = run(|c| {
            let e = align_run(c, T0, Speed::G3, dwell, Tx::Idle);
            // DR_ReduceSpeed: quiescent, then the next speed
            c.tx(Dir::D2H, e + 1_000_000, Tx::Align(Speed::G2));
        });
        if bad {
            only(&c, Rule::AlignDwell, T0);
        } else {
            clean(&c);
        }
    }
    // reaching PHYRDY after a short dwell is no step down
    let c = run(|c| {
        align_run(c, T0, Speed::G3, 1_000_000, Tx::Link(Speed::G3));
    });
    clean(&c);
}

#[test]
fn o11_host_align_wait() {
    for (delta, bad) in [(-1i64, true), (0, false), (1, false)] {
        let c = run(|c| {
            let e = oob(c, Dir::D2H, T0, 6, BURST_NOM, WAKE_GAP_NOM);
            let neg = e + IDLE_AFTER_WAKE;
            c.tx(Dir::H2D, neg + 100_000, Tx::D102(Speed::G1));
            let t = (neg as i64 + HOST_ALIGN_WAIT as i64 + delta) as Ps;
            oob(c, Dir::H2D, t, 6, BURST_NOM, RESET_GAP_NOM);
        });
        if bad {
            let e = T0 + 5 * (BURST_NOM + WAKE_GAP_NOM) + BURST_NOM;
            only(&c, Rule::HostAlignWait, e + IDLE_AFTER_WAKE + HOST_ALIGN_WAIT - 1);
        } else {
            // the COMINIT answer to the second COMRESET is not part of the test
            assert!(c.violations.iter().all(|v| v.rule == Rule::ComInitResponse), "{:#?}", c.violations);
        }
    }
    // with reset speed negotiation or an explicit reset the early COMRESET is fine
    for cfg in [CheckCfg { rsn: true, device_present: false, ..Default::default() }, CheckCfg { explicit_resets: true, device_present: false, ..Default::default() }] {
        let mut c = Checker::new(cfg);
        let e = oob(&mut c, Dir::D2H, T0, 6, BURST_NOM, WAKE_GAP_NOM);
        oob(&mut c, Dir::H2D, e + 5_000_000, 6, BURST_NOM, RESET_GAP_NOM);
        c.finish(2_000_000_000_000);
        clean(&c);
    }
}

#[test]
fn o12_speed_order() {
    use Speed::*;
    let seq = |a: &[Speed]| {
        run(|c| {
            let mut t = T0;
            for s in a {
                t = align_run(c, t, *s, ALIGN_DWELL, Tx::Idle) + 1_000_000;
            }
        })
    };
    clean(&seq(&[G3, G2, G1]));
    clean(&seq(&[G3, G2]));
    clean(&seq(&[G2, G1]));
    clean(&seq(&[G1]));
    let c = seq(&[G3, G1]);
    assert_eq!(ids(&c), vec!["SATA-O12"], "skipping a speed");
    let c = seq(&[G2, G3]);
    assert_eq!(ids(&c), vec!["SATA-O12"], "stepping up");
    let c = seq(&[G3, G2, G2]);
    assert_eq!(ids(&c), vec!["SATA-O12"], "the same speed again is no step down");
    // a new COMRESET starts a new negotiation: Gen3 again is fine
    let c = run(|c| {
        let t = align_run(c, T0, Speed::G2, ALIGN_DWELL, Tx::Idle);
        let e = oob(c, Dir::H2D, t + 1_000_000, 6, BURST_NOM, RESET_GAP_NOM);
        let t2 = oob(c, Dir::D2H, e + 2_000_000, 6, BURST_NOM, RESET_GAP_NOM);
        align_run(c, t2 + 600_000, Speed::G3, ALIGN_DWELL, Tx::Idle);
    });
    clean(&c);
}

/// Both ends linked up at `speed`, PMREQ from the host, `n` PMACKP from the device, then both quiet.
fn pm_enter(speed: Speed, n: usize, slumber: bool) -> (Tr, Ps) {
    let mut t = Tr::new();
    t.c.tx(Dir::H2D, 1_000_000, Tx::Link(speed));
    t.c.tx(Dir::D2H, 1_000_000, Tx::Link(speed));
    after_signature(&mut t);
    let req = if slumber { Prim::PmReqS } else { Prim::PmReqP };
    for _ in 0..6 {
        t.h.push(p(req));
        t.d.push(sync());
    }
    for _ in 0..n {
        t.h.push(p(req));
        t.d.push(p(Prim::PmAck));
    }
    for _ in 0..3 {
        t.h.push(sync());
        t.d.push(sync());
    }
    t.flush();
    let e = t.now();
    t.c.tx(Dir::H2D, e, Tx::Idle);
    t.c.tx(Dir::D2H, e, Tx::Idle);
    (t, e)
}

use sata::code::{Dword, Prim};

#[test]
fn o13_wake_speed() {
    for (s, bad) in [(Speed::G3, false), (Speed::G2, true), (Speed::G1, true)] {
        let (mut t, e) = pm_enter(Speed::G3, 4, false);
        let tw = e + 1_000_000;
        oob(&mut t.c, Dir::H2D, tw, 6, BURST_NOM, WAKE_GAP_NOM);
        let ed = oob(&mut t.c, Dir::D2H, tw + 2_000_000, 6, BURST_NOM, WAKE_GAP_NOM);
        let ta = ed + IDLE_AFTER_WAKE;
        t.c.tx(Dir::H2D, ta, Tx::D102(Speed::G1));
        t.c.tx(Dir::D2H, ta, Tx::Align(s));
        t.c.tx(Dir::D2H, ta + 5_000_000, Tx::Link(Speed::G3));
        t.c.tx(Dir::H2D, ta + 5_000_000, Tx::Link(Speed::G3));
        t.c.finish(ta + 50_000_000);
        if bad {
            assert_eq!(t.c.ids(), vec!["SATA-O13"], "{:#?}", t.c.violations);
            assert_eq!(t.c.violations[0].t, ta);
        } else {
            assert!(t.c.violations.is_empty(), "{:#?}", t.c.violations);
        }
    }
}

#[test]
fn p4_p5_exit_latency() {
    // Partial: 10 us, Slumber: 10 ms (Table 78)
    for (slumber, limit) in [(false, PARTIAL_EXIT_MAX), (true, SLUMBER_EXIT_MAX)] {
        for (delta, bad) in [(-1i64, false), (0, false), (1, true)] {
            let (mut t, e) = pm_enter(Speed::G2, 4, slumber);
            let tw = e + 1_000_000;
            oob(&mut t.c, Dir::H2D, tw, 6, BURST_NOM, WAKE_GAP_NOM);
            let tr = (tw as i64 + limit as i64 + delta) as Ps;
            oob(&mut t.c, Dir::D2H, tr, 6, BURST_NOM, WAKE_GAP_NOM);
            t.c.finish(tr + 100_000_000);
            let r = if slumber { Rule::SlumberExit } else { Rule::PartialExit };
            if bad {
                assert_eq!(t.c.ids(), vec![r.id()], "{:#?}", t.c.violations);
                assert_eq!(t.c.violations[0].t, tr);
            } else {
                assert!(t.c.violations.is_empty(), "{slumber} {delta}: {:#?}", t.c.violations);
            }
        }
    }
    // the device may start the wake as well
    let (mut t, e) = pm_enter(Speed::G2, 4, false);
    let tw = e + 1_000_000;
    oob(&mut t.c, Dir::D2H, tw, 6, BURST_NOM, WAKE_GAP_NOM);
    oob(&mut t.c, Dir::H2D, tw + PARTIAL_EXIT_MAX + 1, 6, BURST_NOM, WAKE_GAP_NOM);
    t.c.finish(tw + 100_000_000);
    assert_eq!(t.c.ids(), vec!["SATA-P4"]);
}

#[test]
fn p1_pmack_count() {
    for (n, bad) in [(3usize, true), (4, false), (10, false), (16, false), (17, true)] {
        let (mut t, e) = pm_enter(Speed::G3, n, false);
        t.c.finish(e + 100_000_000);
        if bad {
            assert_eq!(t.c.ids(), vec!["SATA-P1"], "n {n}: {:#?}", t.c.violations);
        } else {
            assert!(t.c.violations.is_empty(), "n {n}: {:#?}", t.c.violations);
        }
    }
}

#[test]
fn p2_pmnak_when_not_accepted() {
    for accept in [true, false] {
        let mut t = Tr::with(CheckCfg { pm_accept: accept, ..Default::default() });
        after_signature(&mut t);
        for _ in 0..6 {
            t.h.push(p(Prim::PmReqS));
            t.d.push(sync());
        }
        for _ in 0..4 {
            t.h.push(p(Prim::PmReqS));
            t.d.push(p(if accept { Prim::PmAck } else { Prim::PmNak }));
        }
        t.pad(4);
        let n = t.at(10);
        t.flush();
        t.c.finish(t.t + 1_000_000);
        // a denied request ends with PMNAKP: no power state
        assert!(t.c.violations.is_empty(), "accept {accept}: {:#?}", t.c.violations);
        let _ = n;
    }
    // PMACKP although power management is not accepted
    let mut t = Tr::with(CheckCfg { pm_accept: false, ..Default::default() });
    after_signature(&mut t);
    t.flush();
    let start = t.t;
    for _ in 0..6 {
        t.h.push(p(Prim::PmReqS));
        t.d.push(sync());
    }
    for _ in 0..4 {
        t.h.push(p(Prim::PmReqS));
        t.d.push(p(Prim::PmAck));
    }
    t.pad(2);
    t.flush();
    t.c.finish(t.t + 1_000_000);
    assert_eq!(t.c.ids(), vec!["SATA-P2"]);
    assert_eq!(t.c.violations[0].t, start + 6 * DW);
}

#[test]
fn p3_pm_after_reset() {
    // before the signature
    let mut t = Tr::new();
    t.c.finish(0);
    let mut c = Checker::new(CheckCfg::default());
    c.tx(Dir::H2D, 1_000_000, Tx::Link(Speed::G3));
    c.tx(Dir::D2H, 1_000_000, Tx::Link(Speed::G3));
    // the host has sent a COMRESET: the signature is awaited
    let e = oob(&mut c, Dir::H2D, 2_000_000, 6, BURST_NOM, RESET_GAP_NOM);
    oob(&mut c, Dir::D2H, e + 2_000_000, 6, BURST_NOM, RESET_GAP_NOM);
    c.tx(Dir::H2D, e + 50_000_000, Tx::Link(Speed::G3));
    c.tx(Dir::D2H, e + 50_000_000, Tx::Link(Speed::G3));
    let t0 = e + 51_000_000;
    c.dword(Dir::H2D, t0, Prim::PmReqP.dword());
    c.finish(t0 + 100_000_000);
    assert_eq!(c.ids(), vec!["SATA-P3"], "{:#?}", c.violations);
    assert_eq!(c.violations[0].t, t0);
    // after the signature it is fine
    t.c.finish(0);
    let mut t = Tr::new();
    after_signature(&mut t);
    t.h.push(p(Prim::PmReqP));
    t.d.push(sync());
    t.clean();
}

#[test]
fn p6_p7_devslp() {
    // DEVSLP asserted at least 10 ms
    for (len, bad) in [(MDAT - 1, true), (MDAT, false), (MDAT + 1, false)] {
        let mut c = new();
        c.devslp(T0, true);
        c.devslp(T0 + len, false);
        c.finish(2_000_000_000_000);
        if bad {
            only(&c, Rule::DevslpMinAssert, T0 + len);
        } else {
            clean(&c);
        }
    }
    // the host is quiet 10 us after the assertion (the debounce time of the device)
    for (dt, bad) in [(DMDT, false), (DMDT + 1, true)] {
        let mut c = new();
        c.devslp(T0, true);
        c.tx(Dir::H2D, T0 + dt, Tx::D102(Speed::G1));
        c.devslp(T0 + MDAT, false);
        c.finish(2_000_000_000_000);
        if bad {
            only(&c, Rule::DevslpHostQuiet, T0 + dt);
        } else {
            clean(&c);
        }
    }
    let mut c = new();
    c.devslp(T0, true);
    oob(&mut c, Dir::H2D, T0 + 2 * DMDT, 6, BURST_NOM, RESET_GAP_NOM);
    c.devslp(T0 + MDAT, false);
    c.finish(2_000_000_000_000);
    assert_eq!(ids(&c), vec!["SATA-P7"]);
}
