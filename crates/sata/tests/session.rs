// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The full stack at the pins: host and device endpoints, OOB, speed negotiation, link, FISes and commands, with the rule checker on the cable.

use sata::checker::CheckCfg;
use sata::device::*;
use sata::endpoint::*;
use sata::host::*;
use sata::link::LinkCfg;
use sata::oob::*;
use sata::phy::PhyCfg;

fn session(h: Speed, d: Speed, stall: bool) -> Session {
    let mut hl = LinkCfg::new(true);
    let mut dc = DevCfg::new();
    dc.max_speed = d;
    dc.link.host = false;
    if stall {
        hl.tx_stall = 30;
        hl.rx_stall = 30;
        hl.fifo_busy = 40;
        hl.cont = true;
        dc.link.tx_stall = 30;
        dc.link.rx_stall = 30;
        dc.link.fifo_busy = 40;
        dc.link.cont = true;
        hl.seed = 7;
        dc.link.seed = 9;
    }
    let mut he = Endpoint::host(PhyCfg::new(h), Host::new(hl));
    let mut de = Endpoint::device(PhyCfg::new(d), Device::new(dc));
    he.reset_until = 0;
    de.reset_until = 4_000_000;
    Session::new(he, de, CheckCfg::default())
}

fn run_commands(s: &mut Session) {
    let data: Vec<u8> = (0..2048u32).map(|i| (i * 13 + 1) as u8).collect();
    s.host.host_mut().unwrap().mem[0x1000..0x1000 + 2048].copy_from_slice(&data);
    {
        let h = s.host.host_mut().unwrap();
        h.issue(Cmd::Identify);
        h.issue(Cmd::SetFeatures { feat: 0x10, code: 2 });
        h.issue(Cmd::WriteDma { lba: 64, n: 4, addr: 0x1000 });
        h.issue(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
        for t in 0..4u8 {
            h.issue(Cmd::ReadNcq { tag: t, lba: 64 + u64::from(t), n: 1, addr: 0x8000 + 0x1000 * u64::from(t) });
        }
        h.issue(Cmd::Flush);
    }
    // enough time: negotiation takes up to 1 ms, the commands some 100 us
    let end = s.now + 4_000_000_000;
    s.run_until(end);
}

#[test]
fn golden_session_every_speed_pair_is_clean() {
    use Speed::*;
    for (h, d, want) in [(G3, G3, G3), (G2, G3, G2), (G1, G3, G1), (G3, G1, G1), (G2, G2, G2)] {
        for stall in [false, true] {
            let mut s = session(h, d, stall);
            s.run_until(6_000_000_000);
            assert!(s.host.phyrdy() && s.dev.phyrdy(), "{h:?} {d:?}: host {:?} dev {:?}", s.host.phy_state(), s.dev.phy_state());
            assert_eq!(s.host.negotiated(), Some(want));
            assert_eq!(s.dev.negotiated(), Some(want));
            run_commands(&mut s);
            s.finish();
            let hh = s.host.host_mut().unwrap();
            assert_eq!(hh.stats.completed, 5, "{h:?} {d:?} stall {stall}: {}", hh.debug_state());
            assert_eq!(&hh.mem[0x4000..0x4000 + 2048], &(0..2048u32).map(|i| (i * 13 + 1) as u8).collect::<Vec<_>>()[..], "{h:?} {d:?}");
            assert_eq!(hh.stats.ncq_completed, 4);
            assert!(s.tap.chk.violations.is_empty(), "{h:?} {d:?} stall {stall}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
            assert!(s.tap.chk.frames > 20, "{} frames", s.tap.chk.frames);
        }
    }
}

/// Partial or Slumber entered by the host, left again by the host or by the device (9.6.5, 8.4.4.3, Table 78), then commands: clean checker.
fn power_cycle(slumber: bool, host_wakes: bool, h: Speed, d: Speed) {
    let mut s = session(h, d, false);
    s.run_until(6_000_000_000);
    run_commands(&mut s);
    let done = s.host.host_mut().unwrap().stats.completed;
    s.host.host_mut().unwrap().request_pm(slumber);
    let t = s.now + 100_000_000;
    s.run_until(t);
    let want = if slumber { sata::phy::St::Slumber } else { sata::phy::St::Partial };
    assert_eq!((s.host.phy_state(), s.dev.phy_state()), (want, want), "slumber {slumber}: not in low power");
    assert!(!s.host.phyrdy() && !s.dev.phyrdy());
    if host_wakes {
        s.host.wake();
    } else {
        s.dev.wake();
    }
    let t = s.now + 40_000_000_000;
    while s.now < t && !(s.host.phyrdy() && s.dev.phyrdy()) {
        s.clock();
    }
    assert!(s.host.phyrdy() && s.dev.phyrdy(), "slumber {slumber} host_wakes {host_wakes}: host {:?} dev {:?} (links {:?} {:?})", s.host.phy_state(), s.dev.phy_state(), s.host.host_mut().unwrap().link.st, s.dev.dev_mut().unwrap().link.st);
    assert_eq!(s.host.negotiated(), s.dev.negotiated());
    s.host.host_mut().unwrap().issue(Cmd::Flush);
    s.host.host_mut().unwrap().issue(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
    let t = s.now + 1_000_000_000;
    s.run_until(t);
    s.finish();
    assert_eq!(s.host.host_mut().unwrap().stats.completed, done + 2, "commands after the wake");
    assert!(s.tap.chk.violations.is_empty(), "slumber {slumber} host_wakes {host_wakes}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
}

/// SATA 3.2 Figure 259: HP9 (HR_Partial) / HP10 (HR_Slumber) leave to HR_COMWAKE (HP4, the host transmits COMWAKE) only when no COMWAKE was detected from the
/// device (transition 1, the wake request originates from the host); with COMWAKE detected from the device (transition 2, footnote a: "the wakeup request
/// originated from the Phy") they go straight to HR_AwaitNoCOMWAKE (HP5B) and the host does not transmit a COMWAKE of its own. The device end follows
/// DP8 / DP9 the same way. The host / device that did not wake therefore never visits HR_COMWAKE / DR_COMWAKE.
#[test]
fn only_the_end_that_requests_the_wake_transmits_comwake() {
    use sata::phy::St;
    for slumber in [false, true] {
        for host_wakes in [true, false] {
            let mut s = session(Speed::G3, Speed::G3, false);
            s.run_until(6_000_000_000);
            s.host.host_mut().unwrap().request_pm(slumber);
            let t = s.now + 100_000_000;
            s.run_until(t);
            let (mut host_wake_tx, mut dev_wake_tx) = (false, false);
            if host_wakes {
                s.host.wake();
            } else {
                s.dev.wake();
            }
            let t = s.now + 40_000_000_000;
            while s.now < t && !(s.host.phyrdy() && s.dev.phyrdy()) {
                s.clock();
                host_wake_tx |= s.host.phy_state() == St::Comwake;
                dev_wake_tx |= s.dev.phy_state() == St::Comwake;
            }
            assert!(s.host.phyrdy() && s.dev.phyrdy(), "slumber {slumber} host_wakes {host_wakes}");
            // the requester transmits COMWAKE; the other end answers with its own COMWAKE as the device always does (DP6, 8.4.4.3), the host never does
            assert_eq!(host_wake_tx, host_wakes, "slumber {slumber} host_wakes {host_wakes}: host visited HR_COMWAKE");
            assert!(dev_wake_tx, "slumber {slumber} host_wakes {host_wakes}: the device answers / requests with COMWAKE");
            s.finish();
            assert!(s.tap.chk.violations.is_empty(), "{:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
        }
    }
}

#[test]
fn golden_power_cycles_are_clean() {
    use Speed::*;
    for slumber in [false, true] {
        for host_wakes in [true, false] {
            power_cycle(slumber, host_wakes, G3, G3);
            power_cycle(slumber, host_wakes, G2, G3);
        }
    }
}

/// DEVSLP (8.5): the host asserts it with the link idle, both Phys go quiet (the host Phy powers down, the device enters DevSleep after DMDT), the host negates it
/// after at least MDAT, the device is ready to detect OOB within DETO (20 ms) of the negation and resumes in DR_Reset (8.5.1.2 b: it sends COMINIT, the host
/// answers with COMRESET), the link comes up again and commands complete: clean checker.
#[test]
fn golden_devslp_cycle_is_clean() {
    use sata::phy::St;
    for (h, d) in [(Speed::G3, Speed::G3), (Speed::G2, Speed::G3)] {
        let mut s = session(h, d, false);
        s.run_until(6_000_000_000);
        s.host.host_mut().unwrap().issue(Cmd::SetFeatures { feat: 0x10, code: 9 });
        run_commands(&mut s);
        let done = s.host.host_mut().unwrap().stats.completed;
        assert!(s.host.phyrdy() && s.dev.phyrdy());
        s.set_devslp(true);
        let t = s.now + 20_000_000_000;
        s.run_until(t);
        assert_eq!((s.host.phy_state(), s.dev.phy_state()), (St::DevSleep, St::DevSleep), "{h:?} {d:?}");
        assert!(!s.host.phyrdy() && !s.dev.phyrdy());
        s.set_devslp(false);
        let neg = s.now;
        let mut left = None;
        while s.now < neg + 80_000_000_000 && !(s.host.phyrdy() && s.dev.phyrdy()) {
            s.clock();
            if left.is_none() && s.dev.phy_state() != St::DevSleep {
                left = Some(s.now - neg);
            }
        }
        assert!(s.host.phyrdy() && s.dev.phyrdy(), "{h:?} {d:?}: host {:?} dev {:?}", s.host.phy_state(), s.dev.phy_state());
        let left = left.unwrap();
        assert!((15_000_000_000..=20_000_000_000).contains(&left), "DevSleep left {left} ps after the negation");
        assert_eq!(s.host.negotiated(), s.dev.negotiated());
        s.host.host_mut().unwrap().issue(Cmd::Flush);
        s.host.host_mut().unwrap().issue(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
        let t = s.now + 1_000_000_000;
        s.run_until(t);
        s.finish();
        assert_eq!(s.host.host_mut().unwrap().stats.completed, done + 2, "commands after DevSleep");
        assert!(s.tap.chk.violations.is_empty(), "{h:?} {d:?}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
    }
}

/// DEVSLP asserted while the pair idles in Partial / Slumber (8.5.1.1, 8.5.1.2 b): without DevSleep_to_ReducedPwrState the device resumes in DR_Reset (it
/// sends COMINIT within DETO, the host answers with a COMRESET); with it both ends are back in Partial / Slumber and only a COMWAKE brings the link up.
#[test]
fn golden_devslp_from_partial_and_slumber() {
    use sata::phy::St;
    for slumber in [false, true] {
        for reduced in [false, true] {
            let mut s = session(Speed::G3, Speed::G3, false);
            s.host.set_devsleep_reduced(reduced);
            s.dev.set_devsleep_reduced(reduced);
            s.run_until(6_000_000_000);
            s.host.host_mut().unwrap().issue(Cmd::SetFeatures { feat: 0x10, code: 9 });
            run_commands(&mut s);
            let done = s.host.host_mut().unwrap().stats.completed;
            s.host.host_mut().unwrap().request_pm(slumber);
            let t = s.now + 300_000_000;
            s.run_until(t);
            let low = if slumber { St::Slumber } else { St::Partial };
            assert_eq!((s.host.phy_state(), s.dev.phy_state()), (low, low), "slumber {slumber}");
            s.set_devslp(true);
            let t = s.now + 20_000_000_000;
            s.run_until(t);
            assert_eq!((s.host.phy_state(), s.dev.phy_state()), (St::DevSleep, St::DevSleep));
            s.set_devslp(false);
            let t = s.now + 60_000_000_000;
            s.run_until(t);
            if reduced {
                assert_eq!((s.host.phy_state(), s.dev.phy_state()), (low, low), "slumber {slumber}: back in the reduced power state");
                s.host.wake();
                let t = s.now + 60_000_000_000;
                s.run_until(t);
            }
            assert!(s.host.phyrdy() && s.dev.phyrdy(), "slumber {slumber} reduced {reduced}: host {:?} dev {:?}", s.host.phy_state(), s.dev.phy_state());
            s.host.host_mut().unwrap().issue(Cmd::Flush);
            let t = s.now + 1_000_000_000;
            s.run_until(t);
            s.finish();
            assert_eq!(s.host.host_mut().unwrap().stats.completed, done + 1, "slumber {slumber} reduced {reduced}");
            assert!(s.tap.chk.violations.is_empty(), "slumber {slumber} reduced {reduced}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
        }
    }
}
