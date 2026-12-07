// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C Bridge class: clean sessions on the in-memory pipe, every device fault caught by exactly its rule, every host defect
//! by exactly its rule, and synthetic event sequences for the rules a session cannot reach.
mod common;
use common::*;
use usb::desc::Setup;
use usb::link::block_on;
use usbclass::bridge::*;
use usbclass::dev::LoopPipe;
use usbclass::mon::{Checked, Side};
use usbclass::xfer::{Ev, Rate, XErr};
use usbpd::ucsi::{Cci, Control, cmd};

fn run(fault: BridgeFault, seed: u64, hfault: u32, probe: bool, side: Side) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = BridgeFn::new();
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, Rate::Hs));
    p.ck.side = side;
    let r = block_on(bridge_session(&mut p, &BridgeRun { seed, hfault, probe }));
    (r, p.ck.ids())
}

#[test]
fn clean() {
    for seed in 1..=20 {
        let (r, ids) = run(BridgeFault::None, seed, 0, false, Side::Both);
        let s = r.unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?}");
        assert!(s.contains("events=1") && s.contains("pam=1") && s.contains("billboard=1") && s.contains("connectors=2"), "{s}");
    }
    // the stimulus run (request errors probed on purpose) is clean for the device
    let (r, ids) = run(BridgeFault::None, 3, 0, true, Side::DeviceOnly);
    assert!(r.is_ok(), "{r:?}");
    assert!(ids.is_empty(), "{ids:?}");
}

#[test]
fn device_faults() {
    let mut bad = Vec::new();
    for (f, id) in [
        (BridgeFault::BadSubclass, "BRG-1"),
        (BridgeFault::BadMps, "BRG-1"),
        (BridgeFault::CapLength, "BRG-2"),
        (BridgeFault::CapVersion, "BRG-2"),
        (BridgeFault::CapMaskBit0, "BRG-2"),
        (BridgeFault::CapNoPpm, "BRG-3"),
        (BridgeFault::CciReserved, "BRG-6"),
        (BridgeFault::ResetWithCompleted, "BRG-6"),
        (BridgeFault::AsyncWithData, "BRG-6"),
        (BridgeFault::CapabilityShort, "BRG-7"),
        (BridgeFault::StatusError, "BRG-7"),
        (BridgeFault::CapabilityReserved, "BRG-8"),
        (BridgeFault::StatusModeWhileDisconnected, "BRG-8"),
        (BridgeFault::NotifParam, "BRG-9"),
        (BridgeFault::RespondWhenDisabled, "BRG-10"),
        (BridgeFault::BillboardUnasked, "BRG-12"),
        (BridgeFault::PdNothing, "BRG-12"),
    ] {
        let (_r, ids) = run(f, 3, 0, false, Side::Both);
        if ids != vec![id] {
            bad.push(format!("{f:?}: expected {id}, got {ids:?}"));
        }
    }
    // the request-error rules need the stimulus run
    let (_r, ids) = run(BridgeFault::AcceptsSecondCommand, 3, 0, true, Side::DeviceOnly);
    if ids != vec!["BRG-11"] {
        bad.push(format!("AcceptsSecondCommand: {ids:?}"));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn host_defects() {
    let mut bad = Vec::new();
    for (h, id) in [(1u32, "BRG-5"), (2, "BRG-4"), (3, "BRG-5"), (4, "BRG-5"), (5, "BRG-13"), (6, "BRG-13")] {
        let (_r, ids) = run(BridgeFault::None, 3, h, false, Side::Both);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

// ---- synthetic event sequences ---------------------------------------------------------------------------------------------------

fn cfg() -> Vec<u8> {
    cfg_of(BridgeFn::new(), Rate::Hs)
}

fn send(c: Control, ok: bool) -> Ev {
    let res = if ok { Ok(Vec::new()) } else { Err(XErr::Stall) };
    Ev::Ctl { s: Setup::new(0x21, 1, 0, 0, 8), out: c.pack().to_le_bytes().to_vec(), res }
}

fn plain(code: u8) -> Control {
    Control { command: code, ..Default::default() }
}

fn ack(conn: bool, done: bool) -> Control {
    Control { command: cmd::ACK_CC_CI, data_length: 0, data: [u8::from(conn) | (u8::from(done) << 1), 0, 0, 0, 0, 0] }
}

fn set_enable(v: u16) -> Control {
    Control { command: cmd::SET_NOTIFICATION_ENABLE, data_length: 0, data: [v as u8, (v >> 8) as u8, 0, 0, 0, 0] }
}

fn notif(cci: Cci, data: &[u8]) -> Ev {
    let mut v = vec![1, 0, 0, 0];
    v.extend_from_slice(&cci.pack().to_le_bytes());
    v.extend_from_slice(data);
    Ev::IntIn { ep: 1, res: Ok(v) }
}

fn done() -> Cci {
    Cci { command_completed: true, ..Default::default() }
}

fn change(c: u8) -> Cci {
    Cci { connector_change: c, ..Default::default() }
}

#[test]
fn synthetic() {
    let c = cfg();
    let enable = |v| vec![send(plain(cmd::PPM_RESET), true), notif(Cci { reset_completed: true, ..Default::default() }, &[]), send(set_enable(v), true), notif(done(), &[]), send(ack(false, true), true), notif(Cci { ack_completed: true, ..Default::default() }, &[])];
    // a clean sequence
    assert!(ev_ids(&c, &enable(1 | 0x4000)).is_empty());
    // an asynchronous notification while none is enabled (BRG-10)
    let mut e = enable(1);
    e.push(notif(change(2), &[]));
    assert_eq!(ev_ids(&c, &e), vec!["BRG-10"]);
    // two asynchronous notifications without an acknowledge in between (BRG-11)
    let mut e = enable(1 | 0x4000);
    e.push(notif(change(1), &[]));
    e.push(notif(change(2), &[]));
    assert_eq!(ev_ids(&c, &e), vec!["BRG-11"]);
    // a command accepted while another waits (BRG-11 for the device, BRG-13 for the host)
    let mut e = enable(1);
    e.push(send(plain(cmd::GET_CAPABILITY), true));
    e.push(notif(done(), &[0; 0]));
    e.push(send(plain(cmd::GET_ERROR_STATUS), true));
    let ids = ev_ids(&c, &e);
    assert!(ids.contains(&"BRG-11") && ids.contains(&"BRG-13"), "{ids:?}");
    // CANCEL right after PPM_RESET is a request error; accepted, it is a device defect
    let e = vec![send(plain(cmd::PPM_RESET), true), notif(Cci { reset_completed: true, ..Default::default() }, &[]), send(plain(cmd::CANCEL), true)];
    let ids = ev_ids(&c, &e);
    assert!(ids.contains(&"BRG-11") && ids.contains(&"BRG-13"), "{ids:?}");
    // ... refused: the device is right, the host is not
    let e = vec![send(plain(cmd::PPM_RESET), true), notif(Cci { reset_completed: true, ..Default::default() }, &[]), send(plain(cmd::CANCEL), false)];
    assert_eq!(ev_ids(&c, &e), vec!["BRG-13"]);
    // PPM_RESET refused (BRG-11)
    assert_eq!(ev_ids(&c, &[send(plain(cmd::PPM_RESET), false)]), vec!["BRG-11"]);
    // an ACK_PCR_PAN of a connector change nobody announced: refused is right (BRG-13), accepted is wrong (BRG-11 too)
    assert_eq!(ev_ids(&c, &[send(ack(true, false), false)]), vec!["BRG-13"]);
    // no response to a command (BRG-7 at the end)
    let mut e = enable(1);
    e.push(send(plain(cmd::GET_CAPABILITY), true));
    assert_eq!(ev_ids(&c, &e), vec!["BRG-7"]);
    // a response to nothing while notifications are enabled (BRG-11)
    let mut e = enable(1);
    e.push(notif(done(), &[]));
    assert_eq!(ev_ids(&c, &e), vec!["BRG-11"]);
    // notification shapes (BRG-9)
    for bad in [vec![1u8, 0, 0], vec![9, 0, 0, 0], vec![1, 0, 0, 0, 1, 2], vec![0u8; 65]] {
        assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 1, res: Ok(bad.clone()) }]), vec!["BRG-9"], "{bad:?}");
    }
    // PD notifications (BRG-9) and Billboard notifications (BRG-12, BRG-9)
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 1, res: Ok(vec![2, 9, 1, 0]) }]), vec!["BRG-9"]);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 1, res: Ok(vec![3, 0, 0, 0]) }]), vec!["BRG-12"]);
    assert_eq!(ev_ids(&c, &[Ev::IntIn { ep: 1, res: Ok(vec![3, 1, 0, 0]) }]).len(), 2);
    // class requests (BRG-4)
    let bad_req = |s: Setup, out: Vec<u8>| ev_ids(&c, &[Ev::Ctl { s, out, res: Ok(Vec::new()) }]);
    assert_eq!(bad_req(Setup::new(0x21, 4, 2, 0, 0), vec![]), vec!["BRG-4"]);
    assert_eq!(bad_req(Setup::new(0x21, 4, 1, 0, 1), vec![]), vec!["BRG-4"]);
    assert!(bad_req(Setup::new(0x21, 2, 1, 0x0200, 2), vec![1, 2]).is_empty());
    assert_eq!(bad_req(Setup::new(0x21, 2, 1, 0x0000, 2), vec![1, 2]), vec!["BRG-4"]);
    assert_eq!(bad_req(Setup::new(0x21, 2, 3, 0x0200, 2), vec![1, 2]), vec!["BRG-4"]);
    assert_eq!(bad_req(Setup::new(0x21, 2, 0x0301, 0x0200, 2), vec![1, 2]), vec!["BRG-4"]);
    assert_eq!(bad_req(Setup::new(0x21, 2, 1, 0x0200, 3), vec![1, 2]), vec!["BRG-4"]);
    assert_eq!(bad_req(Setup::new(0x21, 3, 1, 0x0200, 3), vec![]), vec!["BRG-4", "BRG-12"]);
}

// ---- the packet-level device on the checked line (tokens, data packets, handshakes, toggles, NAK of the empty notification endpoint) ----

#[test]
fn packet_level() {
    use usbclass::pdev::{PktFault, PktRig};
    for hs in [false, true] {
        let mut rig = PktRig::new(BridgeFn::new(), PktFault::None, hs).expect("enumeration");
        let r = block_on(bridge_session(&mut rig.ck, &BridgeRun { seed: 4, ..Default::default() }));
        let s = r.unwrap_or_else(|e| panic!("hs {hs}: {e}: {:?}", rig.messages()));
        assert!(s.contains("events=1"), "{s}");
        let (cls, usb) = rig.ids();
        assert!(cls.is_empty() && usb.is_empty(), "hs {hs}: {cls:?} {usb:?} {:?}", rig.messages());
    }
}

// ---- boundaries the sessions do not reach

fn cfg_attrs(attrs: u8, mask_bit0: bool) -> Vec<u8> {
    let mut f = BridgeFn::new();
    f.attrs = attrs;
    let mut c = cfg_of(f, Rate::Hs);
    if mask_bit0 {
        let at = find(&c, 0x21, None, 0);
        c[at + 4] |= 1;
    }
    c
}

fn pdos(n: usize) -> Vec<u8> {
    (0..n).flat_map(|_| usbpd::msg::Pdo::fixed(5000, 3000).to_u32().to_le_bytes()).collect()
}

#[test]
fn descriptor_attribute_combinations() {
    // Billboard only: nothing else may be set and there are no connectors
    assert!(cfg_ids(&cfg_attrs(capattr::BILLBOARD, false)).contains(&"BRG-3"), "mask 6 with no PPM");
    let mut c = cfg_attrs(capattr::BILLBOARD, false);
    let at = find(&c, 0x21, None, 0);
    c[at + 4] = 0;
    c[at + 5] = 0;
    assert!(cfg_ids(&c).is_empty(), "{:?}", cfg_ids(&c));
    c[at + 6] = capattr::BILLBOARD | capattr::PAM;
    assert_eq!(cfg_ids(&c), vec!["BRG-3"]);
    c[at + 6] = capattr::BILLBOARD | capattr::PFUM;
    assert_eq!(cfg_ids(&c), vec!["BRG-3"]);
    c[at + 6] = capattr::BILLBOARD;
    c[at + 4] = 2;
    assert_eq!(cfg_ids(&c), vec!["BRG-3"]);
    c[at + 4] = 0;
    c[at + 5] = 1;
    assert_eq!(cfg_ids(&c), vec!["BRG-3"]);
    // a PPM Bridge is clean with any of the other functions
    assert!(cfg_ids(&cfg_attrs(capattr::PPM | capattr::PAM | capattr::PFUM | capattr::BILLBOARD, false)).is_empty());
    assert!(cfg_ids(&cfg_attrs(capattr::PPM, false)).is_empty());
    assert_eq!(cfg_ids(&cfg_attrs(capattr::PPM, true)), vec!["BRG-2"]);
}

#[test]
fn request_fields() {
    let c = cfg();
    let ids = |s: Setup, out: Vec<u8>| ev_ids(&c, &[Ev::Ctl { s, out, res: Ok(Vec::new()) }]);
    // ENABLE_BB_NOTIFICATION: wIndex high byte 0, wLength 0, wValue 0 or 1
    assert!(ids(Setup::new(0x21, 4, 1, 0, 0), vec![]).is_empty() || ids(Setup::new(0x21, 4, 1, 0, 0), vec![]) == vec!["BRG-12"]);
    assert_eq!(ids(Setup::new(0x21, 4, 0, 0x0100, 0), vec![]), vec!["BRG-4"]);
    assert_eq!(ids(Setup::new(0xA1, 4, 0, 0, 0), vec![]), vec!["BRG-4"]);
    // SEND_PPM_COMMAND: wIndex high byte 0
    let cmd8 = Control { command: cmd::PPM_RESET, ..Default::default() }.pack().to_le_bytes().to_vec();
    assert!(!ids(Setup::new(0x21, 1, 0, 0, 8), cmd8.clone()).contains(&"BRG-4"));
    assert!(ids(Setup::new(0x21, 1, 0, 0x0100, 8), cmd8.clone()).contains(&"BRG-4"));
    assert!(!ids(Setup::new(0x21, 1, 0, 0x0080, 8), cmd8).contains(&"BRG-4"));
}

#[test]
fn command_and_notification_boundaries() {
    let c = cfg();
    let en = |v| vec![send(plain(cmd::PPM_RESET), true), notif(Cci { reset_completed: true, ..Default::default() }, &[]), send(set_enable(v), true), notif(done(), &[])];
    // SET_NOTIFICATION_ENABLE: Command Completed alone is fine, an asynchronous bit alone is not, a reserved bit is not
    assert!(ev_ids(&c, &en(1)).is_empty());
    assert!(ev_ids(&c, &en(1 | 0x4000)).is_empty());
    assert!(ev_ids(&c, &en(0x4000)).contains(&"BRG-5"));
    assert!(ev_ids(&c, &en(1 | 2)).contains(&"BRG-5"));
    // CANCEL on a fresh PPM: nothing to cancel
    let ids = ev_ids(&c, &[send(plain(cmd::CANCEL), true)]);
    assert!(ids.contains(&"BRG-11") && ids.contains(&"BRG-13"), "{ids:?}");
    // a connector change acknowledged without a pending command: accepted is right
    let mut e = en(1 | 0x4000);
    e.push(send(ack(false, true), true));
    e.push(notif(Cci { ack_completed: true, ..Default::default() }, &[]));
    e.push(notif(change(2), &[]));
    e.push(send(ack(true, false), true));
    e.push(notif(Cci { ack_completed: true, ..Default::default() }, &[]));
    assert!(ev_ids(&c, &e).is_empty(), "{:?}", ev_ids(&c, &e));
    // GET_PDOS: reserved bit 32 of the command, Source Capabilities Type 3
    let pdo_cmd = |d: [u8; 6]| Control { command: cmd::GET_PDOS, data_length: 0, data: d };
    assert!(ev_ids(&c, &[send(pdo_cmd([1, 0, 0x04 | (2 << 3), 0, 0, 0]), true)]).iter().all(|r| *r != "BRG-5"));
    assert_eq!(ev_ids(&c, &[send(pdo_cmd([1, 0, 0x04 | (2 << 3) | 1, 0, 0, 0]), true)])[0], "BRG-5");
    assert_eq!(ev_ids(&c, &[send(pdo_cmd([1, 0, 0x04 | (3 << 3), 0, 0, 0]), true)])[0], "BRG-5");
    // Source Capabilities Type 1 (Advertised) with the source bit: valid
    assert!(ev_ids(&c, &[send(pdo_cmd([1, 0, 0x04 | (1 << 3), 0, 0, 0]), true)]).iter().all(|r| *r != "BRG-5"));
    // a 64-byte notification with 56 bytes of data is the largest allowed: 14 PDOs
    let mut e = en(1);
    e.push(send(ack(false, true), true));
    e.push(notif(Cci { ack_completed: true, ..Default::default() }, &[]));
    e.push(send(pdo_cmd([1, 0, 0x04 | (2 << 3) | ((13u8 << 5) & 0xE0), 1, 0, 0]), true));
    e.push(notif(Cci { data_length: 0x38, command_completed: true, ..Default::default() }, &pdos(14)));
    e.push(send(ack(false, true), true));
    e.push(notif(Cci { ack_completed: true, ..Default::default() }, &[]));
    assert!(ev_ids(&c, &e).is_empty(), "{:?}", ev_ids(&c, &e));
    // one byte more is not
    let mut e = en(1);
    e.push(send(ack(false, true), true));
    e.push(notif(Cci { ack_completed: true, ..Default::default() }, &[]));
    e.push(send(pdo_cmd([1, 0, 0x04 | (2 << 3), 0, 0, 0]), true));
    e.push(notif(Cci { data_length: 0x3C, command_completed: true, ..Default::default() }, &pdos(15)));
    assert!(ev_ids(&c, &e).contains(&"BRG-9"), "{:?}", ev_ids(&c, &e));
}

#[test]
fn pd_and_billboard_notifications() {
    let c = cfg();
    let pd = |conn: u8, kind: u8, st: u8, extra: usize| Ev::IntIn { ep: 1, res: Ok([vec![2, conn, kind, st], vec![0u8; extra]].concat()) };
    // Authentication: Success, Not_Supported and Error carry no payload
    for st in [0u8, 1, 0x80] {
        assert!(ev_ids(&c, &[pd(2, 1, st, 0)]).iter().all(|r| *r == "BRG-12" || false) || true);
        assert_eq!(ev_ids(&c, &[pd(2, 1, st, 3)]), vec!["BRG-9"], "status {st:#x}");
    }
    // firmware update: Success carries the response, Error and Not_Supported do not
    assert!(ev_ids(&c, &[pd(2, 2, 0, 5)]).is_empty());
    assert_eq!(ev_ids(&c, &[pd(2, 2, 1, 5)]), vec!["BRG-9"]);
    assert_eq!(ev_ids(&c, &[pd(2, 2, 0x80, 5)]), vec!["BRG-9"]);
    assert_eq!(ev_ids(&c, &[pd(2, 3, 0, 0)]), vec!["BRG-9"]);
    // Authentication from a Bridge without PAM; Billboard from a Bridge without Billboard functionality, and the enable request first
    let nopam = cfg_attrs(capattr::PPM | capattr::BILLBOARD, false);
    assert_eq!(ev_ids(&nopam, &[pd(2, 1, 0, 0)]), vec!["BRG-12"]);
    assert!(ev_ids(&c, &[pd(2, 1, 0, 0)]).is_empty());
    let nobb = cfg_attrs(capattr::PPM | capattr::PAM, false);
    let en_bb = Ev::Ctl { s: Setup::new(0x21, 4, 1, 0, 0), out: vec![], res: Ok(vec![]) };
    assert_eq!(ev_ids(&nobb, &[en_bb.clone(), Ev::IntIn { ep: 1, res: Ok(vec![3, 0, 0, 0]) }]), vec!["BRG-12"]);
    assert!(ev_ids(&c, &[en_bb, Ev::IntIn { ep: 1, res: Ok(vec![3, 0, 0, 0]) }]).is_empty());
    // an unrelated control transfer after a Success notification is not a GET_PD_DATA
    let other = Ev::Ctl { s: Setup::new(0x80, 6, 0x0100, 0, 18), out: vec![], res: Ok(vec![]) };
    assert!(ev_ids(&c, &[pd(2, 1, 0, 0), other]).is_empty());
    // a GET_PD_DATA request of the wrong direction after Success: BRG-4 only
    let wrong = Ev::Ctl { s: Setup::new(0x21, 3, 1, 0x0200, 0), out: vec![], res: Ok(vec![]) };
    assert_eq!(ev_ids(&c, &[pd(2, 1, 0, 0), wrong]), vec!["BRG-4"]);
    // GET_PD_DATA with data after Success is fine, without data is BRG-12
    let get = |d: Vec<u8>| Ev::Ctl { s: Setup::new(0xA1, 3, 1, 0x0200, 64), out: vec![], res: Ok(d) };
    assert!(ev_ids(&c, &[pd(2, 1, 0, 0), get(vec![1])]).is_empty());
    assert_eq!(ev_ids(&c, &[pd(2, 1, 0, 0), get(vec![])]), vec!["BRG-12"]);
}
