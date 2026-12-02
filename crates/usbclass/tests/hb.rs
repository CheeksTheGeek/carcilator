// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! High-bandwidth isochronous endpoints (USB 2.0 5.9.2): the UVC camera with three transactions of 1024 bytes per microframe and the UAC2
//! speaker with two, on the in-memory pipe and at packet level on the checked line (DATA2 / DATA1 / DATA0 and MDATA / DATA1 PIDs).
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::pdev::{PktFault, PktRig};
use usbclass::uac::{UacFn, UacRun, uac_session};
use usbclass::uvc::{UvcFn, UvcRun, uvc_session};
use usbclass::xfer::Rate;

#[test]
fn uvc_transfer_level() {
    for seed in 1..=6 {
        let mut p = Checked::new(LoopPipe::new(UvcFn::new_hb(), Rate::Hs));
        let r = block_on(uvc_session(&mut p, &UvcRun { seed, ..Default::default() }));
        let s = r.unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert!(s.contains("payload=3072"), "{s}");
        assert!(p.ck.ids().is_empty(), "seed {seed}: {:?}", p.ck.ids());
    }
}

#[test]
fn uvc_packet_level() {
    let mut rig = PktRig::new(UvcFn::new_hb(), PktFault::None, true).expect("enumeration");
    let r = block_on(uvc_session(&mut rig.ck, &UvcRun { seed: 2, ..Default::default() }));
    let s = r.unwrap_or_else(|e| panic!("{e}: {:?}", rig.messages()));
    assert!(s.contains("payload=3072"), "{s}");
    let (cls, usb) = rig.ids();
    assert!(cls.is_empty() && usb.is_empty(), "{cls:?} {usb:?} {:?}", rig.messages());
    // three transactions per payload were on the line
    assert!(rig.ck.p.host.stat_iso_in >= 12, "{}", rig.ck.p.host.stat_iso_in);
}

#[test]
fn uac_transfer_level() {
    for seed in 1..=6 {
        let mut p = Checked::new(LoopPipe::new(UacFn::new_hb(), Rate::Hs));
        let r = block_on(uac_session(&mut p, &UacRun { seed, ..Default::default() }));
        let s = r.unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert!(s.contains("rate=3072000"), "{s}");
        assert!(p.ck.ids().is_empty(), "seed {seed}: {:?}", p.ck.ids());
    }
}

#[test]
fn uac_packet_level() {
    let mut rig = PktRig::new(UacFn::new_hb(), PktFault::None, true).expect("enumeration");
    let r = block_on(uac_session(&mut rig.ck, &UacRun { seed: 2, ..Default::default() }));
    let s = r.unwrap_or_else(|e| panic!("{e}: {:?}", rig.messages()));
    assert!(s.contains("rate=3072000"), "{s}");
    let (cls, usb) = rig.ids();
    assert!(cls.is_empty() && usb.is_empty(), "{cls:?} {usb:?} {:?}", rig.messages());
    assert!(rig.ck.p.host.stat_iso_out >= 40, "{}", rig.ck.p.host.stat_iso_out);
}
