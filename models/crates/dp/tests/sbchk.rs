// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband message rules (DP-B1 .. DP-B12): the clean exchange of the E2E, each rule against its defect, and the exact limits (two outstanding requests, the 4 s wait, the
//! broadcast header, the buffer start, the first ps).

mod sb_neg;

use dp::Rule;
use dp::mst::{SbHeader, packets};
use dp::sbchk::{DOWN_REP, DOWN_REQ, IRQ_VECTOR, IRQ_VECTOR_ESI0, SbChk, UP_REQ, UP_REP};
use dp::sbdev::{SbDev, SbFault, program, request_packets};
use dp::sbmsg::{Req as M, Rep, Ack, id};
use sb_neg::{MS, drive, link};

fn ids(c: &SbChk) -> Vec<&'static str> {
    let mut v: Vec<&str> = c.viol.iter().map(|(r, _)| r.id()).collect();
    v.dedup();
    v
}

#[test]
fn the_e2e_exchange_is_clean_and_uses_every_message() {
    let mut l = link(SbFault::None);
    drive(&mut l);
    l.finish();
    assert!(l.chk.viol.is_empty(), "{:?}", l.chk.viol.iter().map(|v| format!("{} {}", v.rule.id(), v.msg)).collect::<Vec<_>>());
    let s = &l.chk.sb;
    // every down request of Table 2-206 that is not an up request or QUERY_STREAM_ENCRYPTION_STATUS (HDCP, Appendix I) and the three up requests
    for i in [id::GET_VERSION, id::LINK_ADDRESS, id::ENUM_PATH_RESOURCES, id::ALLOCATE_PAYLOAD, id::QUERY_PAYLOAD, id::CLEAR_PAYLOAD_ID_TABLE, id::REMOTE_DPCD_READ, id::REMOTE_DPCD_WRITE, id::REMOTE_I2C_READ, id::REMOTE_I2C_WRITE, id::POWER_UP_PHY, id::POWER_DOWN_PHY, id::CONNECTION_STATUS_NOTIFY, id::RESOURCE_STATUS_NOTIFY, id::SINK_EVENT_NOTIFY] {
        assert!(s.by_id.get(&i).is_some_and(|n| *n >= 1), "{i:02x} never sent");
    }
    assert_eq!(s.up_requests, 3);
    assert_eq!(s.requests, s.replies, "every request is answered");
    assert!(s.naks >= 1, "QUERY_PAYLOAD of an unallocated payload is NAKed");
    assert_eq!(s.max_outstanding, 2);
    assert_eq!(l.sink.sb.ups, 3);
    assert_eq!(l.sink.sb.up_replies, 3);
}

#[test]
fn each_defect_is_its_own_rule() {
    for r in [Rule::SbRequestFormat, Rule::SbReserved, Rule::SbParameters, Rule::SbReplyFormat, Rule::SbPairing, Rule::SbNakReason, Rule::SbAckContent, Rule::SbVersion, Rule::SbRouting, Rule::SbOutstanding, Rule::SbBufferStart, Rule::SbReadyClear] {
        assert_eq!(sb_neg::neg(r), [r].into_iter().collect(), "{}", r.id());
    }
}

#[test]
fn device_defects_with_other_messages() {
    // a reserved bit in a reply, the available PBN above the full PBN, a reply to POWER_DOWN_PHY with a reserved bit: each is a different rule
    let run = |f: SbFault, r: &M| {
        let mut l = link(f);
        sb_neg::ask(&mut l, r, false);
        l.finish();
        l.chk.rules()
    };
    assert_eq!(run(SbFault::ReservedBit, &M::PowerDown { port: 1 }), [Rule::SbReserved].into_iter().collect());
    assert_eq!(run(SbFault::AvailAboveFull, &M::EnumPath { port: 1 }), [Rule::SbAckContent].into_iter().collect());
    assert!(run(SbFault::None, &M::PowerDown { port: 1 }).is_empty());
}

// ---- the limits at the exact picosecond ------------------------------------------------------------------------------------------------

fn pkt_of(r: &M, msn: bool) -> Vec<u8> {
    request_packets(r, msn).remove(0)
}

fn send(c: &mut SbChk, t: u64, p: &[u8]) {
    for (i, ch) in p.chunks(16).enumerate() {
        c.write(t, DOWN_REQ + 16 * i as u32, ch);
    }
}

#[test]
fn two_requests_may_be_outstanding_a_third_may_not() {
    let mut c = SbChk::new();
    send(&mut c, 0, &pkt_of(&M::EnumPath { port: 1 }, false));
    send(&mut c, 1, &pkt_of(&M::EnumPath { port: 1 }, true));
    assert!(c.viol.is_empty());
    send(&mut c, 2, &pkt_of(&M::EnumPath { port: 1 }, false));
    assert_eq!(ids(&c), ["DP-B10"]);
    assert_eq!(c.max_outstanding, 3);
}

#[test]
fn requests_to_two_devices_do_not_count_together() {
    let mut c = SbChk::new();
    let h2 = SbHeader { lct: 2, lcr: 2, rad: vec![1], broadcast: false, path: false, smt: true, emt: true, msn: false };
    for i in 0..2u64 {
        send(&mut c, i, &pkt_of(&M::LinkAddress, i == 1));
        send(&mut c, 10 + i, &packets(&h2, &M::LinkAddress.encode()).remove(0));
    }
    assert!(c.viol.is_empty(), "{:?}", c.viol);
}

#[test]
fn the_4_second_wait_frees_the_slot_to_the_picosecond() {
    const S4: u64 = 4000 * MS;
    // the last packet of the first request is complete at t = 0; a third request at exactly 4 s finds it timed out, 1 ps earlier it does not
    for (dt, want) in [(S4 - 1, true), (S4, false), (S4 + 1, false)] {
        let mut c = SbChk::new();
        send(&mut c, 0, &pkt_of(&M::EnumPath { port: 1 }, false));
        send(&mut c, 5, &pkt_of(&M::EnumPath { port: 1 }, true));
        send(&mut c, dt, &pkt_of(&M::EnumPath { port: 1 }, false));
        assert_eq!(c.viol.iter().any(|v| v.0 == Rule::SbOutstanding), want, "third request {dt} ps after the first");
    }
    // a request nobody answered is a violation at the end of a run that lasted 4 s, and not before
    for (end, want) in [(S4 - 1, false), (S4, true)] {
        let mut c = SbChk::new();
        send(&mut c, 0, &pkt_of(&M::LinkAddress, false));
        c.end(end);
        assert_eq!(c.viol.iter().any(|v| v.0 == Rule::SbPairing), want, "run ends {end} ps after the request");
    }
}

#[test]
fn broadcast_messages_have_lct_1_and_lcr_6() {
    let h = |lct: u8, lcr: u8| SbHeader { lct, lcr, rad: vec![0; usize::from(lct.max(1)) - 1], broadcast: true, path: true, smt: true, emt: true, msn: false };
    let go = |lct: u8, lcr: u8| {
        let mut c = SbChk::new();
        for p in packets(&h(lct, lcr), &M::ClearTable.encode()) {
            send(&mut c, 0, &p);
        }
        c.viol.iter().any(|v| v.0 == Rule::SbRouting)
    };
    assert!(!go(1, 6));
    for (lct, lcr) in [(1, 5), (1, 7), (2, 6), (1, 0), (1, 15)] {
        assert!(go(lct, lcr), "LCT {lct} LCR {lcr}");
    }
}

#[test]
fn routing_bits_of_every_kind() {
    let go = |m: &M, broadcast: bool, path: bool, base: u32| {
        let mut c = SbChk::new();
        let h = SbHeader { lct: 1, lcr: if broadcast { 6 } else { 1 }, rad: vec![], broadcast, path, smt: true, emt: true, msn: false };
        for p in packets(&h, &m.encode()) {
            c.write(0, base, &p);
        }
        c.viol.iter().any(|v| v.0 == Rule::SbRouting)
    };
    // ENUM_PATH_RESOURCES: path, not broadcast; LINK_ADDRESS: node; ALLOCATE_PAYLOAD: path or node; CLEAR_PAYLOAD_ID_TABLE: path broadcast
    assert!(!go(&M::EnumPath { port: 1 }, false, true, DOWN_REQ));
    assert!(go(&M::EnumPath { port: 1 }, false, false, DOWN_REQ));
    assert!(!go(&M::LinkAddress, false, false, DOWN_REQ));
    assert!(go(&M::LinkAddress, false, true, DOWN_REQ));
    assert!(!go(&M::Alloc { port: 1, vcpi: 1, pbn: 1, sinks: vec![] }, false, true, DOWN_REQ));
    assert!(!go(&M::Alloc { port: 1, vcpi: 1, pbn: 1, sinks: vec![] }, false, false, DOWN_REQ));
    assert!(!go(&M::ClearTable, true, true, DOWN_REQ));
    assert!(go(&M::ClearTable, true, false, DOWN_REQ));
    assert!(go(&M::ClearTable, false, true, DOWN_REQ));
    // up requests are written by the DPRX into UP_REQ: a down-buffer write of CONNECTION_STATUS_NOTIFY is misrouted
    let c = M::ConnStatus { port: 1, guid: [0; 16], legacy: false, dp: true, msg_cap: false, input: false, peer: 3 };
    assert!(go(&c, true, false, DOWN_REQ));
}

#[test]
fn the_buffer_start_and_the_consecutive_writes() {
    // a packet of two bursts (17 .. 32 bytes) and one of three
    let p2 = pkt_of(&M::DpcdWrite { port: 1, addr: 0x600, data: vec![1; 12] }, false);
    assert!((17..=32).contains(&p2.len()), "{}", p2.len());
    let p3 = pkt_of(&M::DpcdWrite { port: 1, addr: 0x600, data: vec![1; 30] }, false);
    assert!(p3.len() > 32 && p3.len() <= 48);
    let go = |p: &[u8], offs: &[u32]| {
        let mut c = SbChk::new();
        for (i, ch) in p.chunks(16).enumerate() {
            c.write(0, DOWN_REQ + offs[i], ch);
        }
        c.viol.iter().filter(|v| v.0 == Rule::SbBufferStart).count()
    };
    assert_eq!(go(&p2, &[0, 16]), 0);
    assert_eq!(go(&p3, &[0, 16, 32]), 0);
    assert_eq!(go(&p2, &[16, 32]), 1, "the first byte not at the start");
    assert_eq!(go(&p2, &[0, 32]), 1, "a gap behind the first burst");
    assert_eq!(go(&p2, &[0, 0]), 1, "a burst that goes back");
    assert_eq!(go(&p3, &[0, 16, 48]), 1, "a gap behind the second burst");
    // a second packet starts at the start again: written behind the first one it is a violation
    let mut c = SbChk::new();
    for ch in p2.chunks(16) {
        c.write(0, DOWN_REQ, ch);
    }
    assert!(c.viol.iter().any(|v| v.0 == Rule::SbBufferStart));
    // UP_REP has its own start
    let mut c = SbChk::new();
    c.write(0, UP_REP + 16, &dp::sbdev::up_ack_packets(id::CONNECTION_STATUS_NOTIFY, false)[0]);
    assert!(c.viol.iter().any(|v| v.0 == Rule::SbBufferStart));
    let mut c = SbChk::new();
    c.write(0, UP_REP, &dp::sbdev::up_ack_packets(id::CONNECTION_STATUS_NOTIFY, false)[0]);
    assert!(c.viol.iter().all(|v| v.0 != Rule::SbBufferStart), "{:?}", c.viol);
}

#[test]
fn the_ready_bit_is_cleared_after_every_message() {
    // a DOWN_REP message read and the DOWN_REP_MSG_RDY bit cleared through either register: clean; the next message read without a clear: B12
    let rep = |msn| SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn };
    let reply = packets(&rep(false), &Rep::Ack { rid: id::ENUM_PATH_RESOURCES, data: Ack::EnumPath { port: 1, fec: true, full: 2520, avail: 2520 } }.encode()).remove(0);
    for reg in [IRQ_VECTOR, IRQ_VECTOR_ESI0] {
        let mut c = SbChk::new();
        c.write(0, DOWN_REQ, &pkt_of(&M::EnumPath { port: 1 }, false));
        c.read(1, DOWN_REP, &reply);
        c.write(2, reg, &[0x10]);
        c.end(3);
        assert!(c.viol.is_empty(), "{reg:#x}: {:?}", c.viol);
    }
    let mut c = SbChk::new();
    c.write(0, DOWN_REQ, &pkt_of(&M::EnumPath { port: 1 }, false));
    c.write(0, DOWN_REQ, &pkt_of(&M::EnumPath { port: 1 }, true));
    c.read(1, DOWN_REP, &reply);
    c.read(2, DOWN_REP, &reply);
    assert_eq!(ids(&c), ["DP-B12"]);
    // clearing the wrong bit (the UP_REQ one) does not count
    let mut c = SbChk::new();
    c.write(0, DOWN_REQ, &pkt_of(&M::EnumPath { port: 1 }, false));
    c.read(1, DOWN_REP, &reply);
    c.write(2, IRQ_VECTOR_ESI0, &[0x20]);
    c.end(3);
    assert_eq!(ids(&c), ["DP-B12"]);
    // a run cut short (a fault run that stopped after its settle time) does not judge the clear that had not come yet; the same sequence at the end of a complete run does
    let mut c = SbChk::new();
    c.write(0, DOWN_REQ, &pkt_of(&M::EnumPath { port: 1 }, false));
    c.read(1, DOWN_REP, &reply);
    c.cut = true;
    c.end(3);
    assert!(c.viol.is_empty(), "{:?}", c.viol);
    // an up request is read from UP_REQ and cleared with bit 5
    let up = packets(&SbHeader { lct: 1, lcr: 6, rad: vec![], broadcast: true, path: false, smt: true, emt: true, msn: false }, &M::SinkEvent { port: 1, guid: [0; 16], event: 1 }.encode()).remove(0);
    let mut c = SbChk::new();
    c.read(0, UP_REQ, &up);
    c.write(1, IRQ_VECTOR_ESI0, &[0x20]);
    c.end(2);
    assert!(c.viol.is_empty(), "{:?}", c.viol);
}

#[test]
fn a_reply_waits_for_the_oldest_request_of_its_identifier() {
    let mut c = SbChk::new();
    c.write(0, DOWN_REQ, &pkt_of(&M::GetVersion { port: 0 }, false));
    // a reply to ENUM_PATH_RESOURCES while only GET_MESSAGE_TRANSACTION_VERSION waits
    let r = Rep::Ack { rid: id::ENUM_PATH_RESOURCES, data: Ack::EnumPath { port: 1, fec: false, full: 1, avail: 1 } };
    let h = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
    c.read(1, DOWN_REP, &packets(&h, &r.encode()).remove(0));
    assert_eq!(ids(&c), ["DP-B5"]);
}

#[test]
fn the_nak_reason_table() {
    use dp::sbmsg::nak::*;
    let go = |rid: u8, req: &M, reason: u8| {
        let mut c = SbChk::new();
        c.write(0, DOWN_REQ, &pkt_of(req, false));
        let r = Rep::Nak { rid, guid: [7; 16], reason, data: 0, i2c: Some((1, 1)) };
        let h = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
        c.read(1, DOWN_REP, &packets(&h, &r.encode()).remove(0));
        c.viol.iter().any(|v| v.0 == Rule::SbNakReason)
    };
    let alloc = M::Alloc { port: 1, vcpi: 1, pbn: 10, sinks: vec![] };
    let dpcd = M::DpcdRead { port: 1, addr: 0, n: 1 };
    let i2c = M::I2cWrite { port: 1, dev: 0x37, data: vec![] };
    let enm = M::EnumPath { port: 1 };
    for reason in [WRITE_FAILURE, INVALID_RAD, CRC_FAILURE, BAD_PARAM, DEFER] {
        assert!(!go(id::LINK_ADDRESS, &M::LinkAddress, reason), "{reason:02x} for LINK_ADDRESS");
    }
    assert!(!go(id::ALLOCATE_PAYLOAD, &alloc, NO_RESOURCES) && !go(id::ALLOCATE_PAYLOAD, &alloc, ALLOCATE_FAIL) && !go(id::ALLOCATE_PAYLOAD, &alloc, LINK_FAILURE));
    assert!(go(id::LINK_ADDRESS, &M::LinkAddress, NO_RESOURCES) && go(id::ENUM_PATH_RESOURCES, &enm, ALLOCATE_FAIL) && go(id::ENUM_PATH_RESOURCES, &enm, NO_RESOURCES));
    assert!(!go(id::ENUM_PATH_RESOURCES, &enm, LINK_FAILURE) && go(id::LINK_ADDRESS, &M::LinkAddress, LINK_FAILURE));
    assert!(!go(id::REMOTE_DPCD_READ, &dpcd, DPCD_FAIL) && go(id::REMOTE_DPCD_READ, &dpcd, I2C_NAK) && go(id::ALLOCATE_PAYLOAD, &alloc, DPCD_FAIL));
    assert!(!go(id::REMOTE_I2C_WRITE, &i2c, I2C_NAK) && go(id::REMOTE_I2C_WRITE, &i2c, DPCD_FAIL));
    assert!(go(id::LINK_ADDRESS, &M::LinkAddress, 0) && go(id::LINK_ADDRESS, &M::LinkAddress, 0x0b), "reasons 00h and 0Bh are not defined");
}

#[test]
fn the_version_rule_follows_the_revision_of_the_device() {
    let mut d = SbDev::default();
    for (v, ok) in [(0u8, false), (1, false), (2, true), (3, true)] {
        d.version = v;
        let mut c = SbChk::new();
        c.write(0, DOWN_REQ, &pkt_of(&M::GetVersion { port: 0 }, false));
        let r = d.execute(&M::GetVersion { port: 0 });
        let h = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
        c.read(1, DOWN_REP, &packets(&h, &r.encode()).remove(0));
        assert_eq!(c.viol.is_empty(), ok, "version {v:02x}");
    }
}

#[test]
fn link_address_replies_are_checked_port_by_port() {
    let go = |edit: &dyn Fn(&mut Vec<dp::sbmsg::PortInfo>)| {
        let mut d = SbDev::default();
        let Rep::Ack { rid, data: Ack::LinkAddress { guid, mut ports } } = d.execute(&M::LinkAddress) else { panic!("no ACK") };
        edit(&mut ports);
        let mut c = SbChk::new();
        c.write(0, DOWN_REQ, &pkt_of(&M::LinkAddress, false));
        let h = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
        for p in packets(&h, &Rep::Ack { rid, data: Ack::LinkAddress { guid, ports } }.encode()) {
            c.read(1, DOWN_REP, &p);
        }
        c.viol.iter().map(|v| v.0).collect::<std::collections::BTreeSet<_>>()
    };
    assert!(go(&|_| {}).is_empty());
    assert_eq!(go(&|p| p[2].port = 1), [Rule::SbAckContent].into_iter().collect(), "a port twice");
    assert_eq!(go(&|p| p[3].out.as_mut().unwrap().dpcd_rev = 0x14), [Rule::SbAckContent].into_iter().collect(), "DPCD_Revision for a port with no device");
    assert_eq!(go(&|p| p[2].out.as_mut().unwrap().dpcd_rev = 0x11), [Rule::SbAckContent].into_iter().collect(), "a peer GUID below DPCD r1.2");
    assert_eq!(go(&|p| p[1].peer = 7), [Rule::SbAckContent].into_iter().collect(), "Peer_Device_Type 111b");
    assert!(go(&|p| p[3].out.as_mut().unwrap().peer_guid = [0; 16]).is_empty());
}

#[test]
fn the_sideband_device_answers_every_request_kind() {
    let mut d = SbDev::default();
    let ok = |r: Rep| matches!(r, Rep::Ack { .. });
    assert!(ok(d.execute(&M::GetVersion { port: 0 })));
    assert!(ok(d.execute(&M::EnumPath { port: 1 })));
    // a port with no device: BAD_PARAM
    assert!(matches!(d.execute(&M::EnumPath { port: 3 }), Rep::Nak { reason: 4, .. }));
    // the receiver capability field is read only
    assert!(matches!(d.execute(&M::DpcdWrite { port: 1, addr: 0x10, data: vec![1] }), Rep::Nak { reason: 8, .. }));
    assert!(ok(d.execute(&M::DpcdWrite { port: 1, addr: 0x600, data: vec![2] })));
    // the EDID: offset write then read
    let Rep::Ack { data: Ack::I2cRead { data, .. }, .. } = d.execute(&M::I2cRead { port: 1, writes: vec![dp::sbmsg::I2cWr { dev: 0x50, data: vec![8], no_stop: true, delay: 0 }], dev: 0x50, n: 4 }) else { panic!("no ACK") };
    assert_eq!(data.len(), 4);
    assert!(matches!(d.execute(&M::I2cRead { port: 1, writes: vec![], dev: 0x44, n: 1 }), Rep::Nak { reason: 9, i2c: Some((1, 1)), .. }));
    // payload table: PBN per slot 20, 63 slots
    assert_eq!(d.pbn(), (1260, 1260));
    assert!(ok(d.execute(&M::Alloc { port: 1, vcpi: 1, pbn: 400, sinks: vec![] })));
    assert_eq!(d.pbn(), (1260, 860));
    assert!(matches!(d.execute(&M::Alloc { port: 1, vcpi: 2, pbn: 900, sinks: vec![] }), Rep::Nak { reason: 7, .. }), "43 more slots do not fit (20 + 45 > 63)");
    assert!(ok(d.execute(&M::Alloc { port: 1, vcpi: 1, pbn: 0, sinks: vec![] })));
    assert_eq!(d.pbn(), (1260, 1260));
    let _ = program();
}
