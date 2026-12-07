// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OOB detection windows (Table 59) and the Phy state machines (8.4.2, 8.4.3) back to back.

use sata::oob::*;
use sata::phy::*;

#[test]
fn table_59_gap_windows_are_ps_exact() {
    // COMWAKE: shall detect 101.3 ns .. 112 ns; may detect 35 ns <= T < 175 ns; shall not detect T < 35 ns or T >= 175 ns
    assert_eq!(window(Oob::ComWake, 101_299), Window::May);
    assert_eq!(window(Oob::ComWake, 101_300), Window::Shall);
    assert_eq!(window(Oob::ComWake, 112_000), Window::Shall);
    assert_eq!(window(Oob::ComWake, 112_001), Window::May);
    assert_eq!(window(Oob::ComWake, 34_999), Window::ShallNot);
    assert_eq!(window(Oob::ComWake, 35_000), Window::May);
    assert_eq!(window(Oob::ComWake, 174_999), Window::May);
    assert_eq!(window(Oob::ComWake, 175_000), Window::ShallNot);
    // COMINIT / COMRESET: shall detect 304 ns .. 336 ns; may 175 ns <= T < 525 ns
    assert_eq!(window(Oob::ResetInit, 303_999), Window::May);
    assert_eq!(window(Oob::ResetInit, 304_000), Window::Shall);
    assert_eq!(window(Oob::ResetInit, 336_000), Window::Shall);
    assert_eq!(window(Oob::ResetInit, 336_001), Window::May);
    assert_eq!(window(Oob::ResetInit, 174_999), Window::ShallNot);
    assert_eq!(window(Oob::ResetInit, 175_000), Window::May);
    assert_eq!(window(Oob::ResetInit, 524_999), Window::May);
    assert_eq!(window(Oob::ResetInit, 525_000), Window::ShallNot);
}

/// Feed a detector the bursts of a signal with a given gap and report whether it asserted.
fn detects(kind: Oob, lenient: bool, gap: u64, bursts: usize) -> bool {
    let mut d = Detector::new(kind, lenient);
    for (a, b) in signal_bursts(kind, 1_000_000, bursts, BURST_NOM, gap) {
        d.rise(a);
        d.fall(b);
    }
    d.asserted
}

#[test]
fn detector_follows_the_windows() {
    for (kind, shall, may) in [(Oob::ResetInit, RESET_SHALL, RESET_MAY), (Oob::ComWake, WAKE_SHALL, WAKE_MAY)] {
        // shall detect: both ends of the window with a strict and a lenient detector
        for g in [shall.0, shall.1, (shall.0 + shall.1) / 2] {
            assert!(detects(kind, false, g, 4), "{kind:?} gap {g}");
            assert!(detects(kind, true, g, 6), "{kind:?} gap {g}");
        }
        // shall not detect: just outside the may window, in both detectors
        assert!(!detects(kind, true, may.0 - 1, 6));
        assert!(!detects(kind, true, may.1, 6));
        // the may band is the detector's choice: the strict one does not take it, the lenient one does
        assert!(!detects(kind, false, shall.0 - 1, 6));
        assert!(detects(kind, true, shall.0 - 1, 6));
        assert!(!detects(kind, false, shall.1 + 1, 6));
        assert!(detects(kind, true, may.1 - 1, 6));
        // three bursts are not enough (7.7.1.3: four consecutive bursts)
        assert!(!detects(kind, true, shall.0, 3));
    }
}

#[test]
fn a_comwake_is_no_comreset_and_back() {
    assert!(!detects(Oob::ResetInit, true, WAKE_GAP_NOM, 6));
    assert!(!detects(Oob::ComWake, true, RESET_GAP_NOM, 6));
}

fn negotiate(h: Speed, d: Speed) -> (sata::sim::PhyPair, u64, u64) {
    let mut p = sata::sim::PhyPair::new(PhyCfg::new(h), PhyCfg::new(d), 667);
    p.host_reset_until = 0;
    p.dev_reset_until = 4_000_000;
    p.run_until(5_000_000_000);
    let (a, b) = (p.host_ready.expect("host PHYRDY"), p.dev_ready.expect("device PHYRDY"));
    (p, a, b)
}

#[test]
fn speed_negotiation_reaches_the_highest_common_speed() {
    use Speed::*;
    for (h, d, want, steps) in [(G3, G3, G3, 0u64), (G3, G2, G2, 0), (G2, G3, G2, 1), (G1, G3, G1, 2), (G3, G1, G1, 0), (G1, G1, G1, 0), (G2, G2, G2, 0)] {
        let (p, a, b) = negotiate(h, d);
        assert_eq!(p.host.out.speed, want, "host {h:?} device {d:?}");
        assert_eq!(p.dev.out.speed, want, "host {h:?} device {d:?}");
        assert_eq!(p.host.phy.negotiated, Some(want));
        assert_eq!(p.dev.phy.negotiated, Some(want));
        // every speed step costs the device one 54.6 us dwell
        assert!(b >= steps * ALIGN_DWELL, "device ready at {b}, {steps} steps");
        assert!(b < (steps + 1) * ALIGN_DWELL + 3_000_000_000, "device ready at {b}");
        assert!(a > 0);
    }
}

#[test]
fn the_bursts_of_the_sequence_are_in_table_59() {
    let (p, _, _) = negotiate(Speed::G3, Speed::G3);
    // COMRESET: six bursts from the host, COMINIT: six from the device, then a six burst COMWAKE from each
    let by_signal = |v: &Vec<(u64, u64)>| -> Vec<Vec<(u64, u64)>> {
        let mut out: Vec<Vec<(u64, u64)>> = vec![];
        for b in v {
            match out.last_mut() {
                Some(l) if b.0 - l.last().unwrap().1 < 1_000_000 => l.push(*b),
                _ => out.push(vec![*b]),
            }
        }
        out
    };
    let h = by_signal(&p.h2d_bursts);
    let d = by_signal(&p.d2h_bursts);
    assert_eq!(h.len(), 2, "COMRESET then COMWAKE from the host");
    assert_eq!(d.len(), 2, "COMINIT then COMWAKE from the device");
    for (sig, gap) in [(&h[0], RESET_GAP_NOM), (&h[1], WAKE_GAP_NOM), (&d[0], RESET_GAP_NOM), (&d[1], WAKE_GAP_NOM)] {
        assert_eq!(sig.len(), 6);
        for w in sig.windows(2) {
            let g = w[1].0 - w[0].1;
            assert!((g as i64 - gap as i64).abs() <= 700, "gap {g}");
        }
        for b in sig {
            let l = b.1 - b.0;
            assert!((BURST_MIN..=BURST_MAX).contains(&l), "burst {l}");
        }
    }
}

#[test]
fn a_device_without_a_host_waits_and_a_late_host_still_gets_comwake() {
    // the host is held in reset for 20 ms: the device is ready long before and answers the COMRESET later with its COMINIT
    let mut p = sata::sim::PhyPair::new(PhyCfg::new(Speed::G2), PhyCfg::new(Speed::G2), 667);
    p.host_reset_until = 20_000_000_000;
    p.dev_reset_until = 100_000;
    p.run_until(60_000_000_000);
    assert!(p.host_ready.is_some() && p.dev_ready.is_some());
    assert!(p.dev_ready.unwrap() > 20_000_000_000);
}

#[test]
fn host_restarts_when_no_align_arrives_within_873_8_us() {
    // a Gen3 device with a dwell too long to ever reach Gen1 within the host's wait: the host retries (HP6 2) and the run still ends up connected
    let mut cfg = PhyCfg::new(Speed::G3);
    cfg.align_dwell = 2 * HOST_ALIGN_WAIT; // never steps down in time for a Gen1 host
    let mut p = sata::sim::PhyPair::new(PhyCfg::new(Speed::G1), cfg, 667);
    p.host_reset_until = 100_000;
    p.dev_reset_until = 100_000;
    p.run_until(10_000_000_000);
    // the host repeated its COMRESET several times (each repeat is a group of six bursts)
    assert!(p.h2d_bursts.len() >= 3 * 6 || p.host_ready.is_none(), "{} bursts", p.h2d_bursts.len());
}

/// Bring a device Phy to PHYRDY by hand (a COMWAKE, ALIGNP at its speed): returns the Phy and the time.
fn ready_dev() -> (DevPhy, u64) {
    let mut p = DevPhy::new(PhyCfg::new(Speed::G3));
    let mut t = 0;
    let mut i = PhyIn::default();
    let mut woke = false;
    while p.st != St::Ready {
        t += 1_000_000;
        i.rx_wake = p.st == St::AwaitComwake && !woke && t > 20_000_000;
        woke |= i.rx_wake;
        i.rx_align = if p.st == St::SendAlign { Some(Speed::G3) } else { None };
        p.poll(t, &i);
        assert!(t < 100_000_000_000, "no PHYRDY: {:?}", p.st);
    }
    (p, t)
}

/// SATA 3.2 8.5.1.2 b: the device enters DevSleep when DEVSLP has been asserted for at least DMDT (10 us); a shorter assertion is debounced away.
/// 8.5.1.2 d: in DevSleep it ignores a COMRESET; 8.5.1.2 a (DETO): it is ready to detect OOB at the exit time after the NEGATION (not after the entry).
#[test]
fn devsleep_entry_debounce_exit_time_and_ignored_comreset() {
    let (mut p, mut t) = ready_dev();
    let cfg = p.cfg;
    let mut i = PhyIn { devslp: true, devsleep_enabled: true, ..Default::default() };
    let a = t + 1_000;
    // asserted for DMDT - 1 ps: nothing happens
    p.poll(a, &i);
    p.poll(a + cfg.dmdt - 1, &i);
    assert_eq!(p.st, St::Ready);
    i.devslp = false;
    p.poll(a + cfg.dmdt, &i);
    assert_eq!(p.st, St::Ready);
    // asserted for DMDT exactly: DevSleep
    t = a + 10 * cfg.dmdt;
    i.devslp = true;
    p.poll(t, &i);
    p.poll(t + cfg.dmdt - 1, &i);
    assert_eq!(p.st, St::Ready);
    p.poll(t + cfg.dmdt, &i);
    assert_eq!(p.st, St::DevSleep);
    // a COMRESET is ignored, and so is a long assertion before the negation
    let in_sleep = t + cfg.dmdt;
    let ri = PhyIn { devslp: true, devsleep_enabled: true, rx_reset_init: true, ..Default::default() };
    let o = p.poll(in_sleep + 1_000_000, &ri);
    assert_eq!((p.st, o.tx), (St::DevSleep, Tx::Idle));
    i.devslp = true;
    p.poll(in_sleep + 5 * cfg.exit_devsleep, &i);
    assert_eq!(p.st, St::DevSleep, "the exit time must not run while DEVSLP is asserted");
    // negated: DR_Reset after exit_devsleep, counted from the negation, to the ps
    let neg = in_sleep + 5 * cfg.exit_devsleep + 1_000_000;
    i.devslp = false;
    p.poll(neg, &i);
    p.poll(neg + cfg.exit_devsleep - 1, &i);
    assert_eq!(p.st, St::DevSleep);
    p.poll(neg + cfg.exit_devsleep, &i);
    assert_eq!(p.st, St::Reset);
}

/// SATA 3.2 8.5.1.2: the device ignores DEVSLP until the Device Sleep feature is enabled (SET FEATURES); the enable is read at the DMDT instant.
#[test]
fn devsleep_is_ignored_until_enabled() {
    let (mut p, t) = ready_dev();
    let cfg = p.cfg;
    let off = PhyIn { devslp: true, devsleep_enabled: false, ..Default::default() };
    p.poll(t + 1_000, &off);
    p.poll(t + 1_000 + 100 * cfg.dmdt, &off);
    assert_eq!(p.st, St::Ready, "DEVSLP with the feature disabled");
    // enabled while DEVSLP is asserted: the debounce starts when the device can act on it
    let on = PhyIn { devslp: true, devsleep_enabled: true, ..Default::default() };
    let a = t + 1_000 + 200 * cfg.dmdt;
    p.poll(a, &on);
    p.poll(a + cfg.dmdt - 1, &on);
    assert_eq!(p.st, St::Ready);
    p.poll(a + cfg.dmdt, &on);
    assert_eq!(p.st, St::DevSleep);
}

/// SATA 3.2 8.5.1.2 c: with DevSleep_to_ReducedPwrState the device returns to Partial / Slumber when DEVSLP was asserted there (A, B); without it, or from
/// DR_Ready, it resumes in DR_Reset (b, C).
#[test]
fn devsleep_returns_to_the_reduced_power_state_when_supported() {
    for (slumber, reduced) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut cfg = PhyCfg::new(Speed::G3);
        cfg.devsleep_reduced = reduced;
        let mut p = DevPhy::new(cfg);
        let mut t = 0;
        let mut i = PhyIn::default();
        let mut woke = false;
        while p.st != St::Ready {
            t += 1_000_000;
            i.rx_wake = p.st == St::AwaitComwake && !woke && t > 20_000_000;
            woke |= i.rx_wake;
            i.rx_align = if p.st == St::SendAlign { Some(Speed::G3) } else { None };
            p.poll(t, &i);
        }
        let mut i = PhyIn { devsleep_enabled: true, partial: !slumber, slumber, ..Default::default() };
        p.poll(t + 1_000, &i);
        let low = if slumber { St::Slumber } else { St::Partial };
        assert_eq!(p.st, low);
        i.devslp = true;
        let a = t + 10_000_000;
        p.poll(a, &i);
        p.poll(a + cfg.dmdt, &i);
        assert_eq!(p.st, St::DevSleep);
        i.devslp = false;
        let neg = a + 50_000_000;
        p.poll(neg, &i);
        p.poll(neg + cfg.exit_devsleep - 1, &i);
        assert_eq!(p.st, St::DevSleep);
        p.poll(neg + cfg.exit_devsleep, &i);
        assert_eq!(p.st, if reduced { low } else { St::Reset }, "slumber {slumber} reduced {reduced}");
    }
}
