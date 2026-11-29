// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device-initiated low power management and remote wakeup, model-to-model on Gen 1x1 and Gen 2x1: device-initiated U1 / U2 entry (LGO_Ux from the device, LAU / LXU),
//! device-initiated exit (an ERDY after a flow-controlled IN wakes the link), U3 suspend by the host with remote wakeup by the device (LFPS, FUNCTION_WAKE notification).

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::hdr::*;
use usb3::mac::*;
use usb3::proto::Job;

fn bench(gen2: bool) -> Bench {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    Bench::new(t.clone(), t)
}

fn check(b: &Bench, gen2: bool) -> Checker {
    let cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    c
}

fn silent(b: &Bench, gen2: bool) {
    let c = check(b, gen2);
    for v in c.v.iter().take(10) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

fn us_(gen2: bool, n: u64) -> u64 {
    if gen2 { us2(n) } else { us(n) }
}

fn set_feature_function_suspend(index: u16) -> Job {
    let mut s = [0x01, 3, 0, 0, 0, 0, 0, 0];
    s[4..6].copy_from_slice(&index.to_le_bytes());
    Job::Control { setup: s, out: Vec::new() }
}

/// SET_FEATURE(U1_ENABLE / U2_ENABLE): device recipient, selector 48 / 49 (9.4.9).
fn set_feature_ux_enable(ux: Ux) -> Job {
    Job::Control { setup: [0x00, 3, if ux == Ux::U1 { 48 } else { 49 }, 0, 0, 0, 0, 0], out: Vec::new() }
}

fn device_initiated_entry(gen2: bool) {
    for ux in [Ux::U1, Ux::U2] {
        let mut b = bench(gen2);
        b.host.send_itps = false;
        b.host.job_timeout = us_(gen2, 20_000);
        b.dev.auto_ux = Some((us_(gen2, 40), ux));
        let data: Vec<u8> = (0..100u32).map(|i| i as u8).collect();
        b.host.enumerate_and_loopback(&[], 5, 1);
        b.host.jobs.push_back(set_feature_ux_enable(ux));
        b.host.jobs.push_back(Job::WaitLink(if ux == Ux::U1 { L::U1 } else { L::U2 }));
        b.host.jobs.push_back(Job::Delay(us_(gen2, 20)));
        b.host.jobs.push_back(Job::BulkOut(data.clone()));
        b.host.jobs.push_back(Job::BulkIn { expect: data });
        assert!(b.run_to_done(30_000_000), "{ux:?}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
        assert_eq!(b.host.stats.failed, None);
        assert!(b.dev.mac.stats.lgo_tx >= 1 && b.host.mac.stats.lgo_tx == 0, "the device requested the entry: dev {} host {}", b.dev.mac.stats.lgo_tx, b.host.mac.stats.lgo_tx);
        assert!(b.host.mac.stats.ux_exits >= 1, "the host's traffic woke the link");
        if ux == Ux::U1 {
            assert!(b.dev.mac.stats.u1_entries >= 1);
        } else {
            assert!(b.dev.mac.stats.u2_entries >= 1);
        }
        silent(&b, gen2);
    }
}

/// Without SET_FEATURE(U1_ENABLE / U2_ENABLE) the device never requests U1 / U2 on its own (9.4.9); the checker (rule U3-P12) stays silent.
fn no_entry_without_enable(gen2: bool) {
    let mut b = bench(gen2);
    b.dev.auto_ux = Some((us_(gen2, 40), Ux::U1));
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.jobs.push_back(Job::Delay(us_(gen2, 400)));
    assert!(b.run_to_done(30_000_000), "{:?}", b.host.stats.failed);
    assert_eq!(b.dev.mac.stats.lgo_tx, 0);
    silent(&b, gen2);
}

#[test]
fn device_does_not_request_u1_without_the_enable_gen1() {
    no_entry_without_enable(false);
}

#[test]
fn device_does_not_request_u1_without_the_enable_gen2() {
    no_entry_without_enable(true);
}

#[test]
fn device_initiated_u1_u2_entry_gen1() {
    device_initiated_entry(false);
}

#[test]
fn device_initiated_u1_u2_entry_gen2() {
    device_initiated_entry(true);
}

fn device_initiated_exit(gen2: bool) {
    for ux in [Ux::U1, Ux::U2] {
        let mut b = bench(gen2);
        b.host.job_timeout = us_(gen2, 20_000);
        b.dev.echo_delay = us_(gen2, 150);
        let data: Vec<u8> = (0..300u32).map(|i| (i * 3) as u8).collect();
        b.host.enumerate_and_loopback(&[], 5, 1);
        b.host.jobs.push_back(Job::BulkOut(data.clone()));
        b.host.jobs.push_back(Job::BulkInUx { expect: data, ux });
        assert!(b.run_to_done(30_000_000), "{ux:?}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
        assert_eq!(b.host.stats.failed, None);
        assert!(b.host.stats.erdy >= 1 && b.dev.mac.stats.exits_initiated >= 1, "ERDY woke the link: erdy {} dev exits {}", b.host.stats.erdy, b.dev.mac.stats.exits_initiated);
        assert_eq!(b.host.mac.stats.lgo_tx, 1);
        silent(&b, gen2);
    }
}

#[test]
fn device_initiated_exit_by_erdy_gen1() {
    device_initiated_exit(false);
}

#[test]
fn device_initiated_exit_by_erdy_gen2() {
    device_initiated_exit(true);
}

fn u3_remote_wakeup(gen2: bool) {
    let mut b = bench(gen2);
    b.host.job_timeout = us_(gen2, 20_000);
    b.host.send_itps = false;
    b.dev.remote_wake = Some(us_(gen2, 100));
    b.host.enumerate_and_loopback(&[], 5, 1);
    // enable function remote wake (FUNCTION_SUSPEND, wIndex bit 9), suspend the link, wait for the device's wakeup and its notification
    b.host.jobs.push_back(set_feature_function_suspend(0x0200));
    b.host.jobs.push_back(Job::GoUx(Ux::U3));
    b.host.jobs.push_back(Job::WaitNotification(NOTIF_FUNCTION_WAKE));
    b.host.jobs.push_back(Job::WaitU0);
    let data: Vec<u8> = (0..70u32).map(|i| i as u8).collect();
    b.host.jobs.push_back(Job::BulkOut(data.clone()));
    b.host.jobs.push_back(Job::BulkIn { expect: data });
    assert!(b.run_to_done(60_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.mac.stats.u3_entries, 1);
    assert_eq!(b.dev.mac.stats.exits_initiated, 1, "the device initiated the U3 wakeup");
    assert_eq!(b.host.mac.stats.exits_initiated, 0);
    assert_eq!(b.host.stats.notifications, vec![(NOTIF_FUNCTION_WAKE, 0)]);
    assert_eq!(b.dev.mac.stats.lgo_tx, 0, "an upstream port never requests U3");
    silent(&b, gen2);
}

#[test]
fn u3_suspend_and_remote_wakeup_gen1() {
    u3_remote_wakeup(false);
}

#[test]
fn u3_suspend_and_remote_wakeup_gen2() {
    u3_remote_wakeup(true);
}

#[test]
fn an_upstream_port_does_not_initiate_u3() {
    let mut b = bench(false);
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.dev.auto_ux = Some((us(40), Ux::U3));
    b.host.send_itps = false;
    for _ in 0..400_000 {
        b.tick();
    }
    assert_eq!(b.dev.mac.stats.lgo_tx, 0);
    assert_eq!(b.dev.mac.stats.u3_entries, 0);
}
