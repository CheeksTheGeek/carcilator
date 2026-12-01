// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Inter-Domain Service (Inter-Domain Service Specification 2.0): the Inter-Domain Request / Response Control Packets with the Inter-Domain Discovery Protocol header, UUID,
//! Properties Read, Properties Changed, Error, Link State and Time Sync packets (Chapter 2), and the Properties Block (Chapter 4): header, key-value entries, directories.

use crate::ctrl::{Body, Ctrl, Route};

/// Inter-Domain Discovery Protocol UUID B638D70E-42FF-40BB-97C2-90E2C0B2FF07 as the four DWs of the IDP Header (Table 2-1).
pub const IDP_UUID: [u32; 4] = [0x0ED7_38B6, 0xBB40_FF42, 0xE290_C297, 0x07FF_B2C0];

pub mod ty {
    pub const UUID_RESP: u32 = 2;
    pub const PROP_READ_REQ: u32 = 3;
    pub const PROP_READ_RESP: u32 = 4;
    pub const PROP_CHANGED: u32 = 5;
    pub const PROP_CHANGED_RESP: u32 = 6;
    pub const ERROR: u32 = 7;
    pub const UUID_REQ: u32 = 12;
    pub const LINK_STATUS_REQ: u32 = 15;
    pub const LINK_STATUS_RESP: u32 = 16;
    pub const LINK_CHANGE_REQ: u32 = 17;
    pub const LINK_CHANGE_RESP: u32 = 18;
    pub const TIME_SYNC: u32 = 19;
    pub const ALL: [u32; 12] = [2, 3, 4, 5, 6, 7, 12, 15, 16, 17, 18, 19];
}

/// Error Response values (Table 2-6).
pub const ERR_UNKNOWN_TYPE: u32 = 1;
pub const ERR_NOT_SUPPORTED: u32 = 3;
pub const ERR_NOT_READY: u32 = 4;

/// An Inter-Domain packet: Route String, Sequence Number, Packet Type and the data after the type DW.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdPacket {
    pub response: bool,
    pub route: Route,
    pub sn: u8,
    pub ptype: u32,
    pub data: Vec<u32>,
    /// Override of the Data Size field (a defect injection for tests).
    pub size_override: Option<u8>,
}

impl IdPacket {
    pub fn new(response: bool, route: Route, sn: u8, ptype: u32, data: Vec<u32>) -> IdPacket {
        IdPacket { response, route, sn, ptype, data, size_override: None }
    }

    /// The Control Packet: DW3 = {Sequence Number [28:27], Data Size [5:0]}, DW4..7 the IDP UUID, DW8 the Packet Type, then the data; Data Size counts DW4 through the last data DW.
    pub fn to_ctrl(&self) -> Ctrl {
        let mut d = vec![0u32; 1];
        let size = (4 + 1 + self.data.len()) as u32;
        d[0] = (self.size_override.map_or(size, |s| s as u32) & 0x3f) | ((self.sn as u32 & 3) << 27);
        d.extend_from_slice(&IDP_UUID);
        d.push(self.ptype);
        d.extend_from_slice(&self.data);
        Ctrl { route: self.route, body: if self.response { Body::IdResp { data: d } } else { Body::IdReq { data: d } } }
    }

    pub fn from_ctrl(c: &Ctrl) -> Option<IdPacket> {
        let (response, d) = match &c.body {
            Body::IdReq { data } => (false, data),
            Body::IdResp { data } => (true, data),
            _ => return None,
        };
        if d.len() < 6 {
            return None;
        }
        Some(IdPacket { response, route: c.route, sn: ((d[0] >> 27) & 3) as u8, ptype: d[5], data: d[6..].to_vec(), size_override: Some((d[0] & 0x3f) as u8) })
    }
}

/// What is wrong with an Inter-Domain packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Defect {
    /// The IDP UUID is not B638D70E-....
    Uuid,
    /// The Data Size field does not match the packet.
    Size,
    /// The Packet Type is reserved, or request / response does not match the type (Table 2-2: requests are PDF 6, responses PDF 7).
    Type,
    /// A reserved field is not zero (DW3 bits 31:29 and 26:6).
    Reserved,
}

/// Check an Inter-Domain packet (2.1).
pub fn check_packet(p: &IdPacket, raw_dw3: u32) -> Vec<Defect> {
    let mut v = vec![];
    let c = p.to_ctrl();
    let d = match &c.body {
        Body::IdReq { data } | Body::IdResp { data } => data.clone(),
        _ => vec![],
    };
    if d.len() < 6 || d[1..5] != IDP_UUID {
        v.push(Defect::Uuid);
    }
    let want = (4 + 1 + p.data.len()) as u32;
    if p.size_override.is_some_and(|s| s as u32 != want) {
        v.push(Defect::Size);
    }
    let is_resp_type = matches!(p.ptype, ty::UUID_RESP | ty::PROP_READ_RESP | ty::PROP_CHANGED_RESP | ty::ERROR | ty::LINK_STATUS_RESP | ty::LINK_CHANGE_RESP);
    let is_req_type = matches!(p.ptype, ty::UUID_REQ | ty::PROP_READ_REQ | ty::PROP_CHANGED | ty::LINK_STATUS_REQ | ty::LINK_CHANGE_REQ | ty::TIME_SYNC);
    if !ty::ALL.contains(&p.ptype) || (p.response && !is_resp_type) || (!p.response && !is_req_type) {
        v.push(Defect::Type);
    }
    if raw_dw3 & 0xe000_0000 != 0 || (raw_dw3 >> 6) & 0x1f_ffff & !(3 << 21) != 0 {
        v.push(Defect::Reserved);
    }
    v
}

// ---- Properties Block (Chapter 4) -------------------------------------------------------------------------------------------

/// ASCII key of an entry as the 64 bit value of Table 4-8 ("vendorid" -> 0x76656E646F726964).
pub fn key(s: &str) -> u64 {
    let mut b = [0u8; 8];
    for (i, c) in s.bytes().take(8).enumerate() {
        b[i] = c;
    }
    u64::from_be_bytes(b)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Imm(u32),
    Text(String),
    Data(Vec<u32>),
    Dir(Vec<Entry>, [u32; 4]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: u64,
    pub value: Value,
}

pub fn imm(k: &str, v: u32) -> Entry {
    Entry { key: key(k), value: Value::Imm(v) }
}

/// A Properties Block: the root directory entries.
pub fn encode_block(root: &[Entry]) -> Vec<u32> {
    // layout: DW0 version, DW1 root directory length, root entries (4 DWs each), then the leaves and directories in order
    let mut out = vec![0x0055_5844 << 8 | 1, 0];
    fn dir_len(es: &[Entry]) -> usize {
        4 * es.len()
    }
    let mut tail: Vec<u32> = vec![];
    let base_tail = |out_len: usize, tail_len: usize| out_len + tail_len;
    let mut entries: Vec<[u32; 4]> = vec![];
    fn emit(es: &[Entry], tail: &mut Vec<u32>, start: usize, entries: &mut Vec<[u32; 4]>) {
        for e in es {
            let (kh, kl) = ((e.key >> 32) as u32, e.key as u32);
            // keys are two DWs, most significant DW first? Table 4-2: DW1:0 = Key; the first DW holds bits 31:0
            let (k0, k1) = (kl, kh);
            match &e.value {
                Value::Imm(v) => entries.push([k0, k1, 1 | (0x76 << 24), *v]),
                Value::Text(s) => {
                    let mut b = s.as_bytes().to_vec();
                    b.push(0);
                    while b.len() % 4 != 0 {
                        b.push(0);
                    }
                    let off = start + tail.len();
                    for c in b.chunks(4) {
                        tail.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                    }
                    entries.push([k0, k1, (b.len() / 4) as u32 | (0x74 << 24), off as u32]);
                }
                Value::Data(d) => {
                    let off = start + tail.len();
                    tail.extend_from_slice(d);
                    entries.push([k0, k1, d.len() as u32 | (0x64 << 24), off as u32]);
                }
                Value::Dir(sub, uuid) => {
                    let off = start + tail.len();
                    let mut sub_entries = vec![];
                    let mut sub_tail = vec![];
                    // the directory body: UUID then its entries; its own leaves follow it
                    let body_len = 4 + 4 * sub.len();
                    emit(sub, &mut sub_tail, off + body_len, &mut sub_entries);
                    tail.extend_from_slice(uuid);
                    for se in &sub_entries {
                        tail.extend_from_slice(se);
                    }
                    tail.extend_from_slice(&sub_tail);
                    entries.push([k0, k1, body_len as u32 | (0x44 << 24), off as u32]);
                }
            }
        }
    }
    let start = 2 + dir_len(root);
    emit(root, &mut tail, start, &mut entries);
    let _ = base_tail;
    out[1] = dir_len(root) as u32;
    for e in entries {
        out.extend_from_slice(&e);
    }
    out.extend_from_slice(&tail);
    out
}

/// What is wrong with a Properties Block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockDefect {
    /// DW0 is not Version 1 with the fixed value 555844h.
    Header,
    /// The root directory length runs past the block or is not a multiple of an entry.
    RootLength,
    /// An entry has an undefined Type, an Immediate Value with Size other than 1, or an offset / length outside the block, or a Text leaf that is not NUL terminated.
    Entry,
    /// A required entry of the root directory (`vendorid`, `deviceid`, `maxhopid`, 4.3.4.2) is missing or not an Immediate Value, or `maxhopid` is 0 / above 127.
    Required,
}

/// Check a Properties Block (4.3).
pub fn check_block(b: &[u32]) -> Vec<BlockDefect> {
    let mut v = vec![];
    if b.len() < 2 || b[0] != (0x0055_5844 << 8 | 1) {
        return vec![BlockDefect::Header];
    }
    let rl = b[1] as usize;
    if rl % 4 != 0 || 2 + rl > b.len() {
        return vec![BlockDefect::RootLength];
    }
    let mut seen = [false; 3];
    for e in b[2..2 + rl].chunks(4) {
        let k = ((e[1] as u64) << 32) | e[0] as u64;
        let (ty, size, val) = ((e[2] >> 24) as u8, (e[2] & 0xffff) as usize, e[3]);
        match ty {
            0x76 => {
                if size != 1 {
                    v.push(BlockDefect::Entry);
                }
                for (i, n) in ["vendorid", "deviceid", "maxhopid"].iter().enumerate() {
                    if k == key(n) {
                        seen[i] = true;
                        if i == 2 && (val == 0 || val > 127) {
                            v.push(BlockDefect::Required);
                        }
                    }
                }
            }
            0x64 | 0x74 | 0x44 => {
                let off = val as usize;
                if off < 2 + rl || off + size > b.len() {
                    v.push(BlockDefect::Entry);
                } else if ty == 0x74 && (size == 0 || b[off + size - 1] >> 24 != 0) {
                    v.push(BlockDefect::Entry);
                }
            }
            _ => v.push(BlockDefect::Entry),
        }
    }
    if !seen.iter().all(|s| *s) {
        v.push(BlockDefect::Required);
    }
    v.sort();
    v.dedup();
    v
}

/// The Properties Block this model's Connection Manager advertises: vendorid, deviceid, maxhopid, and a `network` directory (USB4NET).
pub fn sample_block() -> Vec<u32> {
    let net = vec![imm("prtcid", 1), imm("prtcvers", 1), imm("prtcrevs", 1), imm("prtcstns", 0)];
    encode_block(&[imm("vendorid", 0x1d6b), imm("deviceid", 1), imm("maxhopid", 31), Entry { key: key("network"), value: Value::Dir(net, [0xb0f7_5b6a, 0x3a6c_4d5c, 0x8e0b_4f18, 0x1a7b_5a3e]) }, Entry { key: key("devicerv"), value: Value::Text("carc".into()) }])
}
