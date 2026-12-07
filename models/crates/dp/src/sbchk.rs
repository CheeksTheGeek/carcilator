// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule checker of the MST sideband messages (rules `DP-B1` .. `DP-B12`; DP2 2.14.2, 2.14.4, 2.14.6, 2.14.7, 2.14.9): it watches the native AUX transactions that move sideband
//! MSG packets through the four DPCD buffers (DOWN_REQ 01000h, UP_REP 01200h, DOWN_REP 01400h, UP_REQ 01600h), puts the packets together into message transactions and judges
//! every request and reply body (`sbmsg`), the pairing of replies with requests, the routing bits of the header and the DPCD handshake (buffer start, the message ready bits).
//! The framing of one packet (CRC-4, CRC-8, length, SMT / EMT) is `mst::check` (rules DP-T8 .. DP-T10), not repeated here.

use crate::mutation::{limu, off};
use crate::rules::Rule;
use crate::sbmsg::{self, Ack, Bad, Rep, Req, id, nak};

pub const DOWN_REQ: u32 = 0x1000;
pub const UP_REP: u32 = 0x1200;
pub const DOWN_REP: u32 = 0x1400;
pub const UP_REQ: u32 = 0x1600;
pub const BUF_LEN: u32 = 0x200;
/// DEVICE_SERVICE_IRQ_VECTOR and DEVICE_SERVICE_IRQ_VECTOR_ESI0: bit 4 DOWN_REP_MSG_RDY, bit 5 UP_REQ_MSG_RDY.
pub const IRQ_VECTOR: u32 = 0x201;
pub const IRQ_VECTOR_ESI0: u32 = 0x2003;

const MS: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    DownReq = 0,
    UpRep = 1,
    DownRep = 2,
    UpReq = 3,
}

impl Dir {
    fn of(addr: u32) -> Option<(Dir, u32)> {
        [(DOWN_REQ, Dir::DownReq), (UP_REP, Dir::UpRep), (DOWN_REP, Dir::DownRep), (UP_REQ, Dir::UpReq)].into_iter().find(|(b, _)| (*b..*b + BUF_LEN).contains(&addr)).map(|(b, d)| (d, addr - b))
    }
    fn is_request(self) -> bool {
        matches!(self, Dir::DownReq | Dir::UpReq)
    }
    fn is_up(self) -> bool {
        matches!(self, Dir::UpReq | Dir::UpRep)
    }
}

/// The sideband MSG header (Table 2-213).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub lct: u8,
    pub lcr: u8,
    pub rad: Vec<u8>,
    pub broadcast: bool,
    pub path: bool,
    pub len: usize,
    pub smt: bool,
    pub emt: bool,
    pub msn: bool,
    /// Header length in bytes.
    pub hl: usize,
}

/// Parse the header at the start of `p` (`None` while it is incomplete, or when LCT is 0 or the CRC-4 is wrong: such a packet is the framing rules' business).
pub fn parse_hdr(p: &[u8]) -> Option<Hdr> {
    let b0 = *p.first()?;
    let (lct, lcr) = (b0 >> 4, b0 & 15);
    if lct == 0 {
        return None;
    }
    let hl = 1 + usize::from(lct - 1).div_ceil(2) + 2;
    if p.len() < hl {
        return None;
    }
    if crate::mst::crc4(&p[..hl], hl * 2 - 1) != p[hl - 1] & 15 {
        return None;
    }
    let rad = (0..usize::from(lct - 1)).map(|i| if i % 2 == 0 { p[1 + i / 2] >> 4 } else { p[1 + i / 2] & 15 }).collect();
    let (a, b) = (p[hl - 2], p[hl - 1]);
    Some(Hdr { lct, lcr, rad, broadcast: a & 0x80 != 0, path: a & 0x40 != 0, len: usize::from(a & 0x3f), smt: b & 0x80 != 0, emt: b & 0x40 != 0, msn: b & 0x10 != 0, hl })
}

#[derive(Default)]
struct Buf {
    bytes: Vec<u8>,
    /// Writes: the offset the next write of the packet in progress has to start at (`None`: no packet in progress).
    expect: Option<usize>,
}

struct Pend {
    rid: u8,
    up: bool,
    /// The target: link count and relative address.
    key: (u8, Vec<u8>),
    /// The time (ps) the last packet of the request was complete: the originator waits 4 s for the reply from here.
    t: u64,
    /// `None` when the request body did not parse (its reply is still paired with it).
    req: Option<Req>,
}

#[derive(Default)]
pub struct SbChk {
    pub viol: Vec<(Rule, String)>,
    bufs: [Buf; 4],
    asm: [Option<Vec<u8>>; 4],
    pend: Vec<Pend>,
    /// A message was read completely and its ready bit is not cleared yet: [DOWN_REP, UP_REQ].
    need_clear: [bool; 2],
    /// The run was cut short (a fault run that ended after its settle time, not when its program was complete): a message read but not yet acknowledged by the end is
    /// then not a missing ready-bit clear, the DPTX had not got to it.
    pub cut: bool,
    /// Statistics.
    pub requests: u64,
    pub replies: u64,
    pub naks: u64,
    pub up_requests: u64,
    pub max_outstanding: usize,
    pub by_id: std::collections::BTreeMap<u8, u64>,
    /// The Message_Transaction_Version_Number the devices must at least report (02h from DP v1.3 on, DP2 Table 2-203).
    pub min_version: u8,
}

impl SbChk {
    pub fn new() -> SbChk {
        SbChk { min_version: 2, ..Default::default() }
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        if !off(r.id()) {
            self.viol.push((r, m.into()));
        }
    }

    /// An acknowledged native AUX write of `data` at `addr`, started at `t`.
    pub fn write(&mut self, t: u64, addr: u32, data: &[u8]) {
        if (addr == IRQ_VECTOR || addr == IRQ_VECTOR_ESI0) && let Some(&b) = data.first() {
            // the bits are write-one-to-clear
            if b & 0x10 != 0 {
                self.need_clear[0] = false;
            }
            if b & 0x20 != 0 {
                self.need_clear[1] = false;
            }
        }
        let Some((d, off)) = Dir::of(addr) else { return };
        if !matches!(d, Dir::DownReq | Dir::UpRep) {
            return;
        }
        let off = off as usize;
        let name = if d == Dir::DownReq { "DOWN_REQ" } else { "UP_REP" };
        let b = &mut self.bufs[d as usize];
        let want = b.expect.unwrap_or(0);
        let bad = off != want;
        if b.bytes.len() < off + data.len() {
            b.bytes.resize(off + data.len(), 0);
        }
        b.bytes[off..off + data.len()].copy_from_slice(data);
        let have = off + data.len();
        let done = parse_hdr(&b.bytes).is_some_and(|h| have >= h.hl + h.len);
        b.expect = if done { None } else { Some(have) };
        let bytes = if done { Some(std::mem::take(&mut b.bytes)) } else { None };
        if bad {
            self.v(Rule::SbBufferStart, format!("{} bytes written at {name} offset {off:#x}, {} expected (the first byte of every sideband MSG goes to the start of the buffer, the rest follows it)", data.len(), if want == 0 { "the start of the buffer".to_string() } else { format!("{want:#x}") }));
        }
        if let Some(p) = bytes {
            self.packet(t, d, &p);
        }
    }

    /// An acknowledged native AUX read of `data` at `addr`, started at `t`.
    pub fn read(&mut self, t: u64, addr: u32, data: &[u8]) {
        let Some((d, off)) = Dir::of(addr) else { return };
        if !matches!(d, Dir::DownRep | Dir::UpReq) {
            return;
        }
        let i = usize::from(d == Dir::UpReq);
        let off = off as usize;
        if off == 0 && self.need_clear[i] {
            // a new message is read while the ready bit of the last one is still set
            self.need_clear[i] = false;
            self.v(Rule::SbReadyClear, format!("{} read again from its start although the message ready bit of the last message was not cleared", if i == 0 { "DOWN_REP" } else { "UP_REQ" }));
        }
        let b = &mut self.bufs[d as usize];
        if off == 0 {
            b.bytes.clear();
        }
        if b.bytes.len() < off + data.len() {
            b.bytes.resize(off + data.len(), 0);
        }
        b.bytes[off..off + data.len()].copy_from_slice(data);
        if let Some(h) = parse_hdr(&b.bytes)
            && b.bytes.len() >= h.hl + h.len
        {
            let p = std::mem::take(&mut b.bytes);
            let last = h.emt;
            self.packet(t, d, &p[..h.hl + h.len]);
            if last {
                self.need_clear[i] = true;
            }
        }
    }

    /// The end of the run (or of a scenario) at `t`: a message read but never acknowledged with a ready-bit clear, and the requests that got no reply within the 4 s timeout.
    pub fn end(&mut self, t: u64) {
        for i in 0..2 {
            if self.need_clear[i] && !self.cut {
                self.need_clear[i] = false;
                self.v(Rule::SbReadyClear, format!("the message ready bit of {} was never cleared after the message was read", if i == 0 { "DOWN_REP_MSG_RDY" } else { "UP_REQ_MSG_RDY" }));
            }
        }
        let to = limu("B_to_ms", 4000) * MS;
        let late: Vec<String> = self.pend.iter().filter(|p| t >= p.t + to).map(|p| format!("{} (sent at {} ps)", sbmsg::name(p.rid), p.t)).collect();
        self.pend.retain(|p| t < p.t + to);
        for m in late {
            self.v(Rule::SbPairing, format!("{m} got no reply within 4 s"));
        }
    }

    fn packet(&mut self, t: u64, d: Dir, p: &[u8]) {
        let Some(h) = parse_hdr(p) else { return };
        if p.len() < h.hl + h.len || h.len == 0 {
            return;
        }
        let data = &p[h.hl..h.hl + h.len - 1];
        let a = &mut self.asm[d as usize];
        if h.smt {
            *a = Some(data.to_vec());
        } else if let Some(x) = a.as_mut() {
            x.extend_from_slice(data);
        } else {
            return;
        }
        if h.emt && let Some(m) = self.asm[d as usize].take() {
            self.message(t, d, &h, &m);
        }
    }

    fn message(&mut self, t: u64, d: Dir, h: &Hdr, m: &[u8]) {
        if d.is_request() {
            self.request(t, d, h, m);
        } else {
            self.reply(t, d, h, m);
        }
    }

    fn bad(&mut self, what: &str, b: Bad) {
        let r = if matches!(b, Bad::Reserved(_) | Bad::ZeroBit) { Rule::SbReserved } else if what == "request" { Rule::SbRequestFormat } else { Rule::SbReplyFormat };
        self.v(r, format!("{what}: {b}"));
    }

    fn request(&mut self, t: u64, d: Dir, h: &Hdr, m: &[u8]) {
        let req = match Req::parse(m) {
            Ok(r) => r,
            Err(b) => {
                self.bad("request", b);
                // the reply to a request with a known identifier is still paired with it
                if let Some(&f) = m.first().filter(|f| id::ALL.contains(&(*f & 0x7f))) {
                    self.requests += 1;
                    let key = (h.lct, h.rad.clone());
                    self.pend.push(Pend { rid: f & 0x7f, up: d.is_up(), key, t, req: None });
                }
                return;
            }
        };
        let rid = req.id();
        self.requests += 1;
        *self.by_id.entry(rid).or_default() += 1;
        if d == Dir::UpReq {
            self.up_requests += 1;
        }
        // B3: field values
        match &req {
            Req::Alloc { vcpi, .. } | Req::QueryPayload { vcpi, .. } if *vcpi == 0 => self.v(Rule::SbParameters, format!("{}: Virtual_Channel_Payload_Identifier 0 (VC Payload ID 0 marks a time slot that is not allocated)", sbmsg::name(rid))),
            Req::ConnStatus { peer: 7, .. } => self.v(Rule::SbParameters, "CONNECTION_STATUS_NOTIFY: Peer_Device_Type 111b is reserved"),
            Req::SinkEvent { event, .. } if event & !0x1f != 0 => self.v(Rule::SbParameters, format!("SINK_EVENT_NOTIFY: Event_Identifier {event:04x} has reserved bits 15:5 set")),
            _ => {}
        }
        // B9: routing
        if let Some(k) = sbmsg::kind(rid) {
            if k.up != d.is_up() {
                self.v(Rule::SbRouting, format!("{} is {} request, written to the {} buffer", sbmsg::name(rid), if k.up { "an up" } else { "a down" }, if d.is_up() { "UP_REQ" } else { "DOWN_REQ" }));
            }
            if h.broadcast != k.broadcast {
                self.v(Rule::SbRouting, format!("{}: Broadcast_Message {} in the header ({} message)", sbmsg::name(rid), u8::from(h.broadcast), if k.broadcast { "a broadcast" } else { "not a broadcast" }));
            } else if let Some(p) = k.path
                && h.path != p
            {
                self.v(Rule::SbRouting, format!("{}: Path_Message {} in the header ({} message)", sbmsg::name(rid), u8::from(h.path), if p { "a path" } else { "a node" }));
            }
            if h.broadcast && (u64::from(h.lct) != limu("B_bc_lct", 1) || u64::from(h.lcr) != limu("B_bc_lcr", 6)) {
                self.v(Rule::SbRouting, format!("{}: a broadcast message has LCT 1 and LCR 6 (RAD-less), got LCT {} LCR {}", sbmsg::name(rid), h.lct, h.lcr));
            }
        }
        // B10: at most two outstanding requests to one device; the 4 s the originator waits for a reply free the entry
        let to = limu("B_to_ms", 4000) * MS;
        self.pend.retain(|p| t < p.t + to);
        let key = (h.lct, h.rad.clone());
        let n = self.pend.iter().filter(|p| p.up == d.is_up() && p.key == key).count();
        if !h.broadcast && n >= limu("B_max_out", 2) as usize {
            self.v(Rule::SbOutstanding, format!("{} sent with {n} requests to the same device still waiting for their reply", sbmsg::name(rid)));
        }
        self.max_outstanding = self.max_outstanding.max(n + 1);
        self.pend.push(Pend { rid, up: d.is_up(), key, t, req: Some(req) });
    }

    fn reply(&mut self, _t: u64, d: Dir, _h: &Hdr, m: &[u8]) {
        let rep = match Rep::parse(m) {
            Ok(r) => r,
            Err(b) => {
                self.bad("reply", b);
                // a reply that does not parse still answers the oldest request of its identifier
                if let Some(&f) = m.first()
                    && let Some(i) = self.pend.iter().position(|p| p.up == d.is_up() && p.rid == f & 0x7f)
                {
                    self.pend.remove(i);
                    self.replies += 1;
                }
                return;
            }
        };
        self.replies += 1;
        let up = d.is_up();
        let rid = rep.rid();
        // B5: a reply answers the oldest pending request of its identifier
        let Some(i) = self.pend.iter().position(|p| p.up == up && p.rid == rid) else {
            let waiting: Vec<&str> = self.pend.iter().filter(|p| p.up == up).map(|p| sbmsg::name(p.rid)).collect();
            self.v(Rule::SbPairing, format!("a reply to {} while {}", sbmsg::name(rid), if waiting.is_empty() { "no request is waiting".to_string() } else { format!("the waiting requests are {waiting:?}") }));
            return;
        };
        let p = self.pend.remove(i);
        match &rep {
            Rep::Nak { reason, .. } => {
                self.naks += 1;
                self.nak(rid, *reason);
            }
            Rep::Ack { data, .. } => {
                if let Some(r) = &p.req {
                    self.ack(r, data);
                }
            }
        }
    }

    /// B6: the reason of a NAK is a defined one that the request can have (2.14.2.3.3).
    fn nak(&mut self, rid: u8, reason: u8) {
        let ok = match reason {
            nak::WRITE_FAILURE | nak::INVALID_RAD | nak::CRC_FAILURE | nak::BAD_PARAM | nak::DEFER => true,
            nak::LINK_FAILURE => matches!(rid, id::ENUM_PATH_RESOURCES | id::ALLOCATE_PAYLOAD),
            nak::NO_RESOURCES | nak::ALLOCATE_FAIL => rid == id::ALLOCATE_PAYLOAD,
            nak::DPCD_FAIL => matches!(rid, id::REMOTE_DPCD_READ | id::REMOTE_DPCD_WRITE),
            nak::I2C_NAK => matches!(rid, id::REMOTE_I2C_READ | id::REMOTE_I2C_WRITE),
            _ => false,
        };
        if !ok {
            self.v(Rule::SbNakReason, format!("{} NAKed with Reason_For_Nak {reason:02x}", sbmsg::name(rid)));
        }
    }

    /// B7 / B8: the data of an ACK against its request.
    fn ack(&mut self, req: &Req, a: &Ack) {
        let bad = |s: &mut SbChk, why: String| s.v(Rule::SbAckContent, format!("{}: {why}", sbmsg::name(req.id())));
        match (req, a) {
            (Req::GetVersion { .. }, Ack::Version(v)) => {
                if *v < self.min_version {
                    self.v(Rule::SbVersion, format!("Message_Transaction_Version_Number {v:02x}, at least {:02x} (DP v1.3 or higher devices do not answer 01h)", self.min_version));
                }
            }
            (Req::Alloc { port, vcpi, .. }, Ack::Alloc { port: p, vcpi: v, .. }) => {
                if p != port || v != vcpi {
                    bad(self, format!("the reply names port {p} VC payload {v}, the request port {port} VC payload {vcpi} (the fields have the same value in the reply)"));
                }
            }
            (Req::QueryPayload { port, .. }, Ack::Query { port: p, .. }) | (Req::PowerUp { port }, Ack::PowerUp { port: p }) | (Req::PowerDown { port }, Ack::PowerDown { port: p }) | (Req::EnumPath { port }, Ack::EnumPath { port: p, .. }) if p != port => {
                bad(self, format!("the reply names port {p}, the request port {port}"));
            }
            (Req::EnumPath { .. }, Ack::EnumPath { full, avail, .. }) if avail > full => {
                bad(self, format!("Available_Payload_Bandwidth_Number {avail} exceeds Full_Payload_Bandwidth_Number {full}"));
            }
            (Req::DpcdRead { port, n, .. }, Ack::DpcdRead { port: p, data }) | (Req::I2cRead { port, n, .. }, Ack::I2cRead { port: p, data }) => {
                if p != port {
                    bad(self, format!("the reply names port {p}, the request port {port}"));
                }
                if data.len() > usize::from(*n) {
                    bad(self, format!("{} bytes read, {n} requested", data.len()));
                }
            }
            (Req::DpcdWrite { port, .. }, Ack::DpcdWrite { port: p }) | (Req::I2cWrite { port, .. }, Ack::I2cWrite { port: p }) if p != port => {
                bad(self, format!("the reply names port {p}, the request port {port}"));
            }
            (Req::LinkAddress, Ack::LinkAddress { ports, .. }) => {
                let mut seen = [false; 16];
                for p in ports {
                    if std::mem::replace(&mut seen[usize::from(p.port & 15)], true) {
                        bad(self, format!("port {} reported twice", p.port));
                    }
                    if let Some(o) = &p.out {
                        // DPCD_Revision and the peer GUID are cleared when no DPRX is connected (DPCD r1.2 is 12h)
                        if (!p.dp_plug && o.dpcd_rev != 0) || ((!p.dp_plug || o.dpcd_rev < 0x12) && o.peer_guid != [0; 16]) {
                            bad(self, format!("port {}: DPCD_Revision {:02x} / Peer_Global_Unique_Identifier with DisplayPort_Device_Plug_Status {}", p.port, o.dpcd_rev, u8::from(p.dp_plug)));
                        }
                    }
                    if p.peer == 7 {
                        bad(self, format!("port {}: Peer_Device_Type 111b is reserved", p.port));
                    }
                }
            }
            _ => {}
        }
    }
}
