// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The message transaction bodies of the MST sideband channel (DP2 2.14.2, 2.14.9): known-answer encodings read off the syntax tables, round trips, and every way a body can be
//! malformed.

use dp::sbmsg::*;

const G: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

fn kat(r: Req, want: &[u8]) {
    assert_eq!(r.encode(), want, "{}", name(r.id()));
    assert_eq!(Req::parse(want), Ok(r));
}

#[test]
fn request_encodings_follow_the_syntax_tables() {
    kat(Req::GetVersion { port: 0 }, &[0x00, 0x00]);
    kat(Req::LinkAddress, &[0x01]);
    kat(Req::EnumPath { port: 1 }, &[0x10, 0x10]);
    // Table 2-215: Request_Identifier 11h, Port_Number | Number_SDP_Streams, 0 | VCPI, PBN, SDP_Stream_Sink nibbles padded to a byte
    kat(Req::Alloc { port: 1, vcpi: 1, pbn: 400, sinks: vec![] }, &[0x11, 0x10, 0x01, 0x01, 0x90]);
    kat(Req::Alloc { port: 2, vcpi: 5, pbn: 0x1234, sinks: vec![3] }, &[0x11, 0x21, 0x05, 0x12, 0x34, 0x30]);
    kat(Req::Alloc { port: 2, vcpi: 5, pbn: 0x1234, sinks: vec![3, 4, 5] }, &[0x11, 0x23, 0x05, 0x12, 0x34, 0x34, 0x50]);
    kat(Req::QueryPayload { port: 1, vcpi: 0x7f }, &[0x12, 0x10, 0x7f]);
    kat(Req::ClearTable, &[0x14]);
    kat(Req::DpcdRead { port: 1, addr: 0x00600, n: 1 }, &[0x20, 0x10, 0x06, 0x00, 0x01]);
    kat(Req::DpcdWrite { port: 2, addr: 0x12345, data: vec![0xaa, 0xbb] }, &[0x21, 0x21, 0x23, 0x45, 0x02, 0xaa, 0xbb]);
    kat(Req::I2cRead { port: 1, writes: vec![I2cWr { dev: 0x50, data: vec![0], no_stop: true, delay: 3 }], dev: 0x50, n: 16 }, &[0x22, 0x11, 0x50, 0x01, 0x00, 0x13, 0x50, 0x10]);
    kat(Req::I2cRead { port: 3, writes: vec![], dev: 0x37, n: 2 }, &[0x22, 0x30, 0x37, 0x02]);
    kat(Req::I2cWrite { port: 1, dev: 0x37, data: vec![0x51, 0x82] }, &[0x23, 0x10, 0x37, 0x02, 0x51, 0x82]);
    kat(Req::PowerUp { port: 4 }, &[0x24, 0x40]);
    kat(Req::PowerDown { port: 4 }, &[0x25, 0x40]);
    // Table 2-217: port, GUID, then zero | Legacy | DP plug | Messaging | Input | Peer_Device_Type
    let mut c = vec![0x02, 0x30];
    c.extend_from_slice(&G);
    c.push(0x23);
    kat(Req::ConnStatus { port: 3, guid: G, legacy: false, dp: true, msg_cap: false, input: false, peer: 3 }, &c);
    let mut c = vec![0x13, 0x10];
    c.extend_from_slice(&G);
    c.extend_from_slice(&[0x01, 0x2c]);
    kat(Req::ResStatus { port: 1, guid: G, avail: 300 }, &c);
    let mut c = vec![0x30, 0x10];
    c.extend_from_slice(&G);
    c.extend_from_slice(&[0x00, 0x05]);
    kat(Req::SinkEvent { port: 1, guid: G, event: 5 }, &c);
}

#[test]
fn every_request_round_trips() {
    let reqs = vec![
        Req::GetVersion { port: 15 },
        Req::LinkAddress,
        Req::ConnStatus { port: 9, guid: G, legacy: true, dp: true, msg_cap: true, input: true, peer: 4 },
        Req::EnumPath { port: 7 },
        Req::Alloc { port: 8, vcpi: 63, pbn: 0xffff, sinks: vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] },
        Req::QueryPayload { port: 2, vcpi: 1 },
        Req::ResStatus { port: 3, guid: G, avail: 0 },
        Req::ClearTable,
        Req::DpcdRead { port: 1, addr: 0xfffff, n: 255 },
        Req::DpcdWrite { port: 1, addr: 0, data: (0..200).collect() },
        Req::I2cRead { port: 2, writes: vec![I2cWr { dev: 0x50, data: vec![1, 2], no_stop: false, delay: 15 }, I2cWr { dev: 0x51, data: vec![], no_stop: true, delay: 0 }, I2cWr { dev: 0x52, data: vec![9; 5], no_stop: true, delay: 7 }], dev: 0x7f, n: 0 },
        Req::I2cWrite { port: 1, dev: 0x7f, data: vec![] },
        Req::PowerUp { port: 0 },
        Req::PowerDown { port: 15 },
        Req::SinkEvent { port: 1, guid: G, event: 0x1f },
        Req::StreamEnc([1, 2, 3, 4, 5, 6, 7, 8, 0x04]),
    ];
    let ids: std::collections::BTreeSet<u8> = reqs.iter().map(|r| r.id()).collect();
    assert_eq!(ids.len(), 16, "one of every Request_Identifier of Table 2-206");
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), id::ALL.to_vec());
    for r in reqs {
        assert_eq!(Req::parse(&r.encode()), Ok(r.clone()), "{r:?}");
    }
}

#[test]
fn malformed_requests_are_told_apart() {
    assert_eq!(Req::parse(&[]), Err(Bad::Empty));
    assert_eq!(Req::parse(&[0x81, 0x10]), Err(Bad::ZeroBit));
    assert_eq!(Req::parse(&[0x05]), Err(Bad::UnknownId(5)));
    assert_eq!(Req::parse(&[0x7f]), Err(Bad::UnknownId(0x7f)));
    assert!(matches!(Req::parse(&[0x20, 0x10, 0x06, 0x00]), Err(Bad::Short(_))));
    assert_eq!(Req::parse(&[0x01, 0x00]), Err(Bad::Trailing(1)));
    assert_eq!(Req::parse(&[0x10, 0x10, 0x00]), Err(Bad::Trailing(1)));
    // reserved bits: the low nibble of a Port_Number byte, the bit in front of a VCPI, the zero bit of a device identifier
    assert!(matches!(Req::parse(&[0x10, 0x11]), Err(Bad::Reserved(_))));
    assert!(matches!(Req::parse(&[0x12, 0x10, 0x80]), Err(Bad::Reserved(_))));
    assert!(matches!(Req::parse(&[0x23, 0x10, 0x80, 0x00]), Err(Bad::Reserved(_))));
    assert!(matches!(Req::parse(&[0x22, 0x14, 0x50, 0x00]), Err(Bad::Reserved(_))), "bits 3:2 of the I2C read port byte");
    // a write count that promises bytes the message does not have
    assert!(matches!(Req::parse(&[0x21, 0x10, 0x06, 0x00, 0x02, 0x01]), Err(Bad::Short(_))));
    // SDP_Stream_Sink padding
    assert!(matches!(Req::parse(&[0x11, 0x11, 0x01, 0x00, 0x10, 0x35]), Err(Bad::Reserved(_))));
    // CONNECTION_STATUS_NOTIFY: the bit in front of Legacy_Device_Plug_Status
    let mut c = vec![0x02, 0x30];
    c.extend_from_slice(&G);
    c.push(0xa3);
    assert!(matches!(Req::parse(&c), Err(Bad::Reserved(_))));
}

#[test]
fn replies_round_trip_and_have_the_table_2_211_layouts() {
    let ack = |rid, data| Rep::Ack { rid, data };
    let cases = vec![
        (ack(id::GET_VERSION, Ack::Version(2)), vec![0x00, 0x02]),
        (ack(id::ENUM_PATH_RESOURCES, Ack::EnumPath { port: 1, fec: true, full: 2520, avail: 2000 }), vec![0x10, 0x11, 0x09, 0xd8, 0x07, 0xd0]),
        (ack(id::ENUM_PATH_RESOURCES, Ack::EnumPath { port: 1, fec: false, full: 1, avail: 1 }), vec![0x10, 0x10, 0, 1, 0, 1]),
        (ack(id::ALLOCATE_PAYLOAD, Ack::Alloc { port: 1, vcpi: 1, pbn: 400 }), vec![0x11, 0x10, 0x01, 0x01, 0x90]),
        (ack(id::QUERY_PAYLOAD, Ack::Query { port: 2, pbn: 100 }), vec![0x12, 0x20, 0x00, 0x64]),
        (ack(id::CLEAR_PAYLOAD_ID_TABLE, Ack::Empty), vec![0x14]),
        (ack(id::REMOTE_DPCD_READ, Ack::DpcdRead { port: 1, data: vec![1, 2, 3] }), vec![0x20, 0x01, 0x03, 1, 2, 3]),
        (ack(id::REMOTE_DPCD_WRITE, Ack::DpcdWrite { port: 2 }), vec![0x21, 0x02]),
        (ack(id::REMOTE_I2C_READ, Ack::I2cRead { port: 1, data: vec![9] }), vec![0x22, 0x01, 0x01, 9]),
        (ack(id::REMOTE_I2C_WRITE, Ack::I2cWrite { port: 3 }), vec![0x23, 0x03]),
        (ack(id::POWER_UP_PHY, Ack::PowerUp { port: 1 }), vec![0x24, 0x10]),
        (ack(id::POWER_DOWN_PHY, Ack::PowerDown { port: 1 }), vec![0x25, 0x10]),
        (ack(id::CONNECTION_STATUS_NOTIFY, Ack::Empty), vec![0x02]),
        (ack(id::RESOURCE_STATUS_NOTIFY, Ack::Empty), vec![0x13]),
        (ack(id::SINK_EVENT_NOTIFY, Ack::Empty), vec![0x30]),
    ];
    for (r, b) in cases {
        assert_eq!(r.encode(), b, "{r:?}");
        assert_eq!(Rep::parse(&b), Ok(r));
    }
}

#[test]
fn nak_replies() {
    // Table 2-209: Reply_Type 1, identifier, GUID, Reason_For_Nak, NAK_Data
    let n = Rep::Nak { rid: id::REMOTE_DPCD_WRITE, guid: G, reason: nak::DPCD_FAIL, data: 3, i2c: None };
    let mut want = vec![0xa1];
    want.extend_from_slice(&G);
    want.extend_from_slice(&[8, 3]);
    assert_eq!(n.encode(), want);
    assert_eq!(Rep::parse(&want), Ok(n));
    // the REMOTE_I2C_READ NAK has its own layout (2.14.9.11): GUID, Port_Number, Reason, I2C_NAK_Transaction
    let n = Rep::Nak { rid: id::REMOTE_I2C_READ, guid: G, reason: nak::I2C_NAK, data: 0, i2c: Some((2, 3)) };
    let mut want = vec![0xa2];
    want.extend_from_slice(&G);
    want.extend_from_slice(&[0x20, 9, 3]);
    assert_eq!(n.encode(), want);
    assert_eq!(Rep::parse(&want), Ok(n));
    assert!(matches!(Rep::parse(&[0x81]), Err(Bad::Short(_))));
    assert_eq!(Rep::parse(&[0x85]), Err(Bad::UnknownId(5)));
}

#[test]
fn link_address_is_a_bit_stream() {
    let port = |input, peer, port, plug, out: Option<OutPort>| PortInfo { input, peer, port, msg_cap: input, dp_plug: plug, ccs: None, out };
    let o = |rev, g: u8| OutPort { legacy: false, dpcd_rev: rev, peer_guid: [g; 16], sdp_streams: 1, sdp_sinks: 2 };
    let ports = vec![port(true, 1, 0, true, None), port(false, 3, 1, true, Some(o(0x14, 0x41))), port(false, 0, 2, false, Some(OutPort { legacy: false, dpcd_rev: 0, peer_guid: [0; 16], sdp_streams: 0, sdp_sinks: 0 }))];
    let r = Rep::Ack { rid: id::LINK_ADDRESS, data: Ack::LinkAddress { guid: G, ports } };
    let b = r.encode();
    // reply type + id, GUID, number of ports, then 2 + 20 + 20 bytes
    assert_eq!(b.len(), 1 + 16 + 1 + 2 + 20 + 20);
    assert_eq!(&b[17..20], &[3, 0x90, 0xc0], "Number_Of_Ports, Input_Port 1 Peer_Device_Type 001b Port 0, Messaging + DP plug");
    assert_eq!(&b[20..24], &[0x31, 0x40, 0x14, 0x41], "port 1: DPTX, sink (011b), port 1; DP plug; DPCD_Revision; first GUID byte");
    assert_eq!(Rep::parse(&b), Ok(r));
    // a DP-to-wireless peer (101b) carries the 128-bit Current_Capabilities_Structure between the status bits and Legacy_Device_Plug_Status: not byte aligned
    let mut p = port(false, 5, 1, true, Some(o(0x14, 0x41)));
    p.ccs = Some([0xff; 16]);
    let r = Rep::Ack { rid: id::LINK_ADDRESS, data: Ack::LinkAddress { guid: G, ports: vec![p] } };
    let b = r.encode();
    assert_eq!(b.len(), 1 + 16 + 1 + 36, "8 + 2 + 128 + 6 + 8 + 128 + 8 bits");
    assert_eq!(Rep::parse(&b), Ok(r));
    // the reserved bits of a DPRX record
    let mut bad = Rep::Ack { rid: id::LINK_ADDRESS, data: Ack::LinkAddress { guid: G, ports: vec![port(true, 1, 0, true, None)] } }.encode();
    bad[19] |= 1;
    assert!(matches!(Rep::parse(&bad), Err(Bad::Reserved(_))));
}

#[test]
fn routing_of_every_request() {
    use dp::sbmsg::kind;
    // 2.14.9: ENUM_PATH_RESOURCES is a path request, CLEAR_PAYLOAD_ID_TABLE a path broadcast, CONNECTION_STATUS_NOTIFY / RESOURCE_STATUS_NOTIFY node broadcasts, ALLOCATE_PAYLOAD and the
    // POWER_xx_PHY requests path or node requests, SINK_EVENT_NOTIFY an upward broadcast
    let k = |i| kind(i).expect("defined");
    assert_eq!((k(id::ENUM_PATH_RESOURCES).broadcast, k(id::ENUM_PATH_RESOURCES).path), (false, Some(true)));
    assert_eq!((k(id::CLEAR_PAYLOAD_ID_TABLE).broadcast, k(id::CLEAR_PAYLOAD_ID_TABLE).path), (true, Some(true)));
    assert_eq!((k(id::CONNECTION_STATUS_NOTIFY).broadcast, k(id::CONNECTION_STATUS_NOTIFY).up, k(id::CONNECTION_STATUS_NOTIFY).path), (true, true, Some(false)));
    assert_eq!(k(id::ALLOCATE_PAYLOAD).path, None);
    assert_eq!(k(id::POWER_UP_PHY).path, None);
    assert!(k(id::SINK_EVENT_NOTIFY).up && k(id::SINK_EVENT_NOTIFY).broadcast);
    assert!(kind(0x7f).is_none());
    for i in id::ALL {
        assert!(kind(i).is_some(), "{i:02x}");
        assert_ne!(name(i), "unknown request");
    }
}
