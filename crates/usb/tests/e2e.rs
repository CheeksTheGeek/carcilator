// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host model <-> device model through the checked line at low, full and high speed: enumeration and every transfer type, with the
//! protocol checker silent.

use periph::Rng;
use usb::bus::Bus;
use usb::checker::Checker;
use usb::device::Device;
use usb::host::{Host, HostCfg, XferError};
use usb::line::Speed;
use usb::link::{DevKind, LineBus, block_on};

fn fmt_viol(c: &Checker) -> String {
    c.violations().iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

fn bulk_run(speed_kind: DevKind, hs: bool) -> (Host<LineBus>, Speed) {
    let dev = Device::bulk_loopback(hs);
    let bus = LineBus::new(dev, speed_kind);
    let cfg = HostCfg { hs_capable: hs, ..Default::default() };
    let mut host = Host::new(bus, cfg);
    let sp = block_on(host.enumerate(5)).expect("enumeration");
    let mut rng = Rng::new(11);
    let mps = if sp == Speed::Hs { 512 } else { 64 };
    for n in [1usize, 7, mps - 1, mps, mps + 1, 3 * mps + 5, 1000].into_iter().filter(|n| *n <= 1000) {
        let data: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
        block_on(host.bulk_out(1, &data)).expect("bulk out");
        let back = block_on(host.bulk_in(1, n)).expect("bulk in");
        assert_eq!(back, data, "bulk loopback of {n} bytes at {sp:?}");
    }
    // interrupt IN: 8-byte report with a counter
    let a = block_on(host.interrupt_in(2)).unwrap();
    let b = block_on(host.interrupt_in(2)).unwrap();
    assert_eq!(a.len(), 8);
    assert_eq!(b[0], a[0].wrapping_add(1));
    // isochronous loopback: OUT then IN (no handshake, no retry); the isochronous endpoints are in alternate setting 1 (5.6.3)
    block_on(host.set_interface(1)).expect("SET_INTERFACE");
    block_on(host.iso_out(3, &[1, 2, 3, 4, 5]));
    assert_eq!(block_on(host.iso_in(3)), Some(vec![1, 2, 3, 4, 5]));
    block_on(host.set_interface(0)).expect("SET_INTERFACE");
    block_on(host.run(2_000_000_000));
    (host, sp)
}

#[test]
fn full_speed_enumeration_and_all_transfers_are_clean() {
    let (mut host, sp) = bulk_run(DevKind::Fs, false);
    assert_eq!(sp, Speed::Fs);
    host.bus.wire.chk.finish(host.bus.now());
    assert!(host.bus.violations().is_empty(), "{}", fmt_viol(&host.bus.wire.chk));
    assert!(host.bus.wire.chk.packets > 100 && host.stat_sof > 10);
    assert_eq!(host.stat_retry, 0);
}

#[test]
fn high_speed_chirp_enumeration_and_all_transfers_are_clean() {
    let (mut host, sp) = bulk_run(DevKind::HsCapable, true);
    assert_eq!(sp, Speed::Hs);
    host.bus.wire.chk.finish(host.bus.now());
    assert!(host.bus.violations().is_empty(), "{}", fmt_viol(&host.bus.wire.chk));
    assert!(host.stat_sof > 100);
    assert!(host.stat_ping > 0, "the PING / NYET path was not exercised");
}

#[test]
fn hs_capable_device_falls_back_to_full_speed_without_a_chirping_host() {
    let dev = Device::bulk_loopback(true);
    let bus = LineBus::new(dev, DevKind::HsCapable);
    let cfg = HostCfg { hs_capable: false, ..Default::default() };
    let mut host = Host::new(bus, cfg);
    assert_eq!(block_on(host.enumerate(9)).unwrap(), Speed::Fs);
    assert!(host.bus.violations().is_empty(), "{}", fmt_viol(&host.bus.wire.chk));
}

#[test]
fn low_speed_control_and_interrupt_behind_a_hub() {
    // low speed: control and interrupt only; payload 8 bytes; PRE before every packet (8.6.5)
    let mut desc = usb::desc::Descriptors::bulk_loopback(8, false);
    desc.endpoints.clear();
    let mut dev = Device::new(desc, false);
    dev.desc.max_packet0 = 8;
    let bus = LineBus::new(dev, DevKind::Ls).with_ls_hub();
    let cfg = HostCfg { hs_capable: false, sof: false, ..Default::default() }; // a low-speed device does not see SOF
    let mut host = Host::new(bus, cfg);
    assert_eq!(block_on(host.enumerate(3)).unwrap(), Speed::Ls);
    assert!(host.bus.violations().is_empty(), "{}", fmt_viol(&host.bus.wire.chk));
    assert_eq!(host.dev_desc.len(), 18);
    // an interrupt IN poll (8 bytes, the low-speed maximum) behind the hub
    let a = block_on(host.interrupt_in(2)).unwrap();
    assert_eq!(a.len(), 8);
    assert!(host.bus.violations().is_empty(), "{}", fmt_viol(&host.bus.wire.chk));
}

#[test]
fn a_stuck_device_ends_with_an_error_not_a_hang() {
    // a device that never answers OUT data: the host retries and gives up
    let mut dev = Device::bulk_loopback(false);
    dev.faults.no_handshake = true;
    let bus = LineBus::new(dev, DevKind::Fs);
    let cfg = HostCfg { hs_capable: false, ..Default::default() };
    let mut host = Host::new(bus, cfg);
    block_on(host.enumerate(5)).unwrap();
    let r = block_on(host.bulk_out(1, &[1, 2, 3]));
    assert_eq!(r, Err(XferError::Timeout));
}

fn enumerated(kind: DevKind, hs: bool) -> Host<LineBus> {
    let bus = LineBus::new(Device::bulk_loopback(hs), kind);
    let mut host = Host::new(bus, HostCfg { hs_capable: hs, ..Default::default() });
    block_on(host.enumerate(5)).expect("enumeration");
    host
}

#[test]
fn feature_phase_runs_clean_at_full_and_high_speed() {
    for (kind, hs) in [(DevKind::Fs, false), (DevKind::HsCapable, true)] {
        let mut host = enumerated(kind, hs);
        block_on(usb::e2e::feature_phase(&mut host)).unwrap_or_else(|e| panic!("hs={hs}: {e}"));
        block_on(host.run(2_000_000_000));
        host.bus.wire.chk.finish(host.bus.now());
        assert!(host.bus.violations().is_empty(), "hs={hs}: {}", fmt_viol(&host.bus.wire.chk));
        assert!(host.stat_nak > 0 && host.stat_stall >= 2 && host.stat_halt == 3 && host.stat_ctl_w >= 171 && host.stat_intr == 3, "hs={hs}");
        assert!(host.stat_iso_out == 4 && host.stat_iso_in == 4);
        if hs {
            assert!(host.stat_ping > 0 && host.stat_nyet > 0, "ping {} nyet {}", host.stat_ping, host.stat_nyet);
        } else {
            assert!(host.stat_ping == 0 && host.stat_nyet == 0, "PING and NYET exist at high speed only");
        }
    }
}

#[test]
fn suspend_resume_remote_wakeup_and_reset_from_high_speed_are_clean_and_checked() {
    for (kind, hs) in [(DevKind::Fs, false), (DevKind::HsCapable, true)] {
        let mut host = enumerated(kind, hs);
        let s = block_on(usb::e2e::suspend_phase(&mut host, 5, hs)).unwrap_or_else(|e| panic!("hs={hs}: {e}"));
        block_on(host.run(2_000_000_000));
        host.bus.wire.chk.finish(host.bus.now());
        assert!(host.bus.violations().is_empty(), "hs={hs}: {}", fmt_viol(&host.bus.wire.chk));
        // rules L17 - L20 ran on generated signalling: the host resume, the device's wake K, the host's takeover
        let c = &host.bus.wire.chk;
        assert_eq!((c.resumes_host, c.resumes_dev), (2, 1), "hs={hs}: {s}");
        assert_eq!((host.stat_suspend, host.stat_resume, host.stat_wakeup), (2, 2, 1));
        assert_eq!(host.bus.speed(), if hs { Speed::Hs } else { Speed::Fs });
        eprintln!("hs={hs}: {s}");
    }
}

/// Each resume rule fails on generated traffic with its own ID (and nothing else).
#[test]
fn resume_defects_are_caught_by_their_own_rule() {
    use usb::Rule;
    type Tweak = fn(&mut Host<LineBus>);
    let cases: [(&str, Rule, Tweak); 5] = [
        ("SOFs restart on a new frame grid after the resume", Rule::SofInterval, |h| h.cfg.sof_lock = false),
        ("host K of 15 ms", Rule::ResumeHost, |h| h.cfg.resume_ps = 15_000_000_000),
        ("device K of 0.5 ms", Rule::ResumeDevice, |h| h.bus.wake_len = 500_000_000),
        ("device K after 4 ms of idle", Rule::WakeIdle, |h| h.bus.wake_idle = 4_000_000_000),
        ("host addresses the device 2 ms after the resume", Rule::ResumeRecovery, |h| h.cfg.resume_recovery_ps = 2_000_000_000),
    ];
    for (what, want, tweak) in cases {
        for (kind, hs) in [(DevKind::Fs, false), (DevKind::HsCapable, true)] {
            let mut host = enumerated(kind, hs);
            tweak(&mut host);
            block_on(usb::e2e::suspend_phase(&mut host, 5, hs)).unwrap_or_else(|e| panic!("{what} hs={hs}: {e}"));
            block_on(host.run(2_000_000_000));
            host.bus.wire.chk.finish(host.bus.now());
            assert_eq!(host.bus.wire.chk.rules(), vec![want], "{what} hs={hs}: {}", fmt_viol(&host.bus.wire.chk));
        }
    }
}
