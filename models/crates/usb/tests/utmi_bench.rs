// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UTMI PHY + host bench against the Rust reference link (the packet-level device behind UTMI), FS and HS, 8- and 16-bit.

use usb::checker::CheckerCfg;
use usb::device::Device;
use usb::e2e::{E2eOpts, e2e_program};
use usb::line::Speed;
use usb::utmi::{PhyCfg, RustLink, UtmiBench, UtmiIn, UtmiOut};

fn run(hs: bool, width16: bool) -> (UtmiBench, RustLink, u64) {
    run_opts(hs, width16, false)
}

fn run_opts(hs: bool, width16: bool, suspend: bool) -> (UtmiBench, RustLink, u64) {
    run_link(hs, width16, suspend, |_| {})
}

fn run_link(hs: bool, width16: bool, suspend: bool, tweak: impl FnOnce(&mut RustLink)) -> (UtmiBench, RustLink, u64) {
    let dev = Device::bulk_loopback(hs);
    let mut link = RustLink::new(dev, width16);
    tweak(&mut link);
    let prog = e2e_program(E2eOpts { hs, seed: 21, suspend, ..Default::default() });
    let mut bench = UtmiBench::new(PhyCfg { width16, ..Default::default() }, CheckerCfg::new(Speed::Fs), prog);
    let mut o = UtmiOut { tx_ready: true, line_state: 1, ..Default::default() };
    let mut i = UtmiIn { xcvr: 1, term: true, suspend_m: true, width16, ..Default::default() };
    let mut n = 0u64;
    while bench.result.is_none() && n < 50_000_000 {
        let i_next = link.clock(&o);
        let o_next = bench.clock(&i);
        i = i_next;
        o = o_next;
        n += 1;
    }
    bench.finish();
    (bench, link, n)
}

fn check(b: &UtmiBench, n: u64) {
    let r = b.result.clone();
    if !matches!(&r, Some(Ok(_))) {
        for l in b.phy.log.iter().rev().take(10) {
            eprintln!("{l}");
        }
    }
    let pv: Vec<String> = b.protocol_violations().iter().take(8).map(|v| v.to_string()).collect();
    let uv: Vec<String> = b.utmi_violations().iter().take(8).map(|v| v.to_string()).collect();
    assert!(matches!(&r, Some(Ok(_))), "host program: {r:?} after {n} cycles; protocol: {pv:?}; utmi: {uv:?}");
    if !pv.is_empty() {
        let t0 = b.protocol_violations()[0].t;
        for l in b.phy.log.iter().filter(|l| l.split("sop=").nth(1).and_then(|x| x.split(' ').next()).and_then(|x| x.parse::<u64>().ok()).is_some_and(|sop| sop + 400_000_000 > t0 && sop < t0 + 100_000_000)) {
            eprintln!("{l}");
        }
    }
    assert!(pv.is_empty(), "{pv:?}");
    assert!(uv.is_empty(), "{uv:?}");
    eprintln!("{} cycles: {}", n, r.unwrap().unwrap());
}

#[test]
fn full_speed_8bit() {
    let (b, _l, n) = run(false, false);
    check(&b, n);
}

#[test]
fn full_speed_16bit() {
    let (b, _l, n) = run(false, true);
    check(&b, n);
}

#[test]
fn high_speed_8bit_with_chirp() {
    let (b, l, n) = run(true, false);
    assert!(l.is_hs());
    check(&b, n);
}

#[test]
fn high_speed_16bit_with_chirp() {
    let (b, l, n) = run(true, true);
    assert!(l.is_hs());
    check(&b, n);
}

fn suspend_run(hs: bool, width16: bool) {
    let (b, l, n) = run_opts(hs, width16, true);
    check(&b, n);
    let c = &b.phy.chk;
    // the host resume, the device's remote-wakeup K and the host's takeover were all measured by rules L17 - L19
    assert_eq!((c.resumes_host, c.resumes_dev), (2, 1));
    assert_eq!((l.suspends, l.wakeups), (2, 1), "the link suspended twice and woke the bus once");
    assert_eq!(l.is_hs(), hs);
}

#[test]
fn suspend_resume_wakeup_and_rechirp_full_speed_8bit() {
    suspend_run(false, false);
}

#[test]
fn suspend_resume_wakeup_and_rechirp_high_speed_8bit() {
    suspend_run(true, false);
}

#[test]
fn suspend_resume_wakeup_and_rechirp_high_speed_16bit() {
    suspend_run(true, true);
}

/// The reference link's own wake-up defects reach rules L18 and L19 through the PHY and its UTMI pins (the RTL has the same two knobs).
#[test]
fn a_link_that_wakes_too_early_or_too_briefly_is_caught_by_its_own_rule() {
    for (hs, name) in [(false, "fs"), (true, "hs")] {
        let (b, _l, _n) = run_link(hs, false, true, |l| l.wake_idle_us = 4_000);
        let ids: Vec<&str> = b.protocol_violations().iter().map(|v| v.rule.id()).collect();
        assert!(b.phy.chk.wake_idle_ps.is_some_and(|p| p < 5_000_000_000), "{name}: L19 measured {:?}", b.phy.chk.wake_idle_ps);
        assert_eq!(ids, vec!["USB-L19"], "{name}: wake after 4 ms of idle");
        let (b, _l, _n) = run_link(hs, false, true, |l| l.wake_len_us = 500);
        let ids: Vec<&str> = b.protocol_violations().iter().map(|v| v.rule.id()).collect();
        assert_eq!(ids, vec!["USB-L18"], "{name}: wake K of 0.5 ms");
    }
}
