// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Inband reset, model-to-model on Gen 1x1 and Gen 2x1: a Hot Reset in the middle of a flow-controlled bulk IN (the device returns to the default state, the host enumerates it
//! again at a new address) with the link checker silent.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

fn bench(gen2: bool) -> Bench {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    Bench::new(t.clone(), t)
}

fn silent(b: &Bench, gen2: bool) {
    let cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    for v in c.v.iter().take(10) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

fn hot_reset(gen2: bool) {
    let mut b = bench(gen2);
    let tick = |n: u64| if gen2 { us2(n) } else { us(n) };
    b.host.job_timeout = tick(20_000);
    b.dev.echo_delay = tick(150);
    let data: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.jobs.push_back(Job::BulkOut(data.clone()));
    b.host.jobs.push_back(Job::BulkInHotReset { expect: data.clone() });
    // the reset device is unaddressed and unconfigured: enumerate it again at another address, then use it
    b.host.enumerate_and_loopback(&[100], 9, 2);
    assert!(b.run_to_done(60_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!((b.host.mac.stats.hot_resets, b.dev.mac.stats.hot_resets), (1, 1));
    assert_eq!(b.dev.stats.address, 9);
    assert_eq!(b.host.stats.controls, 12);
    assert_eq!(b.host.stats.mismatches, 0);
    silent(&b, gen2);
}

#[test]
fn hot_reset_returns_the_device_to_the_default_state_gen1() {
    hot_reset(false);
}

#[test]
fn hot_reset_returns_the_device_to_the_default_state_gen2() {
    hot_reset(true);
}

/// Warm Reset with scaled timers (defined here: tReset 30000 ticks, detection after 10000, quiet time 50 ticks; the checker limits are scaled the same way).
fn warm_reset(gen2: bool) {
    let mut t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    t.t_reset = 30_000;
    t.warm_detect = 10_000;
    let mut b = Bench::new(t.clone(), t);
    b.host.job_timeout = 40_000_000;
    let data: Vec<u8> = (0..200u32).map(|i| (i * 5) as u8).collect();
    b.host.enumerate_and_loopback(&[64], 5, 1);
    b.host.jobs.push_back(Job::WarmReset);
    b.host.enumerate_and_loopback(&[], 6, 2);
    b.host.jobs.push_back(Job::BulkOut(data.clone()));
    b.host.jobs.push_back(Job::BulkIn { expect: data });
    assert!(b.run_to_done(80_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!((b.host.mac.stats.warm_resets, b.dev.mac.stats.warm_resets), (1, 1));
    assert_eq!(b.dev.stats.address, 6);
    assert_eq!(b.host.stats.controls, 12);
    // the link trained from Polling again (two U0 entries per port, the second one after a full bring-up)
    assert_eq!((b.host.mac.stats.u0_entries, b.dev.mac.stats.u0_entries), (2, 2));
    let g = gen2;
    let mut cfg = if g { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    cfg.warm_class = 4_000;
    cfg.treset = (24_000, 36_000);
    cfg.treset_delay = (6_000, 20_000);
    cfg.treset_end_slack = 100;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    for v in c.v.iter().take(10) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

#[test]
fn warm_reset_retrains_and_resets_the_port_configuration_gen1() {
    warm_reset(false);
}

#[test]
fn warm_reset_retrains_and_resets_the_port_configuration_gen2() {
    warm_reset(true);
}

/// Warm Reset out of a low power state (Figure 6-34): the downstream port's LFPS is first an exit handshake (the upstream port answers within the exit response time), then
/// the Warm Reset the upstream port declares 18..50 ms (scaled here) after the start.
fn warm_reset_from(ux: Ux, gen2: bool) {
    let mut t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    // scaled so that the order of the specification holds: handshake response (80 us minimum burst = 40,000 ticks Gen 1) < tResetDelay < tReset
    t.t_reset = 400_000;
    t.warm_detect = 150_000;
    let mut b = Bench::new(t.clone(), t);
    b.host.job_timeout = 100_000_000;
    b.host.enumerate_and_loopback(&[64], 5, 1);
    b.host.jobs.push_back(Job::GoUx(ux));
    b.host.jobs.push_back(Job::Delay(1_000));
    b.host.jobs.push_back(Job::WarmReset);
    b.host.enumerate_and_loopback(&[], 6, 2);
    assert!(b.run_to_done(200_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!((b.host.mac.stats.warm_resets, b.dev.mac.stats.warm_resets), (1, 1));
    assert_eq!(b.dev.stats.address, 6);
    let mut cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    cfg.warm_class = 100_000;
    cfg.treset = (320_000, 480_000);
    cfg.treset_delay = (100_000, 200_000);
    cfg.treset_end_slack = 100;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    for v in c.v.iter().take(10) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

#[test]
fn warm_reset_out_of_u1_u2_u3_gen1() {
    for u in [Ux::U1, Ux::U2, Ux::U3] {
        warm_reset_from(u, false);
    }
}

#[test]
fn warm_reset_out_of_u1_u2_u3_gen2() {
    for u in [Ux::U1, Ux::U2, Ux::U3] {
        warm_reset_from(u, true);
    }
}
