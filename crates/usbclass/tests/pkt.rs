// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The class device models at packet level: every class session runs against a [`PktDev`] behind the checked model-to-model line (the
//! USB 2.0 host model, tokens, data, handshakes, toggles) at full and high speed. The USB 2.0 protocol checker and the class checker
//! stay silent for the clean device; the packetisation rules (PKT-1 .. PKT-5) are each reported by their own defect alone.

mod common;
use common::Blob;
use usb::desc::Setup;
use usb::link::block_on;
use usbclass::cdc::AcmFn;
use usbclass::hid::HidFn;
use usbclass::inst::{BbFn, SicFn, TmcFn, tmc_dev_dep_out, tmc_header};
use usbclass::msc_dev::BotFn;
use usbclass::net::NetFn;
use usbclass::pdev::{PktFault, PktRig};
use usbclass::prog::{Cls, RunOpts, run};
use usbclass::uac::{UacFn, Ver as UacVer};
use usbclass::uvc::UvcFn;
use usbclass::xfer::{Pipe, XErr};

fn session<F: usbclass::dev::Function + 'static>(f: F, cls: Cls, hs: bool, seed: u64, hfault: u32, fault: PktFault) -> (Result<String, String>, Vec<&'static str>, Vec<&'static str>) {
    let mut rig = PktRig::new(f, fault, hs).expect("enumeration");
    let r = block_on(run(cls, &mut rig.ck, &RunOpts { seed, flags: 0, hfault }));
    let (c, u) = rig.ids();
    if std::env::var_os("PKT_DEBUG").is_some() {
        eprintln!("{:#?}", rig.messages());
    }
    (r, c, u)
}

#[track_caller]
fn clean<F: usbclass::dev::Function + 'static>(name: &str, mk: impl Fn() -> F, cls: Cls, seeds: u64) {
    clean_at(name, mk, cls, seeds, &[false, true]);
}

#[track_caller]
fn clean_at<F: usbclass::dev::Function + 'static>(name: &str, mk: impl Fn() -> F, cls: Cls, seeds: u64, speeds: &[bool]) {
    for &hs in speeds {
        for seed in 1..=seeds {
            let (r, c, u) = session(mk(), cls, hs, seed, 0, PktFault::None);
            assert!(r.is_ok(), "{name} hs {hs} seed {seed}: {r:?}");
            assert!(c.is_empty(), "{name} hs {hs} seed {seed}: class rules {c:?}");
            assert!(u.is_empty(), "{name} hs {hs} seed {seed}: USB rules {u:?}");
        }
    }
}

#[test]
fn acm_at_packet_level() {
    clean("acm", AcmFn::new, Cls::Acm, 3);
}

#[test]
fn bulk_only_at_packet_level() {
    clean("msc", || BotFn::new(5), Cls::Msc, 3);
}

#[test]
fn hid_at_packet_level() {
    clean("hid", HidFn::new, Cls::Hid, 3);
}

#[test]
fn ethernet_at_packet_level() {
    clean("ecm", || NetFn::new(false), Cls::Ecm, 3);
    clean("ncm", || NetFn::new(true), Cls::Ncm, 3);
}

#[test]
fn video_at_packet_level() {
    // the model's payloads (256 bytes) are high-speed ones
    clean_at("uvc iso", || UvcFn::new(false), Cls::Uvc, 2, &[true]);
    clean_at("uvc bulk", || UvcFn::new(true), Cls::Uvc, 2, &[true]);
}

#[test]
fn audio_at_packet_level() {
    for ver in [UacVer::V1, UacVer::V2, UacVer::V3] {
        for hs in [false, true] {
            for seed in 1..=3 {
                let (r, c, u) = audio(ver, hs, false, false, 0, seed);
                assert!(r.is_ok() && c.is_empty() && u.is_empty(), "{ver:?} hs {hs} seed {seed}: {r:?} {c:?} {u:?}");
            }
        }
    }
}

#[test]
fn instrument_billboard_and_image_at_packet_level() {
    clean("tmc", TmcFn::new, Cls::Tmc, 4);
    clean("sic", SicFn::new, Cls::Sic, 1);
    clean("bb", BbFn::new, Cls::Bb, 1);
}

// ---- PKT-1: a control read ends with a short packet --------------------------------------------------------------------------------

#[test]
fn a_control_read_of_a_multiple_of_the_packet_size_ends_with_a_zero_length_packet() {
    for (fault, want) in [(PktFault::None, vec![]), (PktFault::NoCtlZlp, vec!["PKT-1"])] {
        let mut rig = PktRig::new(Blob, fault, false).expect("enumeration");
        // wLength 128 for 64 bytes of data: the data stage ends with a zero-length packet (9.4.3)
        let r = block_on(rig.ck.control(Setup::new(0xC0, 1, 0, 0, 128), &[]));
        let (c, u) = rig.ids();
        if fault == PktFault::None {
            assert_eq!(r.as_ref().map(Vec::len), Ok(64), "{r:?}");
        } else {
            assert!(r.is_err(), "{r:?}");
        }
        assert_eq!(c, want, "{fault:?}");
        assert!(u.is_empty(), "{u:?}");
        // wLength 64: the host stops after one packet, nothing is due
        let mut rig = PktRig::new(Blob, fault, false).expect("enumeration");
        let r = block_on(rig.ck.control(Setup::new(0xC0, 1, 0, 0, 64), &[]));
        let (c, _u) = rig.ids();
        assert_eq!(r.as_ref().map(Vec::len), Ok(64));
        assert!(c.is_empty(), "{c:?}");
    }
}

// ---- PKT-2, PKT-3: USBTMC Bulk-IN --------------------------------------------------------------------------------------------------

/// A DEV_DEP_MSG_OUT of `n` bytes and the request for the response; the device echoes the message, so the Bulk-IN transfer is 12 + n
/// bytes (padded to 4).
fn tmc_exchange(fault: PktFault, n: usize) -> (Result<Vec<u8>, XErr>, Vec<&'static str>, Vec<&'static str>) {
    let mut rig = PktRig::new(TmcFn::new(), fault, false).expect("enumeration");
    let msg: Vec<u8> = (0..n).map(|i| b'a' + (i % 26) as u8).collect();
    block_on(rig.ck.bulk_out(1, 0, &tmc_dev_dep_out(1, &msg, true), true)).expect("DEV_DEP_MSG_OUT");
    block_on(rig.ck.bulk_out(1, 0, &tmc_header(2, 2, 256, 0, 0), true)).expect("REQUEST_DEV_DEP_MSG_IN");
    let r = block_on(rig.ck.bulk_in(1, 0, 512));
    let (c, u) = rig.ids();
    (r, c, u)
}

#[test]
fn a_usbtmc_response_of_a_multiple_of_the_packet_size_is_ended_by_a_zero_length_packet() {
    // 52 message bytes: 12 + 52 = 64 bytes = one full-speed packet
    let (r, c, u) = tmc_exchange(PktFault::None, 52);
    assert_eq!(r.as_ref().map(Vec::len), Ok(64), "{r:?}");
    assert!(c.is_empty() && u.is_empty(), "{c:?} {u:?}");
    // 116 bytes: 128 = two packets
    let (r, c, u) = tmc_exchange(PktFault::None, 116);
    assert_eq!(r.as_ref().map(Vec::len), Ok(128), "{r:?}");
    assert!(c.is_empty() && u.is_empty(), "{c:?} {u:?}");
    // 5 bytes: 20 bytes, a short packet
    let (r, c, _) = tmc_exchange(PktFault::None, 5);
    assert!(r.is_ok() && c.is_empty(), "{r:?} {c:?}");
}

#[test]
fn a_usbtmc_device_that_leaves_the_transfer_open_is_pkt_2() {
    let (r, c, u) = tmc_exchange(PktFault::NoZlp, 52);
    assert!(matches!(r, Err(XErr::Nak) | Err(XErr::Timeout)), "{r:?}");
    assert_eq!(c, vec!["PKT-2"]);
    assert!(u.is_empty(), "{u:?}");
}

#[test]
fn a_usbtmc_bulk_in_without_a_request_is_naked_and_data_is_pkt_3() {
    for (fault, want) in [(PktFault::None, vec![]), (PktFault::DataWithoutRequest, vec!["PKT-3"])] {
        let mut rig = PktRig::new(TmcFn::new(), fault, false).expect("enumeration");
        let r = block_on(rig.ck.bulk_in(1, 0, 64));
        let (c, u) = rig.ids();
        if fault == PktFault::None {
            assert_eq!(r, Err(XErr::Nak));
        }
        assert_eq!(c, want, "{fault:?}");
        assert!(u.is_empty(), "{u:?}");
    }
}

// ---- PKT-4, PKT-5: audio packets ---------------------------------------------------------------------------------------------------

fn audio(ver: UacVer, hs: bool, max_only: bool, uframe: bool, hfault: u32, seed: u64) -> (Result<String, String>, Vec<&'static str>, Vec<&'static str>) {
    let mut f = UacFn::new(ver);
    f.max_only = max_only;
    f.uframe = uframe;
    f.hs = hs;
    let cls = match ver {
        UacVer::V1 => Cls::Uac1,
        UacVer::V2 => Cls::Uac2,
        UacVer::V3 => Cls::Uac3,
    };
    session(f, cls, hs, seed, hfault, PktFault::None)
}

#[test]
fn audio_packets_follow_the_service_interval() {
    for ver in [UacVer::V1, UacVer::V2, UacVer::V3] {
        for hs in [false, true] {
            for uframe in [false, true] {
                let (r, c, u) = audio(ver, hs, false, uframe, 0, 3);
                assert!(r.is_ok() && c.is_empty() && u.is_empty(), "{ver:?} hs {hs} uframe {uframe}: {r:?} {c:?} {u:?}");
            }
        }
    }
}

#[test]
fn an_endpoint_that_needs_maximum_size_packets_gets_them() {
    for ver in [UacVer::V1, UacVer::V2] {
        let (r, c, u) = audio(ver, false, true, false, 0, 3);
        assert!(r.is_ok() && c.is_empty() && u.is_empty(), "{ver:?}: {r:?} {c:?} {u:?}");
        // the host leaves a packet short: PKT-4 alone
        let (_r, c, _u) = audio(ver, false, true, false, 5, 3);
        assert_eq!(c, vec!["PKT-4"], "{ver:?}");
    }
}

#[test]
fn a_packet_two_frames_off_the_nominal_size_is_pkt_5() {
    for (hs, uframe) in [(false, false), (true, false), (true, true)] {
        let (_r, c, u) = audio(UacVer::V2, hs, false, uframe, 6, 3);
        assert_eq!(c, vec!["PKT-5"], "hs {hs} uframe {uframe}");
        assert!(u.is_empty());
    }
}
