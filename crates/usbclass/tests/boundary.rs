// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary vectors the single-field sweeps cannot reach (a change of structure rather than of a byte): each says what the checker
//! must answer for an input right at a limit.

mod common;
use common::*;
use usbclass::cdc::{AcmFn, creq, func, fsub};
use usbclass::walk::{T_CS_INTERFACE, T_ENDPOINT, T_INTERFACE};
use usbclass::xfer::{Ev, Rate};

fn acm() -> Vec<u8> {
    cfg_of(AcmFn::new(), Rate::Hs)
}

#[test]
fn acm_notification_lengths() {
    let c = acm();
    // exactly the 8 header bytes, wLength 0: clean
    assert!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x01, 0, 0, 0, 0, 0, 0]) }]).is_empty());
    // one byte more than wLength says
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x01, 0, 0, 0, 0, 0, 0, 0]) }]), vec!["CDC-5"]);
    // one byte fewer than the header
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x01, 0, 0, 0, 0, 0]) }]), vec!["CDC-5"]);
    // every defined code is accepted, the first undefined one is not
    for code in [0x00u8, 0x01, 0x08, 0x09, 0x28, 0x29] {
        assert!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, code, 0, 0, 0, 0, 0, 0]) }]).is_empty(), "{code:#x}");
    }
    for code in [0x02u8, 0x0A, 0x21, 0x2C, 0x60, 0xFF] {
        assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, code, 0, 0, 0, 0, 0, 0]) }]), vec!["CDC-5"], "{code:#x}");
    }
    // the code is byte 1, not byte 2
    assert!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x00, 0xFF, 0, 0, 0, 0, 0]) }]).is_empty());
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x30, 0x00, 0, 0, 0, 0, 0]) }]), vec!["CDC-5"]);
    // bmRequestType A1h only
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0x21, 0x00, 0, 0, 0, 0, 0, 0]) }]), vec!["CDC-5"]);
}

#[test]
fn acm_serial_state_fields() {
    let c = acm();
    let ss = |w_value: u16, w_index: u16, bits: u16| {
        let mut v = vec![0xA1, 0x20];
        v.extend_from_slice(&w_value.to_le_bytes());
        v.extend_from_slice(&w_index.to_le_bytes());
        v.extend_from_slice(&[2, 0]);
        v.extend_from_slice(&bits.to_le_bytes());
        v
    };
    assert!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(ss(0, 0, 0x007F)) }]).is_empty());
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(ss(1, 0, 0)) }]), vec!["ACM-7"]);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(ss(0, 1, 0)) }]), vec!["ACM-7"]);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(ss(0, 0, 0x0080)) }]), vec!["ACM-7"]);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(ss(0, 0, 0x8000)) }]), vec!["ACM-7"]);
    // wLength 3 is a well-formed notification but not a SERIAL_STATE
    let mut v = ss(0, 0, 0);
    v[6] = 3;
    v.push(0);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(v) }]), vec!["ACM-7"]);
}

fn without_notification_endpoint(caps: u8) -> Vec<u8> {
    let mut v = cfg_of(AcmFn { caps, ..AcmFn::new() }, Rate::Hs);
    let at = find(&v, T_ENDPOINT, None, 0);
    remove(&mut v, at);
    let i = find(&v, T_INTERFACE, None, 0);
    v[i + 4] = 0;
    v
}

#[test]
fn acm_notification_endpoint_by_capabilities() {
    // D0 (comm feature), D2 (break) do not need a notification element; D1 and D3 do
    assert!(cfg_ids(&without_notification_endpoint(0x01)).is_empty());
    assert!(cfg_ids(&without_notification_endpoint(0x04)).is_empty());
    assert_eq!(cfg_ids(&without_notification_endpoint(0x02)), vec!["ACM-2"]);
    assert_eq!(cfg_ids(&without_notification_endpoint(0x08)), vec!["ACM-2"]);
    assert_eq!(cfg_ids(&without_notification_endpoint(0x0A)), vec!["ACM-2"]);
}

#[test]
fn acm_descriptor_lengths() {
    // an Abstract Control Management descriptor with one byte too many
    let mut v = acm();
    let at = find(&v, T_CS_INTERFACE, Some(fsub::ACM), 0);
    remove(&mut v, at);
    insert(&mut v, at, &func(fsub::ACM, &[2, 0]));
    let i = find(&v, T_INTERFACE, None, 0);
    let _ = i;
    assert_eq!(cfg_ids(&v), vec!["ACM-1"]);
    // a Call Management descriptor with one byte too many
    let mut v = acm();
    let at = find(&v, T_CS_INTERFACE, Some(fsub::CALL_MGMT), 0);
    remove(&mut v, at);
    insert(&mut v, at, &func(fsub::CALL_MGMT, &[0, 1, 0]));
    assert_eq!(cfg_ids(&v), vec!["ACM-1"]);
    // a header of 6 bytes, and a first descriptor that is not the header
    let mut v = acm();
    let at = find(&v, T_CS_INTERFACE, Some(fsub::HEADER), 0);
    remove(&mut v, at);
    insert(&mut v, at, &func(fsub::HEADER, &[0x10, 0x01, 0]));
    assert_eq!(cfg_ids(&v), vec!["CDC-1"]);
    let mut v = acm();
    let at = find(&v, T_CS_INTERFACE, Some(fsub::HEADER), 0);
    remove(&mut v, at);
    let at2 = find(&v, T_CS_INTERFACE, Some(fsub::UNION), 0);
    insert(&mut v, at2 + 5, &func(fsub::HEADER, &[0x10, 0x01]));
    assert_eq!(cfg_ids(&v), vec!["CDC-1"]);
    let _ = creq::SEND_BREAK;
}

#[test]
fn ncm_device_numbers_cannot_hang_or_overflow() {
    use usbclass::dev::Function;
    use usbclass::net::{NetFn, NtbParams, build_ntb, parse_ntb};
    // remainder >= divisor: the builder terminates, the parameters are a violation
    let t = build_ntb(false, 0, &[vec![0; 60]], 4, 9, 4, false);
    assert!(!t.is_empty());
    let t = build_ntb(true, 0, &[vec![0; 60]], 0, 5, 0, false);
    assert!(!t.is_empty());
    let mut p = NtbParams::model();
    p.in_rem = p.in_div;
    let ev = Ev::Ctl { s: usb::desc::Setup::new(0xA1, 0x80, 0, 0, 28), out: vec![], res: Ok(p.bytes()) };
    assert_eq!(ev_ids(&cfg_of(NetFn::new(true), Rate::Hs), &[ev]), vec!["NCM-2"]);
    // a bulk endpoint with wMaxPacketSize 0 on the data interface
    let mut v = cfg_of(NetFn::new(true), Rate::Hs);
    let at = find(&v, T_ENDPOINT, None, 1);
    v[at + 4] = 0;
    v[at + 5] = 0;
    assert_eq!(cfg_ids(&v), vec!["ECM-2"]);
    // mps 0 and mps 1 on the data endpoints: ECM-2 for 0, and the session refuses 0 and does not hang on 1
    for mps in [0u8, 1] {
        let mut v = cfg_of(NetFn::new(true), Rate::Hs);
        for n in [1, 2] {
            let at = find(&v, T_ENDPOINT, None, n);
            v[at + 4] = mps;
            v[at + 5] = 0;
        }
        let ids = cfg_ids(&v);
        assert_eq!(ids == vec!["ECM-2"], mps == 0, "mps {mps}: {ids:?}");
        let mut p = usbclass::mon::Checked::new(usbclass::dev::LoopPipe::new(NetFn::new(true), Rate::Hs));
        p.p.cfg = v;
        let r = usb::link::block_on(usbclass::net::net_session(&mut p, &usbclass::net::NetRun::default()));
        if mps == 0 {
            assert!(r.is_err());
        }
    }
    // datagram index + length near u32::MAX in an NTB32
    let mut t = build_ntb(true, 0, &[vec![0; 60]], 4, 2, 4, false);
    t.splice(32..36, 0xFFFF_FFF0u32.to_le_bytes()).for_each(drop);
    t.splice(36..40, 0x20u32.to_le_bytes()).for_each(drop);
    let n = parse_ntb(&t, 4096, 4, 2, 4);
    assert!(!n.issues.is_empty());
    // the device model skips it without panicking
    let mut f = NetFn::new(true);
    f.set_alt(1, 1);
    let _ = f.bulk_out(2, 0, &t);
}

#[test]
fn device_and_host_numbers_cannot_overflow() {
    use usbclass::msc::{Cbw, Csw};
    use usbclass::msc_dev::BotFn;
    use usbclass::scsi;
    use usbclass::uvc::UvcFn;
    // UVC: a frame descriptor of 0xFFFF x 0xFFFF with 0xFF bits per pixel and a probe with dwMaxVideoFrameSize 0xFFFFFFFF
    let mut v = cfg_of(UvcFn::new(false), Rate::Hs);
    let at = find(&v, T_CS_INTERFACE, Some(5), 0);
    for k in [5, 6, 7, 8] {
        v[at + k] = 0xFF;
    }
    let f = find(&v, T_CS_INTERFACE, Some(4), 0);
    v[f + 21] = 0xFF;
    let _ = cfg_ids(&v);
    let mut p = usbclass::uvc::Probe { format: 1, frame: 1, interval: UvcFn::INTERVAL, max_frame: u32::MAX, max_payload: u32::MAX, hint: 1 }.bytes(34);
    p.truncate(34);
    let evs = [Ev::Ctl { s: usb::desc::Setup::new(0xA1, 0x81, 0x0100, 1, 34), out: vec![], res: Ok(p) }];
    let _ = ev_ids(&v, &evs);
    // MSC: a WRITE(16) / READ(16) at the top of the LBA space and a Data-Out / Data-In of the announced length
    let cfg = cfg_of(BotFn::new(1), Rate::Hs);
    for dir_in in [false, true] {
        let cdb = scsi::cdb_rw16(!dir_in, u64::MAX - 1, 3);
        let cbw = Cbw::new(7, 1536, dir_in, 0, &cdb);
        let mut evs = vec![Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) }];
        if dir_in {
            evs.push(Ev::BulkIn { ep: 0x81, sid: 0, max: 1536, res: Ok(vec![0; 1536]) });
        } else {
            evs.push(Ev::BulkOut { ep: 1, sid: 0, data: vec![0; 1536], zlp: false, res: Ok(()) });
        }
        evs.push(Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 7, residue: 0, status: 0 }.bytes()) });
        let _ = ev_ids(&cfg, &evs);
    }
    // a CBW whose dCBWDataTransferLength is 0xFFFFFFFF with a huge residue
    let cbw = Cbw::new(8, u32::MAX, true, 0, &scsi::cdb_tur());
    let evs = [Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) }, Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 8, residue: u32::MAX, status: 1 }.bytes()) }];
    let _ = ev_ids(&cfg, &evs);
}

#[test]
fn hid_parser_is_bounded() {
    use usbclass::hid::{Issue, MAX_REPORT_BITS, MAX_USAGES, parse_report};
    let base = |size: &[u8], count: &[u8]| {
        let mut d = vec![0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01];
        d.extend_from_slice(size);
        d.extend_from_slice(count);
        d.extend_from_slice(&[0x81, 0x02, 0xC0]);
        d
    };
    // Report Size 0 and 33, a huge Report Count: an Issue and no field kept
    for (s, c) in [(&[0x75u8, 0x00][..], &[0x95u8, 0x08][..]), (&[0x75, 33][..], &[0x95, 1][..]), (&[0x75, 0x08][..], &[0x97, 0xFF, 0xFF, 0xFF, 0xFF][..])] {
        let p = parse_report(&base(s, c));
        assert!(p.issues.iter().any(|i| matches!(i, Issue::Globals(_))), "{s:?} {c:?}");
        assert!(p.fields.is_empty());
    }
    // an overlong report
    let p = parse_report(&base(&[0x75, 0x20], &[0x96, 0xFF, 0x7F]));
    assert!(p.issues.iter().any(|i| matches!(i, Issue::Globals(_))));
    assert!(p.bits.values().all(|b| u64::from(*b) <= MAX_REPORT_BITS));
    // a usage range 0..0xFFFFFFFF repeated by many fields keeps at most MAX_USAGES usages
    let mut d = vec![0x05, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01];
    for _ in 0..64 {
        d.extend_from_slice(&[0x19, 0x00, 0x2A, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x02]);
    }
    d.push(0xC0);
    let p = parse_report(&d);
    assert!(p.fields.iter().map(|f| f.usages.len()).sum::<usize>() <= MAX_USAGES);
    // random bytes never panic
    let mut r = usbclass::bytes::Prng::new(9);
    for n in 0..300 {
        let _ = parse_report(&r.bytes(n));
    }
}
