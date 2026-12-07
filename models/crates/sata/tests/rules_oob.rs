// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules O1 - O13 (OOB signalling and the power-on sequence): a negative, an at-limit and a picosecond-exact test of each.
//! The ps-exact tests move the limit by one ps in both directions and assert the exact time stamp of the violation.

mod common;
use common::*;
use sata::checker::*;
use sata::fis::{Dir, Fis};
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

use sata::code::Prim;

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
        // a transmission that is over at once (one that goes on past the debounce time is the next test)
        c.tx(Dir::H2D, T0 + dt, Tx::Idle);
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

/// A host that keeps its Link up through DEVSLP (8.5.1.1 b) is reported once, one ps after the debounce time; stopping at the debounce time is fine.
#[test]
fn p7_host_link_through_devslp() {
    for (stop, bad) in [(0u64, false), (1, true), (1_000_000, true)] {
        let mut c = new();
        c.tx(Dir::H2D, 1_000_000, Tx::Link(Speed::G3));
        c.devslp(T0, true);
        c.tx(Dir::H2D, T0 + DMDT + stop, Tx::Idle);
        c.devslp(T0 + MDAT, false);
        c.finish(2_000_000_000_000);
        if bad {
            only(&c, Rule::DevslpHostQuiet, T0 + DMDT + 1);
        } else {
            clean(&c);
        }
    }
    // it never stops: reported at the negation, still one ps after the debounce time, and once
    let mut c = new();
    c.tx(Dir::H2D, 1_000_000, Tx::Link(Speed::G3));
    c.devslp(T0, true);
    c.devslp(T0 + MDAT, false);
    c.finish(2_000_000_000_000);
    only(&c, Rule::DevslpHostQuiet, T0 + DMDT + 1);
    // a host that was quiet from the start of the assertion
    let mut c = new();
    c.tx(Dir::H2D, 1_000_000, Tx::Link(Speed::G3));
    c.devslp(T0, true);
    c.tx(Dir::H2D, T0, Tx::Idle);
    c.devslp(T0 + MDAT, false);
    c.finish(2_000_000_000_000);
    clean(&c);
}

/// IDENTIFY words 77 / 78 with Device Sleep supported (`sup`) and DevSleep_to_ReducedPwrState (`red`).
fn ds_ident(sup: bool, red: bool) -> Vec<u32> {
    let mut w = [0u16; 256];
    w[75] = 31;
    w[76] = 0b1110 | 1 << 8 | 1 << 9;
    w[77] = 3 << 1 | u16::from(red) << 7;
    w[78] = 1 << 1 | 1 << 2 | 1 << 3 | 1 << 4 | u16::from(sup) << 8;
    w[79] = 1 << 2;
    w[88] = 0x3F;
    w[222] = 0x1000 | 0x20;
    (0..128).map(|i| u32::from(w[2 * i]) | u32::from(w[2 * i + 1]) << 16).collect()
}

/// A device that has been through IDENTIFY and (when `enabled`) SET FEATURES enable Device Sleep, in Partial (`low` = Some(false)), Slumber (Some(true)) or ready:
/// returns the conversation and the time DEVSLP is asserted at.
fn ds_scene(enabled: bool, red: bool, low: Option<bool>) -> (Cv, Ps) {
    let mut c = Cv::with(CheckCfg { device_present: true, ..Default::default() });
    c.h(Fis::RegH2D(cmd(0xEC)));
    c.d(pio_setup(true, true, 0x58, 0x50, 512));
    c.d(Fis::Data { pm: 0, data: ds_ident(true, red) });
    c.d(regd2h(0x50, 0, true));
    if enabled {
        c.h(setfeat(0x10, 9));
        c.d(regd2h(0x50, 0, true));
    }
    if let Some(slumber) = low {
        let req = if slumber { Prim::PmReqS } else { Prim::PmReqP };
        for _ in 0..6 {
            c.t.h.push(p(req));
            c.t.d.push(sync());
        }
        for _ in 0..4 {
            c.t.h.push(p(req));
            c.t.d.push(p(Prim::PmAck));
        }
        for _ in 0..3 {
            c.t.h.push(sync());
            c.t.d.push(sync());
        }
        c.t.flush();
        let e = c.t.now();
        c.t.c.tx(Dir::H2D, e, Tx::Idle);
        c.t.c.tx(Dir::D2H, e, Tx::Idle);
        return (c, e + 1_000_000);
    }
    c.t.flush();
    let a = c.t.now() + 1_000_000;
    (c, a)
}

/// Assert DEVSLP at `a`, the host powers down at once, the device after DMDT (if it enters DevSleep from DR_Ready), and negate at `a + MDAT`.
fn ds_cycle(c: &mut Cv, a: Ps, device_quiet: bool) -> Ps {
    c.t.c.devslp(a, true);
    c.t.c.tx(Dir::H2D, a, Tx::Idle);
    if device_quiet {
        c.t.c.tx(Dir::D2H, a + DMDT, Tx::Idle);
    }
    c.t.c.devslp(a + MDAT, false);
    a + MDAT
}

#[test]
fn p8_cominit_within_deto_of_the_negation() {
    // limit - 1, limit, limit + 1: the start of the COMINIT is compared with the negation + 20 ms (Table 79)
    for (delta, bad) in [(-1i64, false), (0, false), (1, true), (1_000_000, true)] {
        let (mut c, a) = ds_scene(true, false, None);
        let neg = ds_cycle(&mut c, a, true);
        let tc = (neg as i64 + DETO as i64 + delta) as Ps;
        oob(&mut c.t.c, Dir::D2H, tc, 6, BURST_NOM, RESET_GAP_NOM);
        c.t.c.finish(2_000_000_000_000);
        if bad {
            only(&c.t.c, Rule::DevslpExit, tc);
        } else {
            clean(&c.t.c);
        }
    }
    // no COMINIT at all: reported at the end of the window
    let (mut c, a) = ds_scene(true, false, None);
    let neg = ds_cycle(&mut c, a, true);
    c.t.c.finish(2_000_000_000_000);
    only(&c.t.c, Rule::DevslpExit, neg + DETO);
    // a device that did not go quiet never entered DevSleep: it owes no COMINIT (and is not enabled here, the gate is the next test)
    let (mut c, a) = ds_scene(false, false, None);
    let neg = ds_cycle(&mut c, a, false);
    let _ = neg;
    c.t.c.finish(2_000_000_000_000);
    clean(&c.t.c);
    // from Partial / Slumber an enabled device sleeps as well; it resumes in DR_Reset without DevSleep_to_ReducedPwrState
    for slumber in [false, true] {
        let (mut c, a) = ds_scene(true, false, Some(slumber));
        let neg = ds_cycle(&mut c, a, false);
        oob(&mut c.t.c, Dir::D2H, neg + DETO + 1, 6, BURST_NOM, RESET_GAP_NOM);
        c.t.c.finish(2_000_000_000_000);
        only(&c.t.c, Rule::DevslpExit, neg + DETO + 1);
    }
}

#[test]
fn p9_device_sleep_only_when_enabled() {
    // not enabled: the device goes quiet on DEVSLP, reported at the instant it goes quiet (its COMINIT is in time)
    let (mut c, a) = ds_scene(false, false, None);
    let neg = ds_cycle(&mut c, a, true);
    oob(&mut c.t.c, Dir::D2H, neg + 1_000_000, 6, BURST_NOM, RESET_GAP_NOM);
    c.t.c.finish(2_000_000_000_000);
    only(&c.t.c, Rule::DevslpEnableGate, a + DMDT);
    // enabled and then disabled again (90h): the same
    let (mut c, a) = ds_scene(true, false, None);
    c.h(setfeat(0x90, 9));
    c.d(regd2h(0x50, 0, true));
    c.t.flush();
    let a = a.max(c.t.now() + 1_000_000);
    let neg = ds_cycle(&mut c, a, true);
    oob(&mut c.t.c, Dir::D2H, neg + 1_000_000, 6, BURST_NOM, RESET_GAP_NOM);
    c.t.c.finish(2_000_000_000_000);
    only(&c.t.c, Rule::DevslpEnableGate, a + DMDT);
    // a SET FEATURES that was aborted did not enable it
    let (mut c, a) = ds_scene(false, false, None);
    c.h(setfeat(0x10, 9));
    c.d(regd2h(0x51, 4, true));
    c.t.flush();
    let a = a.max(c.t.now() + 1_000_000);
    let neg = ds_cycle(&mut c, a, true);
    oob(&mut c.t.c, Dir::D2H, neg + 1_000_000, 6, BURST_NOM, RESET_GAP_NOM);
    c.t.c.finish(2_000_000_000_000);
    only(&c.t.c, Rule::DevslpEnableGate, a + DMDT);
    // enabled and idle: the device must go quiet; it stayed up through the whole assertion, reported at the negation
    let (mut c, a) = ds_scene(true, false, None);
    let neg = ds_cycle(&mut c, a, false);
    c.t.c.finish(2_000_000_000_000);
    only(&c.t.c, Rule::DevslpEnableGate, neg);
    // ... unless a command is outstanding (8.5.1.2 c, d): then it stays up legitimately
    let (mut c, a) = ds_scene(true, false, None);
    c.h(Fis::RegH2D(cmd(0xEA)));
    c.t.flush();
    let a = a.max(c.t.now() + 1_000_000);
    ds_cycle(&mut c, a, false);
    c.t.c.finish(2_000_000_000_000);
    clean(&c.t.c);
}

#[test]
fn p10_reduced_power_return_sends_no_cominit() {
    // supported: DEVSLP asserted in Partial / Slumber, the device returns there: a COMINIT within DETO of the negation is the violation (at the limit as well)
    for slumber in [false, true] {
        for (delta, bad) in [(-1i64, true), (0, true), (1, false)] {
            let (mut c, a) = ds_scene(true, true, Some(slumber));
            let neg = ds_cycle(&mut c, a, false);
            let tc = (neg as i64 + DETO as i64 + delta) as Ps;
            oob(&mut c.t.c, Dir::D2H, tc, 6, BURST_NOM, RESET_GAP_NOM);
            c.t.c.finish(2_000_000_000_000);
            if bad {
                only(&c.t.c, Rule::DevslpReducedReturn, tc);
            } else {
                clean(&c.t.c);
            }
        }
        // no COMINIT: clean, and the wake from Partial / Slumber is checked again afterwards (P4 / P5 bookkeeping restored)
        let (mut c, a) = ds_scene(true, true, Some(slumber));
        let neg = ds_cycle(&mut c, a, false);
        let tw = neg + 1_000_000;
        oob(&mut c.t.c, Dir::H2D, tw, 6, BURST_NOM, WAKE_GAP_NOM);
        let limit = if slumber { SLUMBER_EXIT_MAX } else { PARTIAL_EXIT_MAX };
        oob(&mut c.t.c, Dir::D2H, tw + limit + 1, 6, BURST_NOM, WAKE_GAP_NOM);
        c.t.c.finish(2_000_000_000_000);
        let r = if slumber { Rule::SlumberExit } else { Rule::PartialExit };
        only(&c.t.c, r, tw + limit + 1);
    }
    // not supported: the same assertion in Partial ends in DR_Reset, the COMINIT is due (P8) and fine in time
    let (mut c, a) = ds_scene(true, false, Some(false));
    let neg = ds_cycle(&mut c, a, false);
    oob(&mut c.t.c, Dir::D2H, neg + DETO, 6, BURST_NOM, RESET_GAP_NOM);
    c.t.c.finish(2_000_000_000_000);
    clean(&c.t.c);
}
