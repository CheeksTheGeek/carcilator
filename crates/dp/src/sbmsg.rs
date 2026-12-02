// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Message Transaction layer of the MST sideband channel (DP2 2.14.2, 2.14.9): the request and reply bodies of every message transaction of Table 2-206 as typed values, their
//! bit-exact encoding (Tables 2-207, 2-209, 2-211, 2-215 .. 2-230, fields MSB first) and parsing. The sideband MSG layer under it (header, CRCs, packets of at most 48 bytes) is
//! `mst.rs`; the rules over a whole exchange are `sbchk.rs`, the device that answers is `sbdev.rs`.
//!
//! Not modelled: the body of QUERY_STREAM_ENCRYPTION_STATUS (Appendix I, HDCP, not in hand): its nine request bytes are carried as they are.

/// Request identifiers (Table 2-206).
pub mod id {
    pub const GET_VERSION: u8 = 0x00;
    pub const LINK_ADDRESS: u8 = 0x01;
    pub const CONNECTION_STATUS_NOTIFY: u8 = 0x02;
    pub const ENUM_PATH_RESOURCES: u8 = 0x10;
    pub const ALLOCATE_PAYLOAD: u8 = 0x11;
    pub const QUERY_PAYLOAD: u8 = 0x12;
    pub const RESOURCE_STATUS_NOTIFY: u8 = 0x13;
    pub const CLEAR_PAYLOAD_ID_TABLE: u8 = 0x14;
    pub const REMOTE_DPCD_READ: u8 = 0x20;
    pub const REMOTE_DPCD_WRITE: u8 = 0x21;
    pub const REMOTE_I2C_READ: u8 = 0x22;
    pub const REMOTE_I2C_WRITE: u8 = 0x23;
    pub const POWER_UP_PHY: u8 = 0x24;
    pub const POWER_DOWN_PHY: u8 = 0x25;
    pub const SINK_EVENT_NOTIFY: u8 = 0x30;
    pub const QUERY_STREAM_ENCRYPTION_STATUS: u8 = 0x38;
    pub const ALL: [u8; 16] = [0x00, 0x01, 0x02, 0x10, 0x11, 0x12, 0x13, 0x14, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x30, 0x38];
}

/// Reasons for NAK (Table 2-210).
pub mod nak {
    pub const WRITE_FAILURE: u8 = 1;
    pub const INVALID_RAD: u8 = 2;
    pub const CRC_FAILURE: u8 = 3;
    pub const BAD_PARAM: u8 = 4;
    pub const DEFER: u8 = 5;
    pub const LINK_FAILURE: u8 = 6;
    pub const NO_RESOURCES: u8 = 7;
    pub const DPCD_FAIL: u8 = 8;
    pub const I2C_NAK: u8 = 9;
    pub const ALLOCATE_FAIL: u8 = 10;
}

/// The name of a request identifier.
pub fn name(rid: u8) -> &'static str {
    match rid {
        id::GET_VERSION => "GET_MESSAGE_TRANSACTION_VERSION",
        id::LINK_ADDRESS => "LINK_ADDRESS",
        id::CONNECTION_STATUS_NOTIFY => "CONNECTION_STATUS_NOTIFY",
        id::ENUM_PATH_RESOURCES => "ENUM_PATH_RESOURCES",
        id::ALLOCATE_PAYLOAD => "ALLOCATE_PAYLOAD",
        id::QUERY_PAYLOAD => "QUERY_PAYLOAD",
        id::RESOURCE_STATUS_NOTIFY => "RESOURCE_STATUS_NOTIFY",
        id::CLEAR_PAYLOAD_ID_TABLE => "CLEAR_PAYLOAD_ID_TABLE",
        id::REMOTE_DPCD_READ => "REMOTE_DPCD_READ",
        id::REMOTE_DPCD_WRITE => "REMOTE_DPCD_WRITE",
        id::REMOTE_I2C_READ => "REMOTE_I2C_READ",
        id::REMOTE_I2C_WRITE => "REMOTE_I2C_WRITE",
        id::POWER_UP_PHY => "POWER_UP_PHY",
        id::POWER_DOWN_PHY => "POWER_DOWN_PHY",
        id::SINK_EVENT_NOTIFY => "SINK_EVENT_NOTIFY",
        id::QUERY_STREAM_ENCRYPTION_STATUS => "QUERY_STREAM_ENCRYPTION_STATUS",
        _ => "unknown request",
    }
}

/// How a request travels (the Path and Broadcast bits of the sideband header, DP2 2.14.9; the buffer of 2.14.4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// An up request (DPRX to DPTX, UP_REQ buffer), not a down request (DOWN_REQ buffer).
    pub up: bool,
    /// Broadcast messages are addressed to no node.
    pub broadcast: bool,
    /// The Path bit: `Some(true)` the message must be a path message, `Some(false)` a node message, `None` the specification allows both ("a path or node request").
    pub path: Option<bool>,
}

/// The routing of a request identifier: ALLOCATE_PAYLOAD, POWER_UP_PHY, POWER_DOWN_PHY are "path or node" requests, ENUM_PATH_RESOURCES a path request, CLEAR_PAYLOAD_ID_TABLE a path
/// broadcast, CONNECTION_STATUS_NOTIFY and RESOURCE_STATUS_NOTIFY node broadcasts, SINK_EVENT_NOTIFY an upward broadcast, the rest node requests.
pub fn kind(rid: u8) -> Option<Kind> {
    let k = |up, broadcast, path| Some(Kind { up, broadcast, path });
    match rid {
        id::GET_VERSION | id::LINK_ADDRESS | id::QUERY_PAYLOAD | id::REMOTE_DPCD_READ | id::REMOTE_DPCD_WRITE | id::REMOTE_I2C_READ | id::REMOTE_I2C_WRITE | id::QUERY_STREAM_ENCRYPTION_STATUS => k(false, false, Some(false)),
        id::ENUM_PATH_RESOURCES => k(false, false, Some(true)),
        id::ALLOCATE_PAYLOAD | id::POWER_UP_PHY | id::POWER_DOWN_PHY => k(false, false, None),
        id::CLEAR_PAYLOAD_ID_TABLE => k(false, true, Some(true)),
        id::CONNECTION_STATUS_NOTIFY | id::RESOURCE_STATUS_NOTIFY => k(true, true, Some(false)),
        id::SINK_EVENT_NOTIFY => k(true, true, Some(false)),
        _ => None,
    }
}

/// One I2C write transaction of a REMOTE_I2C_READ (Table 2-227).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct I2cWr {
    pub dev: u8,
    pub data: Vec<u8>,
    pub no_stop: bool,
    /// In units of 10 ms (0 .. 15: 0 to 150 ms, 2.14.9.11.7).
    pub delay: u8,
}

/// A request message transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Req {
    GetVersion { port: u8 },
    LinkAddress,
    ConnStatus { port: u8, guid: [u8; 16], legacy: bool, dp: bool, msg_cap: bool, input: bool, peer: u8 },
    EnumPath { port: u8 },
    Alloc { port: u8, vcpi: u8, pbn: u16, sinks: Vec<u8> },
    QueryPayload { port: u8, vcpi: u8 },
    ResStatus { port: u8, guid: [u8; 16], avail: u16 },
    ClearTable,
    DpcdRead { port: u8, addr: u32, n: u8 },
    DpcdWrite { port: u8, addr: u32, data: Vec<u8> },
    I2cRead { port: u8, writes: Vec<I2cWr>, dev: u8, n: u8 },
    I2cWrite { port: u8, dev: u8, data: Vec<u8> },
    PowerUp { port: u8 },
    PowerDown { port: u8 },
    SinkEvent { port: u8, guid: [u8; 16], event: u16 },
    /// QUERY_STREAM_ENCRYPTION_STATUS: the nine data bytes (Appendix I is not modelled).
    StreamEnc([u8; 9]),
}

/// Why a message transaction body does not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bad {
    Empty,
    /// The `zero` bit in front of the Request_Identifier is set.
    ZeroBit,
    UnknownId(u8),
    /// The body ends before a field.
    Short(&'static str),
    /// Bytes behind the last field.
    Trailing(usize),
    /// A field that must be zero is not: its name.
    Reserved(&'static str),
}

impl std::fmt::Display for Bad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bad::Empty => write!(f, "empty message transaction"),
            Bad::ZeroBit => write!(f, "the zero bit before the Request_Identifier is set"),
            Bad::UnknownId(i) => write!(f, "Request_Identifier {i:02x} is not defined"),
            Bad::Short(w) => write!(f, "the message ends inside {w}"),
            Bad::Trailing(n) => write!(f, "{n} bytes behind the last field"),
            Bad::Reserved(w) => write!(f, "reserved bits of {w} are not zero"),
        }
    }
}

/// MSB-first bit writer: the message syntax tables are bit streams (the LINK_ADDRESS port records are not byte aligned inside).
#[derive(Default)]
struct BitW {
    b: Vec<u8>,
    n: usize,
}

impl BitW {
    fn put(&mut self, v: u32, bits: usize) {
        for i in (0..bits).rev() {
            if self.n.is_multiple_of(8) {
                self.b.push(0);
            }
            let l = self.b.len() - 1;
            self.b[l] |= (((v >> i) & 1) as u8) << (7 - self.n % 8);
            self.n += 1;
        }
    }
    fn bytes(&mut self, d: &[u8]) {
        for &x in d {
            self.put(u32::from(x), 8);
        }
    }
}

/// MSB-first bit reader.
struct BitR<'a> {
    b: &'a [u8],
    n: usize,
}

impl BitR<'_> {
    fn get(&mut self, bits: usize, w: &'static str) -> Result<u32, Bad> {
        let mut v = 0;
        for _ in 0..bits {
            let byte = *self.b.get(self.n / 8).ok_or(Bad::Short(w))?;
            v = v << 1 | u32::from((byte >> (7 - self.n % 8)) & 1);
            self.n += 1;
        }
        Ok(v)
    }
    fn guid(&mut self, w: &'static str) -> Result<[u8; 16], Bad> {
        let mut g = [0u8; 16];
        for x in &mut g {
            *x = self.get(8, w)? as u8;
        }
        Ok(g)
    }
}

/// A cursor over the bytes of a message.
struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn u8(&mut self, w: &'static str) -> Result<u8, Bad> {
        let v = *self.b.get(self.p).ok_or(Bad::Short(w))?;
        self.p += 1;
        Ok(v)
    }
    fn u16(&mut self, w: &'static str) -> Result<u16, Bad> {
        Ok(u16::from(self.u8(w)?) << 8 | u16::from(self.u8(w)?))
    }
    fn bytes(&mut self, n: usize, w: &'static str) -> Result<&'a [u8], Bad> {
        let s = self.b.get(self.p..self.p + n).ok_or(Bad::Short(w))?;
        self.p += n;
        Ok(s)
    }
    fn guid(&mut self, w: &'static str) -> Result<[u8; 16], Bad> {
        let mut g = [0u8; 16];
        g.copy_from_slice(self.bytes(16, w)?);
        Ok(g)
    }
    fn end(&self) -> Result<(), Bad> {
        if self.p == self.b.len() { Ok(()) } else { Err(Bad::Trailing(self.b.len() - self.p)) }
    }
}

fn zero(v: u8, w: &'static str) -> Result<(), Bad> {
    if v == 0 { Ok(()) } else { Err(Bad::Reserved(w)) }
}

impl Req {
    pub fn id(&self) -> u8 {
        match self {
            Req::GetVersion { .. } => id::GET_VERSION,
            Req::LinkAddress => id::LINK_ADDRESS,
            Req::ConnStatus { .. } => id::CONNECTION_STATUS_NOTIFY,
            Req::EnumPath { .. } => id::ENUM_PATH_RESOURCES,
            Req::Alloc { .. } => id::ALLOCATE_PAYLOAD,
            Req::QueryPayload { .. } => id::QUERY_PAYLOAD,
            Req::ResStatus { .. } => id::RESOURCE_STATUS_NOTIFY,
            Req::ClearTable => id::CLEAR_PAYLOAD_ID_TABLE,
            Req::DpcdRead { .. } => id::REMOTE_DPCD_READ,
            Req::DpcdWrite { .. } => id::REMOTE_DPCD_WRITE,
            Req::I2cRead { .. } => id::REMOTE_I2C_READ,
            Req::I2cWrite { .. } => id::REMOTE_I2C_WRITE,
            Req::PowerUp { .. } => id::POWER_UP_PHY,
            Req::PowerDown { .. } => id::POWER_DOWN_PHY,
            Req::SinkEvent { .. } => id::SINK_EVENT_NOTIFY,
            Req::StreamEnc(_) => id::QUERY_STREAM_ENCRYPTION_STATUS,
        }
    }

    /// The port the request names (when it has one).
    pub fn port(&self) -> Option<u8> {
        match self {
            Req::GetVersion { port } | Req::ConnStatus { port, .. } | Req::EnumPath { port } | Req::Alloc { port, .. } | Req::QueryPayload { port, .. } | Req::ResStatus { port, .. } => Some(*port),
            Req::DpcdRead { port, .. } | Req::DpcdWrite { port, .. } | Req::I2cRead { port, .. } | Req::I2cWrite { port, .. } | Req::PowerUp { port } | Req::PowerDown { port } | Req::SinkEvent { port, .. } => Some(*port),
            _ => None,
        }
    }

    /// The message transaction bytes (Request_Identifier first).
    pub fn encode(&self) -> Vec<u8> {
        let mut o = vec![self.id()];
        let addr = |o: &mut Vec<u8>, port: u8, a: u32| {
            o.push(port << 4 | ((a >> 16) & 15) as u8);
            o.push((a >> 8) as u8);
            o.push(a as u8);
        };
        match self {
            Req::GetVersion { port } | Req::EnumPath { port } | Req::PowerUp { port } | Req::PowerDown { port } => o.push(port << 4),
            Req::LinkAddress | Req::ClearTable => {}
            Req::ConnStatus { port, guid, legacy, dp, msg_cap, input, peer } => {
                o.push(port << 4);
                o.extend_from_slice(guid);
                o.push(u8::from(*legacy) << 6 | u8::from(*dp) << 5 | u8::from(*msg_cap) << 4 | u8::from(*input) << 3 | (peer & 7));
            }
            Req::Alloc { port, vcpi, pbn, sinks } => {
                o.push(port << 4 | (sinks.len() as u8 & 15));
                o.push(vcpi & 0x7f);
                o.push((pbn >> 8) as u8);
                o.push(*pbn as u8);
                for c in sinks.chunks(2) {
                    o.push(c[0] << 4 | c.get(1).copied().unwrap_or(0) & 15);
                }
            }
            Req::QueryPayload { port, vcpi } => {
                o.push(port << 4);
                o.push(vcpi & 0x7f);
            }
            Req::ResStatus { port, guid, avail } => {
                o.push(port << 4);
                o.extend_from_slice(guid);
                o.extend_from_slice(&avail.to_be_bytes());
            }
            Req::DpcdRead { port, addr: a, n } => {
                addr(&mut o, *port, *a);
                o.push(*n);
            }
            Req::DpcdWrite { port, addr: a, data } => {
                addr(&mut o, *port, *a);
                o.push(data.len() as u8);
                o.extend_from_slice(data);
            }
            Req::I2cRead { port, writes, dev, n } => {
                o.push(port << 4 | (writes.len() as u8 & 3));
                for w in writes {
                    o.push(w.dev & 0x7f);
                    o.push(w.data.len() as u8);
                    o.extend_from_slice(&w.data);
                    o.push(u8::from(w.no_stop) << 4 | (w.delay & 15));
                }
                o.push(dev & 0x7f);
                o.push(*n);
            }
            Req::I2cWrite { port, dev, data } => {
                o.push(port << 4);
                o.push(dev & 0x7f);
                o.push(data.len() as u8);
                o.extend_from_slice(data);
            }
            Req::SinkEvent { port, guid, event } => {
                o.push(port << 4);
                o.extend_from_slice(guid);
                o.extend_from_slice(&event.to_be_bytes());
            }
            Req::StreamEnc(d) => o.extend_from_slice(d),
        }
        o
    }

    /// Parse a request message transaction; the error says which field is wrong.
    pub fn parse(b: &[u8]) -> Result<Req, Bad> {
        let mut r = Rd { b, p: 0 };
        let first = r.u8("the Request_Identifier").map_err(|_| Bad::Empty)?;
        if first & 0x80 != 0 {
            return Err(Bad::ZeroBit);
        }
        let rid = first & 0x7f;
        let port_byte = |r: &mut Rd<'_>, w: &'static str| -> Result<u8, Bad> {
            let v = r.u8(w)?;
            zero(v & 15, w)?;
            Ok(v >> 4)
        };
        let req = match rid {
            id::GET_VERSION => Req::GetVersion { port: port_byte(&mut r, "the GET_MESSAGE_TRANSACTION_VERSION Port_Number byte")? },
            id::LINK_ADDRESS => Req::LinkAddress,
            id::CLEAR_PAYLOAD_ID_TABLE => Req::ClearTable,
            id::ENUM_PATH_RESOURCES => Req::EnumPath { port: port_byte(&mut r, "the ENUM_PATH_RESOURCES Port_Number byte")? },
            id::POWER_UP_PHY => Req::PowerUp { port: port_byte(&mut r, "the POWER_UP_PHY Port_Number byte")? },
            id::POWER_DOWN_PHY => Req::PowerDown { port: port_byte(&mut r, "the POWER_DOWN_PHY Port_Number byte")? },
            id::CONNECTION_STATUS_NOTIFY => {
                let port = port_byte(&mut r, "the CONNECTION_STATUS_NOTIFY Port_Number byte")?;
                let guid = r.guid("the Global_Unique_Identifier")?;
                let f = r.u8("the plug status byte")?;
                zero(f & 0x80, "the plug status byte")?;
                Req::ConnStatus { port, guid, legacy: f & 0x40 != 0, dp: f & 0x20 != 0, msg_cap: f & 0x10 != 0, input: f & 8 != 0, peer: f & 7 }
            }
            id::ALLOCATE_PAYLOAD => {
                let pb = r.u8("the ALLOCATE_PAYLOAD Port_Number / Number_SDP_Streams byte")?;
                let v = r.u8("the Virtual_Channel_Payload_Identifier")?;
                zero(v & 0x80, "the byte before the Virtual_Channel_Payload_Identifier")?;
                let pbn = r.u16("the Payload_Bandwidth_Number")?;
                let n = (pb & 15) as usize;
                let raw = r.bytes(n.div_ceil(2), "the SDP_Stream_Sink table")?;
                let sinks: Vec<u8> = (0..n).map(|i| if i % 2 == 0 { raw[i / 2] >> 4 } else { raw[i / 2] & 15 }).collect();
                if n % 2 == 1 {
                    zero(raw[n / 2] & 15, "the padding of the SDP_Stream_Sink table")?;
                }
                Req::Alloc { port: pb >> 4, vcpi: v, pbn, sinks }
            }
            id::QUERY_PAYLOAD => {
                let port = port_byte(&mut r, "the QUERY_PAYLOAD Port_Number byte")?;
                let v = r.u8("the Virtual_Channel_Payload_Identifier")?;
                zero(v & 0x80, "the byte before the Virtual_Channel_Payload_Identifier")?;
                Req::QueryPayload { port, vcpi: v }
            }
            id::RESOURCE_STATUS_NOTIFY => {
                let port = port_byte(&mut r, "the RESOURCE_STATUS_NOTIFY Port_Number byte")?;
                let guid = r.guid("the Global_Unique_Identifier")?;
                Req::ResStatus { port, guid, avail: r.u16("the Available_PBN")? }
            }
            id::REMOTE_DPCD_READ | id::REMOTE_DPCD_WRITE => {
                let a = r.u8("the DPCD_Address")?;
                let addr = u32::from(a & 15) << 16 | u32::from(r.u16("the DPCD_Address")?);
                let port = a >> 4;
                let n = r.u8("the Number_Of_Bytes")?;
                if rid == id::REMOTE_DPCD_READ {
                    Req::DpcdRead { port, addr, n }
                } else {
                    Req::DpcdWrite { port, addr, data: r.bytes(n as usize, "the DPCD_Byte_To_Write bytes")?.to_vec() }
                }
            }
            id::REMOTE_I2C_READ => {
                let pb = r.u8("the REMOTE_I2C_READ Port_Number byte")?;
                zero(pb & 0x0c, "the REMOTE_I2C_READ Port_Number byte")?;
                let mut writes = vec![];
                for _ in 0..(pb & 3) {
                    let d = r.u8("a Write_I2C_Device_Identifier")?;
                    zero(d & 0x80, "the byte before a Write_I2C_Device_Identifier")?;
                    let n = r.u8("a Number_Of_Bytes_To_Write")?;
                    let data = r.bytes(n as usize, "the I2C_Data_To_Write bytes")?.to_vec();
                    let t = r.u8("the No_Stop_Bit / I2C_Transaction_Delay byte")?;
                    zero(t & 0xe0, "the No_Stop_Bit / I2C_Transaction_Delay byte")?;
                    writes.push(I2cWr { dev: d, data, no_stop: t & 0x10 != 0, delay: t & 15 });
                }
                let d = r.u8("the Read_I2C_Device_Identifier")?;
                zero(d & 0x80, "the byte before the Read_I2C_Device_Identifier")?;
                Req::I2cRead { port: pb >> 4, writes, dev: d, n: r.u8("the Number_Of_Bytes_To_Read")? }
            }
            id::REMOTE_I2C_WRITE => {
                let port = port_byte(&mut r, "the REMOTE_I2C_WRITE Port_Number byte")?;
                let d = r.u8("the Write_I2C_Device_Identifier")?;
                zero(d & 0x80, "the byte before the Write_I2C_Device_Identifier")?;
                let n = r.u8("the Number_Of_Bytes_To_Write")?;
                Req::I2cWrite { port, dev: d, data: r.bytes(n as usize, "the I2C_Data_To_Write bytes")?.to_vec() }
            }
            id::SINK_EVENT_NOTIFY => {
                let port = port_byte(&mut r, "the SINK_EVENT_NOTIFY Port_Number byte")?;
                let guid = r.guid("the Global_Unique_Identifier")?;
                Req::SinkEvent { port, guid, event: r.u16("the Event_Identifier")? }
            }
            id::QUERY_STREAM_ENCRYPTION_STATUS => {
                let mut d = [0u8; 9];
                d.copy_from_slice(r.bytes(9, "the QUERY_STREAM_ENCRYPTION_STATUS data")?);
                zero(d[8] & 3, "the QUERY_STREAM_ENCRYPTION_STATUS data")?;
                Req::StreamEnc(d)
            }
            other => return Err(Bad::UnknownId(other)),
        };
        r.end()?;
        Ok(req)
    }
}

/// One port of a LINK_ADDRESS reply (Table 2-221).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    pub input: bool,
    pub peer: u8,
    pub port: u8,
    pub msg_cap: bool,
    pub dp_plug: bool,
    /// Present exactly when the peer device type is 101b (DP-to-wireless converter).
    pub ccs: Option<[u8; 16]>,
    /// For an output port (a DPTX): Legacy_Device_Plug_Status, DPCD_Revision, Peer_Global_Unique_Identifier, Number_SDP_Streams, Number_SDP_Stream_Sinks.
    pub out: Option<OutPort>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutPort {
    pub legacy: bool,
    pub dpcd_rev: u8,
    pub peer_guid: [u8; 16],
    pub sdp_streams: u8,
    pub sdp_sinks: u8,
}

/// The data of an ACK reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ack {
    Version(u8),
    LinkAddress { guid: [u8; 16], ports: Vec<PortInfo> },
    EnumPath { port: u8, fec: bool, full: u16, avail: u16 },
    Alloc { port: u8, vcpi: u8, pbn: u16 },
    Query { port: u8, pbn: u16 },
    DpcdRead { port: u8, data: Vec<u8> },
    DpcdWrite { port: u8 },
    I2cRead { port: u8, data: Vec<u8> },
    I2cWrite { port: u8 },
    PowerUp { port: u8 },
    PowerDown { port: u8 },
    /// CLEAR_PAYLOAD_ID_TABLE, CONNECTION_STATUS_NOTIFY, RESOURCE_STATUS_NOTIFY, SINK_EVENT_NOTIFY: no data.
    Empty,
    StreamEnc(Vec<u8>),
}

/// A reply message transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rep {
    Ack { rid: u8, data: Ack },
    /// NAK: the GUID of the device that answers, the reason, NAK_Data; for REMOTE_I2C_READ the port and the number of the I2C transaction that got the NAK (the layout of 2.14.9.11).
    Nak { rid: u8, guid: [u8; 16], reason: u8, data: u8, i2c: Option<(u8, u8)> },
}

impl Rep {
    pub fn rid(&self) -> u8 {
        match self {
            Rep::Ack { rid, .. } | Rep::Nak { rid, .. } => *rid,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        match self {
            Rep::Nak { rid, guid, reason, data, i2c } => {
                let mut o = vec![0x80 | rid];
                o.extend_from_slice(guid);
                if *rid == id::REMOTE_I2C_READ {
                    let (port, tr) = i2c.unwrap_or((0, 0));
                    o.push(port << 4);
                    o.push(*reason);
                    o.push(tr & 3);
                } else {
                    o.push(*reason);
                    o.push(*data);
                }
                o
            }
            Rep::Ack { rid, data } => {
                let mut o = vec![*rid];
                match data {
                    Ack::Version(v) => o.push(*v),
                    Ack::LinkAddress { guid, ports } => {
                        o.extend_from_slice(guid);
                        o.push(ports.len() as u8 & 15);
                        let mut w = BitW::default();
                        for p in ports {
                            w.put(u32::from(p.input), 1);
                            w.put(u32::from(p.peer & 7), 3);
                            w.put(u32::from(p.port & 15), 4);
                            w.put(u32::from(p.msg_cap), 1);
                            w.put(u32::from(p.dp_plug), 1);
                            if let Some(c) = &p.ccs {
                                w.bytes(c);
                            }
                            if let Some(x) = &p.out {
                                w.put(u32::from(x.legacy), 1);
                                w.put(0, 5);
                                w.put(u32::from(x.dpcd_rev), 8);
                                w.bytes(&x.peer_guid);
                                w.put(u32::from(x.sdp_streams & 15), 4);
                                w.put(u32::from(x.sdp_sinks & 15), 4);
                            } else {
                                w.put(0, 6);
                            }
                        }
                        o.extend_from_slice(&w.b);
                    }
                    Ack::EnumPath { port, fec, full, avail } => {
                        o.push(port << 4 | u8::from(*fec));
                        o.extend_from_slice(&full.to_be_bytes());
                        o.extend_from_slice(&avail.to_be_bytes());
                    }
                    Ack::Alloc { port, vcpi, pbn } => {
                        o.push(port << 4);
                        o.push(vcpi & 0x7f);
                        o.extend_from_slice(&pbn.to_be_bytes());
                    }
                    Ack::Query { port, pbn } => {
                        o.push(port << 4);
                        o.extend_from_slice(&pbn.to_be_bytes());
                    }
                    Ack::DpcdRead { port, data } | Ack::I2cRead { port, data } => {
                        o.push(*port);
                        o.push(data.len() as u8);
                        o.extend_from_slice(data);
                    }
                    Ack::DpcdWrite { port } | Ack::I2cWrite { port } => o.push(*port),
                    Ack::PowerUp { port } | Ack::PowerDown { port } => o.push(port << 4),
                    Ack::Empty => {}
                    Ack::StreamEnc(d) => o.extend_from_slice(d),
                }
                o
            }
        }
    }

    /// Parse a reply message transaction.
    pub fn parse(b: &[u8]) -> Result<Rep, Bad> {
        let mut r = Rd { b, p: 0 };
        let first = r.u8("the Request_Identifier").map_err(|_| Bad::Empty)?;
        let rid = first & 0x7f;
        if !id::ALL.contains(&rid) {
            return Err(Bad::UnknownId(rid));
        }
        if first & 0x80 != 0 {
            let guid = r.guid("the NAK Global_Unique_Identifier")?;
            let rep = if rid == id::REMOTE_I2C_READ {
                let pb = r.u8("the REMOTE_I2C_READ NAK Port_Number byte")?;
                zero(pb & 15, "the REMOTE_I2C_READ NAK Port_Number byte")?;
                let reason = r.u8("the Reason_For_Nak")?;
                let t = r.u8("the I2C_NAK_Transaction byte")?;
                zero(t & 0xfc, "the I2C_NAK_Transaction byte")?;
                Rep::Nak { rid, guid, reason, data: 0, i2c: Some((pb >> 4, t & 3)) }
            } else {
                Rep::Nak { rid, guid, reason: r.u8("the Reason_For_Nak")?, data: r.u8("the NAK_Data")?, i2c: None }
            };
            r.end()?;
            return Ok(rep);
        }
        let port4 = |r: &mut Rd<'_>, w: &'static str| -> Result<u8, Bad> {
            let v = r.u8(w)?;
            zero(v & 15, w)?;
            Ok(v >> 4)
        };
        let low_port = |r: &mut Rd<'_>, w: &'static str| -> Result<u8, Bad> {
            let v = r.u8(w)?;
            zero(v & 0xf0, w)?;
            Ok(v & 15)
        };
        let data = match rid {
            id::GET_VERSION => Ack::Version(r.u8("the Message_Transaction_Version_Number")?),
            id::LINK_ADDRESS => {
                let guid = r.guid("the Global_Unique_Identifier")?;
                let n = r.u8("the Number_Of_Ports byte")?;
                zero(n & 0xf0, "the Number_Of_Ports byte")?;
                let mut ports = vec![];
                let mut br = BitR { b, n: r.p * 8 };
                for _ in 0..(n & 15) {
                    let w = "a LINK_ADDRESS port record";
                    let input = br.get(1, w)? == 1;
                    let peer = br.get(3, w)? as u8;
                    let port = br.get(4, w)? as u8;
                    let msg_cap = br.get(1, w)? == 1;
                    let dp_plug = br.get(1, w)? == 1;
                    let ccs = if peer == 5 { Some(br.guid("the Current_Capabilities_Structure")?) } else { None };
                    let out = if input {
                        if br.get(6, w)? != 0 {
                            return Err(Bad::Reserved("a DPRX port record"));
                        }
                        None
                    } else {
                        let legacy = br.get(1, w)? == 1;
                        if br.get(5, w)? != 0 {
                            return Err(Bad::Reserved("a DPTX port record"));
                        }
                        let dpcd_rev = br.get(8, w)? as u8;
                        let peer_guid = br.guid("the Peer_Global_Unique_Identifier")?;
                        let sdp_streams = br.get(4, w)? as u8;
                        let sdp_sinks = br.get(4, w)? as u8;
                        Some(OutPort { legacy, dpcd_rev, peer_guid, sdp_streams, sdp_sinks })
                    };
                    ports.push(PortInfo { input, peer, port, msg_cap, dp_plug, ccs, out });
                }
                r.p = br.n / 8;
                Ack::LinkAddress { guid, ports }
            }
            id::ENUM_PATH_RESOURCES => {
                let a = r.u8("the ENUM_PATH_RESOURCES Port_Number byte")?;
                zero(a & 0x0e, "the ENUM_PATH_RESOURCES Port_Number byte")?;
                Ack::EnumPath { port: a >> 4, fec: a & 1 != 0, full: r.u16("the Full_Payload_Bandwidth_Number")?, avail: r.u16("the Available_Payload_Bandwidth_Number")? }
            }
            id::ALLOCATE_PAYLOAD => {
                let a = r.u8("the ALLOCATE_PAYLOAD reply Port_Number byte")?;
                zero(a & 15, "the ALLOCATE_PAYLOAD reply Port_Number byte")?;
                let v = r.u8("the Virtual_Channel_Payload_Identifier")?;
                zero(v & 0x80, "the byte before the Virtual_Channel_Payload_Identifier")?;
                Ack::Alloc { port: a >> 4, vcpi: v, pbn: r.u16("the Allocated_Payload_Bandwidth_Number")? }
            }
            id::QUERY_PAYLOAD => Ack::Query { port: port4(&mut r, "the QUERY_PAYLOAD reply Port_Number byte")?, pbn: r.u16("the Allocated_PBN")? },
            id::REMOTE_DPCD_READ | id::REMOTE_I2C_READ => {
                let port = low_port(&mut r, "the Port_Number byte")?;
                let n = r.u8("the Number_Of_Bytes_Read")?;
                let d = r.bytes(n as usize, "the bytes read")?.to_vec();
                if rid == id::REMOTE_DPCD_READ { Ack::DpcdRead { port, data: d } } else { Ack::I2cRead { port, data: d } }
            }
            id::REMOTE_DPCD_WRITE => Ack::DpcdWrite { port: low_port(&mut r, "the Port_Number byte")? },
            id::REMOTE_I2C_WRITE => Ack::I2cWrite { port: low_port(&mut r, "the Port_Number byte")? },
            id::POWER_UP_PHY => Ack::PowerUp { port: port4(&mut r, "the POWER_UP_PHY reply Port_Number byte")? },
            id::POWER_DOWN_PHY => Ack::PowerDown { port: port4(&mut r, "the POWER_DOWN_PHY reply Port_Number byte")? },
            id::QUERY_STREAM_ENCRYPTION_STATUS => {
                let n = b.len() - 1;
                Ack::StreamEnc(r.bytes(n, "the QUERY_STREAM_ENCRYPTION_STATUS data")?.to_vec())
            }
            _ => Ack::Empty,
        };
        r.end()?;
        Ok(Rep::Ack { rid, data })
    }
}
