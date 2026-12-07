// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Zero-length packet termination of bulk transfers (USB 2.0 5.8.3) and SET_INTERFACE alternate settings of any interface (9.4.10,
//! 9.1.1.5) on the host and device models over the checked line.

use usb::Rule;
use usb::desc::{Descriptors, Setup};
use usb::device::{DevFaults, Device};
use usb::host::{Host, HostCfg, XferError};
use usb::line::Speed;
use usb::link::{DevKind, LineBus, block_on};

fn host_for(hs: bool, dev: Device) -> (Host<LineBus>, usize) {
    let bus = LineBus::new(dev, if hs { DevKind::HsCapable } else { DevKind::Fs });
    let mut host = Host::new(bus, HostCfg { hs_capable: hs, ..Default::default() });
    let sp = block_on(host.enumerate(5)).expect("enumeration");
    assert_eq!(sp == Speed::Hs, hs);
    (host, if hs { 512 } else { 64 })
}

fn two_if_device(hs: bool) -> Device {
    let mut d = Descriptors::bulk_loopback(if hs { 512 } else { 64 }, hs);
    d.two_if = true;
    Device::new(d, hs)
}

fn pat(n: usize, salt: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(5).wrapping_add(salt)).collect()
}

#[test]
fn zero_length_packet_terminates_transfers_of_a_multiple_of_the_packet_size() {
    for hs in [false, true] {
        let (mut host, mps) = host_for(hs, Device::bulk_loopback(hs));
        // the loopback FIFO holds 1024 bytes: two full high-speed packets would fill it
        let sizes: Vec<usize> = if hs { vec![0, 1, mps - 1, mps, mps + 1] } else { vec![0, 1, mps - 1, mps, mps + 1, 2 * mps, 3 * mps + 7] };
        for &n in &sizes {
            let d = pat(n, 3);
            block_on(host.bulk_out_term(1, &d)).unwrap_or_else(|e| panic!("bulk OUT of {n} bytes: {e:?}"));
            let back = block_on(host.bulk_in_term(1, 4 * mps)).unwrap_or_else(|e| panic!("bulk IN of {n} bytes: {e:?}"));
            assert_eq!(back, d, "{n} bytes, hs {hs}");
        }
        // the log: one OUT and one IN record per size, the multiples of the packet size end with a zero-length packet
        assert_eq!(host.xfer_log.len(), 2 * sizes.len());
        let zl: Vec<&Vec<usize>> = host.xfer_log.iter().filter(|x| x.pkts.last() == Some(&0)).map(|x| &x.pkts).collect();
        let multiples = sizes.iter().filter(|&&n| n % mps == 0).count();
        assert_eq!(zl.len(), 2 * multiples, "OUT and IN: {zl:?}");
        assert!(usb::xfer::check(&host.xfer_log).is_empty());
        host.bus.wire.chk.finish(host.bus.wire.t + 1_000_000_000);
        assert!(host.bus.violations().is_empty(), "{:?}", host.bus.violations().first());
    }
}

#[test]
fn a_host_that_leaves_out_the_zero_length_packet_breaks_rule_x12_only() {
    let dev = Device::bulk_loopback(false);
    let bus = LineBus::new(dev, DevKind::Fs);
    let mut host = Host::new(bus, HostCfg { hs_capable: false, zlp_omit: true, ..Default::default() });
    block_on(host.enumerate(5)).expect("enumeration");
    block_on(host.bulk_out_term(1, &pat(128, 1))).expect("bulk OUT");
    let v = usb::xfer::check(&host.xfer_log);
    assert_eq!(v.iter().map(|x| x.rule).collect::<Vec<_>>(), vec![Rule::ZlpTermination], "{v:?}");
    // a transfer of 5 bytes needs none
    let (mut host, _) = host_for(false, Device::bulk_loopback(false));
    block_on(host.bulk_out_term(1, &pat(5, 1))).expect("bulk OUT");
    assert!(usb::xfer::check(&host.xfer_log).is_empty());
}

#[test]
fn a_device_that_never_ends_the_transfer_leaves_the_host_with_an_error_not_a_hang() {
    // the loopback holds the bytes of a 64-byte message but no zero-length packet: the read for a short packet NAKs until the host gives up
    let (mut host, _) = host_for(false, Device::bulk_loopback(false));
    block_on(host.bulk_out(1, &pat(64, 1))).expect("bulk OUT without termination");
    let r = block_on(host.bulk_in_term(1, 256));
    assert_eq!(r, Err(XferError::Nak));
}

#[test]
fn set_interface_names_the_interface_and_resets_only_its_toggles() {
    for hs in [false, true] {
        let (mut host, mps) = host_for(hs, two_if_device(hs));
        // two interfaces; the isochronous endpoints belong to alternate setting 1 of interface 1
        assert_eq!(host.cfg_desc[4], 2, "bNumInterfaces");
        let n_if: Vec<_> = usb::desc::parse_interfaces(&host.cfg_desc).unwrap().iter().map(|(i, a, e)| (*i, *a, e.len())).collect();
        assert_eq!(n_if, vec![(0, 0, 3), (1, 0, 0), (1, 1, 2)]);
        // toggles of the bulk endpoints advance; SET_INTERFACE of interface 1 leaves them alone
        for k in 0..3 {
            block_on(host.bulk_out(1, &pat(10 + k, 1))).unwrap();
            block_on(host.bulk_in(1, 10 + k)).unwrap();
        }
        block_on(host.set_interface_n(1, 1)).expect("SET_INTERFACE(1, 1)");
        assert_eq!(block_on(host.control(Setup::new(0x81, 10, 0, 1, 1), &[])).unwrap(), vec![1]);
        assert_eq!(block_on(host.control(Setup::new(0x81, 10, 0, 0, 1), &[])).unwrap(), vec![0]);
        for k in 0..3 {
            block_on(host.bulk_out(1, &pat(20 + k, 2))).unwrap();
            assert_eq!(block_on(host.bulk_in(1, 20 + k)).unwrap(), pat(20 + k, 2));
        }
        // the isochronous endpoints are in force now (and the endpoint table shows them)
        block_on(host.iso_out(3, &[1, 2, 3]));
        assert_eq!(block_on(host.iso_in(3)), Some(vec![1, 2, 3]));
        assert!(host.endpoints.iter().any(|e| e.number() == 3 && e.is_in()));
        // interface 0 setting 0 again: its toggles restart on both sides, the transfers go on
        block_on(host.set_interface_n(0, 0)).expect("SET_INTERFACE(0, 0)");
        block_on(host.bulk_out(1, &pat(mps, 3))).unwrap();
        assert_eq!(block_on(host.bulk_in(1, mps)).unwrap(), pat(mps, 3));
        block_on(host.set_interface_n(1, 0)).expect("SET_INTERFACE(1, 0)");
        assert!(!host.endpoints.iter().any(|e| e.number() == 3));
        // an interface that does not exist and an alternate setting that does not exist are STALLed (9.4.10)
        assert_eq!(block_on(host.set_interface_n(2, 0)), Err(XferError::Stall));
        assert_eq!(block_on(host.set_interface_n(0, 1)), Err(XferError::Stall), "interface 0 has no alternate setting 1 here");
        assert_eq!(block_on(host.set_interface_n(1, 2)), Err(XferError::Stall));
        host.bus.wire.chk.finish(host.bus.wire.t + 1_000_000_000);
        assert!(host.bus.violations().is_empty(), "hs {hs}: {:?}", host.bus.violations().first());
    }
}

/// The sequence that exposes the toggle handling of SET_INTERFACE on the bus: one OUT / IN pair, a second OUT whose data waits in the
/// FIFO, SET_INTERFACE(`iface`, `alt`), the IN of the waiting data, one more pair. Returns the rules the bus checker reported.
fn setif_run(dev: Device, iface: u8, alt: u8) -> Vec<Rule> {
    let (mut host, _) = host_for(false, dev);
    block_on(host.bulk_out(1, &pat(8, 1))).unwrap();
    block_on(host.bulk_in(1, 8)).unwrap();
    block_on(host.bulk_out(1, &pat(9, 2))).unwrap();
    block_on(host.set_interface_n(iface, alt)).expect("SET_INTERFACE");
    let _ = block_on(host.bulk_in(1, 9));
    let _ = block_on(host.bulk_out(1, &pat(10, 3)));
    let _ = block_on(host.bulk_in(1, 10));
    host.bus.wire.chk.finish(host.bus.wire.t + 1_000_000_000);
    host.bus.wire.chk.rules()
}

fn faulty(two_if: bool, f: DevFaults) -> Device {
    let mut d = if two_if { two_if_device(false) } else { Device::bulk_loopback(false) };
    d.faults = f;
    d
}

#[test]
fn a_device_that_mishandles_the_toggle_reset_of_set_interface_is_caught_by_x4() {
    let keep = DevFaults { keep_toggles_on_set_if: true, ..Default::default() };
    let all = DevFaults { reset_all_toggles_on_set_if: true, ..Default::default() };
    // two interfaces: the bulk endpoints belong to interface 0
    assert_eq!(setif_run(faulty(true, DevFaults::default()), 1, 1), vec![]);
    assert_eq!(setif_run(faulty(true, DevFaults::default()), 0, 0), vec![]);
    assert_eq!(setif_run(faulty(true, keep), 0, 0), vec![Rule::DataToggle], "the toggles of the addressed interface were not initialised");
    assert_eq!(setif_run(faulty(true, keep), 1, 1), vec![], "interface 1 has no toggled endpoint");
    assert_eq!(setif_run(faulty(true, all), 1, 1), vec![Rule::DataToggle], "the toggles of another interface were initialised");
    assert_eq!(setif_run(faulty(true, all), 0, 0), vec![]);
    // one interface with an alternate setting: SET_INTERFACE(0, 1) initialises the bulk endpoints
    assert_eq!(setif_run(faulty(false, DevFaults::default()), 0, 1), vec![]);
    assert_eq!(setif_run(faulty(false, keep), 0, 1), vec![Rule::DataToggle]);
}

#[test]
fn a_set_interface_request_of_the_wrong_form_is_d9() {
    let (mut host, _) = host_for(false, two_if_device(false));
    // bmRequestType 00H (a device request) and a data stage
    let _ = block_on(host.control(Setup::new(0x00, 11, 0, 0, 0), &[]));
    host.bus.wire.chk.finish(host.bus.wire.t + 1_000_000_000);
    assert_eq!(host.bus.wire.chk.rules(), vec![Rule::SetInterfaceRequest]);
}
