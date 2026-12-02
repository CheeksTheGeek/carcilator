// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An MST branch device at the message transaction level (DP2 2.14): it takes the sideband MSG packets a DPTX writes to DOWN_REQ, puts the message transactions together, executes
//! them against a small topology (an input port and three output ports: an SST sink with a DPCD and an EDID, a DP-to-legacy converter, an unplugged port), and returns the replies
//! as packets for the DOWN_REP buffer; it can also originate the up requests CONNECTION_STATUS_NOTIFY, RESOURCE_STATUS_NOTIFY and SINK_EVENT_NOTIFY. `SbFault` makes it answer
//! wrongly (one defect per rule of `sbchk`). `program` is the exchange the E2E source runs (generated into `rtl/dp_ref/sb_rom.svh`, gated by a test).

use crate::mst::{SbHeader, crc8, packets};
use crate::sbchk::parse_hdr;
use crate::sbmsg::{self, Ack, OutPort, PortInfo, Rep, Req, id, nak};
use std::collections::{BTreeMap, VecDeque};

/// What a faulty device does (each is reported by exactly one rule of `sbchk`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SbFault {
    #[default]
    None,
    /// A REMOTE_DPCD_READ reply with a byte more than Number_Of_Bytes_Read says (DP-B4).
    TrailingByte,
    /// GET_MESSAGE_TRANSACTION_VERSION is answered with the reply of CLEAR_PAYLOAD_ID_TABLE (DP-B5).
    WrongId,
    /// LINK_ADDRESS NAKed with DPCD_FAIL (DP-B6).
    NakReason,
    /// The ALLOCATE_PAYLOAD reply names another port (DP-B7).
    PortNotEchoed,
    /// GET_MESSAGE_TRANSACTION_VERSION answers 01h (DP-B8).
    OldVersion,
    /// The POWER_DOWN_PHY reply has a reserved bit set (DP-B2).
    ReservedBit,
    /// Available_Payload_Bandwidth_Number above the full number (DP-B7).
    AvailAboveFull,
    /// The reply is written to the DOWN_REP buffer at offset 16 (DP-B11 is a DPTX rule, a DPRX defect shows as DP-B4: the packet never completes): not used.
    Unused,
}

#[derive(Clone, Debug)]
struct Port {
    peer: u8,
    dp_plug: bool,
    legacy: bool,
    dpcd_rev: u8,
    guid: [u8; 16],
    sdp_streams: u8,
    sdp_sinks: u8,
    dpcd: Vec<u8>,
    edid: Vec<u8>,
    power: u8,
}

fn edid() -> Vec<u8> {
    let mut e: Vec<u8> = (0..128u32).map(|i| (i * 7 + 3) as u8).collect();
    e[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
    let s: u32 = e[..127].iter().map(|&b| u32::from(b)).sum();
    e[127] = (256 - (s & 255)) as u8;
    e
}

pub struct SbDev {
    pub guid: [u8; 16],
    pub version: u8,
    /// PBN of one time slot of the trained link (20 at HBR x4, 40 at HBR2 x4).
    pub pbn_per_slot: u16,
    pub fault: SbFault,
    ports: Vec<Port>,
    alloc: BTreeMap<u8, (u16, u8)>,
    req: Vec<u8>,
    asm: Option<(Vec<u8>, SbHeader)>,
    down_rep: VecDeque<Vec<u8>>,
    up_req: VecDeque<Vec<u8>>,
    up_msn: bool,
    /// Message transactions executed, up requests originated, up replies received.
    pub executed: u64,
    pub ups: u64,
    pub up_replies: u64,
    /// The last request that was executed (the harness reads the ALLOCATE_PAYLOAD parameters from it).
    pub last_req: Option<Req>,
}

impl Default for SbDev {
    fn default() -> Self {
        Self::new(20)
    }
}

impl SbDev {
    pub fn new(pbn_per_slot: u16) -> SbDev {
        let mut dpcd = vec![0u8; 0x800];
        dpcd[..8].copy_from_slice(&[0x14, 0x14, 0x84, 0x01, 0, 0, 0x01, 0]);
        let port = |peer, dp_plug, legacy, dpcd_rev, g: u8, d: Vec<u8>, e: Vec<u8>| Port { peer, dp_plug, legacy, dpcd_rev, guid: [g; 16], sdp_streams: if dp_plug { 1 } else { 0 }, sdp_sinks: if dp_plug { 1 } else { 0 }, dpcd: d, edid: e, power: 1 };
        SbDev {
            guid: std::array::from_fn(|i| 0x10 + i as u8),
            version: 2,
            pbn_per_slot,
            fault: SbFault::None,
            ports: vec![port(1, true, false, 0, 0, vec![], vec![]), port(3, true, false, 0x14, 0x41, dpcd.clone(), edid()), port(4, true, true, 0x12, 0x42, dpcd, vec![]), port(0, false, false, 0, 0, vec![], vec![])],
            alloc: BTreeMap::new(),
            req: vec![],
            asm: None,
            down_rep: VecDeque::new(),
            up_req: VecDeque::new(),
            up_msn: false,
            executed: 0,
            ups: 0,
            up_replies: 0,
            last_req: None,
        }
    }

    pub fn slots_used(&self) -> u32 {
        self.alloc.values().map(|a| u32::from(a.1)).sum()
    }

    /// Total and available PBN of the link (63 payload time slots).
    pub fn pbn(&self) -> (u16, u16) {
        (63 * self.pbn_per_slot, (63 - self.slots_used().min(63)) as u16 * self.pbn_per_slot)
    }

    /// An AUX write of `d` at offset `off` of the DOWN_REQ buffer. Returns the sideband MSG packet when the write completed one (a message transaction that is complete is
    /// executed, unless it is addressed to a device behind this one: LCT > 1, forwarded by the branch model).
    pub fn down_write(&mut self, off: usize, d: &[u8]) -> Option<Vec<u8>> {
        if self.req.len() < off + d.len() {
            self.req.resize(off + d.len(), 0);
        }
        self.req[off..off + d.len()].copy_from_slice(d);
        let h = parse_hdr(&self.req)?;
        if self.req.len() < h.hl + h.len || h.len == 0 {
            return None;
        }
        let p = std::mem::take(&mut self.req)[..h.hl + h.len].to_vec();
        let data = p[h.hl..h.hl + h.len - 1].to_vec();
        let sh = SbHeader { lct: h.lct, lcr: h.lcr, rad: h.rad.clone(), broadcast: h.broadcast, path: h.path, smt: h.smt, emt: h.emt, msn: h.msn };
        if h.smt {
            self.asm = Some((data, sh.clone()));
        } else if let Some((a, _)) = self.asm.as_mut() {
            a.extend_from_slice(&data);
        }
        if h.emt
            && let Some((m, _)) = self.asm.take()
            && sh.lct <= 1
        {
            self.execute_message(&m, &sh);
        }
        Some(p)
    }

    fn execute_message(&mut self, m: &[u8], h: &SbHeader) {
        self.executed += 1;
        let rep = match Req::parse(m) {
            Ok(r) => {
                let rep = self.execute(&r);
                self.last_req = Some(r);
                rep
            }
            // a request the device cannot parse is NAKed (BAD_PARAM) with the identifier it carries
            Err(_) => Rep::Nak { rid: m.first().map_or(0, |b| b & 0x7f), guid: self.guid, reason: nak::BAD_PARAM, data: 0, i2c: None },
        };
        let mut bytes = rep.encode();
        if self.fault == SbFault::TrailingByte && matches!(rep, Rep::Ack { rid: id::REMOTE_DPCD_READ, .. }) {
            bytes.push(0x5a);
        }
        if self.fault == SbFault::ReservedBit && matches!(rep, Rep::Ack { rid: id::POWER_DOWN_PHY, .. }) {
            bytes[1] |= 1;
        }
        let rh = SbHeader { lct: h.lct, lcr: h.lcr.min(h.lct), rad: h.rad.clone(), broadcast: false, path: h.path, smt: true, emt: true, msn: h.msn };
        for p in packets(&rh, &bytes) {
            self.down_rep.push_back(p);
        }
    }

    fn nak(&self, rid: u8, reason: u8, data: u8) -> Rep {
        Rep::Nak { rid, guid: self.guid, reason, data, i2c: None }
    }

    fn port(&self, p: u8) -> Option<&Port> {
        self.ports.get(usize::from(p)).filter(|x| x.dp_plug)
    }

    /// Execute a request against the topology (2.14.9).
    pub fn execute(&mut self, r: &Req) -> Rep {
        let rid = r.id();
        if let Some(p) = r.port()
            && !matches!(r, Req::ConnStatus { .. } | Req::ResStatus { .. } | Req::SinkEvent { .. })
            && p != 0
            && self.port(p).is_none()
        {
            // no device is connected to the port (2.14.2.3.3.6)
            return self.nak(rid, nak::BAD_PARAM, 0);
        }
        let ack = |data| Rep::Ack { rid, data };
        match r {
            Req::GetVersion { .. } if self.fault == SbFault::WrongId => Rep::Ack { rid: id::CLEAR_PAYLOAD_ID_TABLE, data: Ack::Empty },
            Req::GetVersion { .. } => ack(Ack::Version(if self.fault == SbFault::OldVersion { 1 } else { self.version })),
            Req::LinkAddress => {
                if self.fault == SbFault::NakReason {
                    return self.nak(rid, nak::DPCD_FAIL, 0);
                }
                let ports = self
                    .ports
                    .iter()
                    .enumerate()
                    .map(|(i, p)| PortInfo {
                        input: i == 0,
                        peer: p.peer,
                        port: i as u8,
                        msg_cap: i == 0,
                        dp_plug: p.dp_plug,
                        ccs: None,
                        out: (i != 0).then_some(OutPort { legacy: p.legacy, dpcd_rev: if p.dp_plug { p.dpcd_rev } else { 0 }, peer_guid: if p.dp_plug && p.dpcd_rev >= 0x12 { p.guid } else { [0; 16] }, sdp_streams: p.sdp_streams, sdp_sinks: p.sdp_sinks }),
                    })
                    .collect();
                ack(Ack::LinkAddress { guid: self.guid, ports })
            }
            Req::EnumPath { port } => {
                let (full, avail) = self.pbn();
                let avail = if self.fault == SbFault::AvailAboveFull { full + 1 } else { avail };
                Rep::Ack { rid, data: Ack::EnumPath { port: *port, fec: true, full, avail } }
            }
            Req::Alloc { port, vcpi, pbn, .. } => {
                if *pbn == 0 {
                    self.alloc.remove(vcpi);
                    return ack(Ack::Alloc { port: *port, vcpi: *vcpi, pbn: 0 });
                }
                let slots = pbn.div_ceil(self.pbn_per_slot) as u8;
                let used = self.slots_used() - self.alloc.get(vcpi).map_or(0, |a| u32::from(a.1));
                if used + u32::from(slots) > 63 {
                    return self.nak(rid, nak::NO_RESOURCES, 0);
                }
                let got = u16::from(slots) * self.pbn_per_slot;
                self.alloc.insert(*vcpi, (got, slots));
                let reply_port = if self.fault == SbFault::PortNotEchoed { (*port + 1) & 15 } else { *port };
                ack(Ack::Alloc { port: reply_port, vcpi: *vcpi, pbn: got })
            }
            Req::QueryPayload { port, vcpi } => match self.alloc.get(vcpi) {
                Some(a) => ack(Ack::Query { port: *port, pbn: a.0 }),
                None => self.nak(rid, nak::BAD_PARAM, 0),
            },
            Req::ClearTable => {
                self.alloc.clear();
                ack(Ack::Empty)
            }
            Req::DpcdRead { port, addr, n } => {
                let p = &self.ports[usize::from(*port)];
                if p.dpcd.is_empty() {
                    return self.nak(rid, nak::DPCD_FAIL, 0);
                }
                let a = *addr as usize;
                let data: Vec<u8> = (0..usize::from(*n)).map_while(|i| p.dpcd.get(a + i).copied()).collect();
                ack(Ack::DpcdRead { port: *port, data })
            }
            Req::DpcdWrite { port, addr, data } => {
                let a = *addr as usize;
                let p = &mut self.ports[usize::from(*port)];
                // the receiver capability field (00000h .. 000FFh) is read only
                if p.dpcd.is_empty() || a < 0x100 || a + data.len() > p.dpcd.len() {
                    return Rep::Nak { rid, guid: self.guid, reason: nak::DPCD_FAIL, data: 0, i2c: None };
                }
                p.dpcd[a..a + data.len()].copy_from_slice(data);
                if a <= 0x600 && 0x600 < a + data.len() {
                    p.power = data[0x600 - a] & 7;
                }
                ack(Ack::DpcdWrite { port: *port })
            }
            Req::I2cRead { port, writes, dev, n } => {
                let p = &self.ports[usize::from(*port)];
                if p.edid.is_empty() || *dev != 0x50 {
                    return Rep::Nak { rid, guid: self.guid, reason: nak::I2C_NAK, data: 0, i2c: Some((*port, writes.len() as u8 + 1)) };
                }
                let mut off = 0usize;
                for (i, w) in writes.iter().enumerate() {
                    if w.dev != 0x50 || w.data.len() != 1 {
                        return Rep::Nak { rid, guid: self.guid, reason: nak::I2C_NAK, data: 0, i2c: Some((*port, i as u8 + 1)) };
                    }
                    off = usize::from(w.data[0]);
                }
                let data: Vec<u8> = (0..usize::from(*n)).map_while(|i| p.edid.get(off + i).copied()).collect();
                ack(Ack::I2cRead { port: *port, data })
            }
            Req::I2cWrite { port, dev, .. } => {
                // only the DDC/CI device (37h) accepts writes
                if *dev != 0x37 {
                    return Rep::Nak { rid, guid: self.guid, reason: nak::I2C_NAK, data: 0, i2c: Some((*port, 1)) };
                }
                ack(Ack::I2cWrite { port: *port })
            }
            Req::PowerUp { port } => {
                self.ports[usize::from(*port)].power = 1;
                ack(Ack::PowerUp { port: *port })
            }
            Req::PowerDown { port } => {
                self.ports[usize::from(*port)].power = 2;
                ack(Ack::PowerDown { port: *port })
            }
            Req::ConnStatus { .. } | Req::ResStatus { .. } | Req::SinkEvent { .. } => self.nak(rid, nak::BAD_PARAM, 0),
            Req::StreamEnc(_) => self.nak(rid, nak::BAD_PARAM, 0),
        }
    }

    /// The next packet of the reply transaction(s) for DOWN_REP, if any.
    pub fn next_down_rep(&mut self) -> Option<Vec<u8>> {
        self.down_rep.pop_front()
    }

    /// Queue an up request (a broadcast message from the DPRX): the packets for UP_REQ.
    pub fn originate(&mut self, r: &Req) {
        let h = SbHeader { lct: 1, lcr: 6, rad: vec![], broadcast: true, path: false, smt: true, emt: true, msn: self.up_msn };
        self.up_msn = !self.up_msn;
        self.ups += 1;
        for p in packets(&h, &r.encode()) {
            self.up_req.push_back(p);
        }
    }

    pub fn next_up_req(&mut self) -> Option<Vec<u8>> {
        self.up_req.pop_front()
    }

    /// An UP_REP packet written by the DPTX (the ACK of an up request).
    pub fn up_rep(&mut self, p: &[u8]) {
        if parse_hdr(p).is_some() {
            self.up_replies += 1;
        }
    }

    /// The up requests of the E2E: a plug event on port 3, the changed resources, a Panel Replay error event.
    pub fn up_events(&self) -> Vec<Req> {
        let (_, avail) = self.pbn();
        vec![
            Req::ConnStatus { port: 3, guid: self.guid, legacy: false, dp: true, msg_cap: false, input: false, peer: 3 },
            Req::ResStatus { port: 1, guid: self.guid, avail },
            Req::SinkEvent { port: 1, guid: self.guid, event: 1 },
        ]
    }
}

// ---- the E2E exchange ------------------------------------------------------------------------------------------------------------------

/// What one step of the exchange does.
#[derive(Clone, Debug)]
pub enum Step {
    /// A down request: the packets the DPTX writes to DOWN_REQ; the reply packets (their lengths) it then reads from DOWN_REP.
    Down { pkts: Vec<Vec<u8>>, reply_lens: Vec<usize>, what: &'static str },
    /// Two requests written back to back (two outstanding to the same device), then the two replies in order.
    DownPair { a: Vec<Vec<u8>>, b: Vec<Vec<u8>>, reply_lens: Vec<usize> },
    /// An up request the DPRX raises: the packet(s) the DPTX reads from UP_REQ, and the ACK reply packet(s) it writes to UP_REP.
    Up { req_lens: Vec<usize>, ack: Vec<Vec<u8>> },
}

fn hdr(msn: bool) -> SbHeader {
    SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn }
}

/// The packets of `r` as a DPTX sends them: node message (Path 0, Broadcast 0) unless the request is a path one; `msn` alternates per transaction.
pub fn request_packets(r: &Req, msn: bool) -> Vec<Vec<u8>> {
    let mut h = hdr(msn);
    if let Some(k) = sbmsg::kind(r.id()) {
        h.path = k.path == Some(true);
        h.broadcast = k.broadcast;
        if h.broadcast {
            h.lcr = 6;
        }
    }
    packets(&h, &r.encode())
}

/// The ACK a DPTX writes to UP_REP for an up request: Reply_Type 0 and the Request_Identifier, one packet.
pub fn up_ack_packets(rid: u8, msn: bool) -> Vec<Vec<u8>> {
    let h = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn };
    packets(&h, &[rid])
}

/// Run `reqs` against a fresh device and return the lengths of the reply packets of each.
fn reply_lens(dev: &mut SbDev, pkts: &[Vec<u8>]) -> Vec<usize> {
    for p in pkts {
        let _ = dev.down_write(0, p);
    }
    let mut v = vec![];
    while let Some(p) = dev.next_down_rep() {
        v.push(p.len());
    }
    v
}

/// The exchange of the E2E source: discovery and queries, remote DPCD and I2C access, power, the payload table, and the up requests of the DPRX. The device runs with
/// `pbn_per_slot`; the request bytes do not depend on it, the reply lengths are fixed by the topology.
pub fn program() -> Vec<Step> {
    fn down(dev: &mut SbDev, msn: &mut bool, r: &Req, what: &'static str, out: &mut Vec<Step>) {
        let pkts = request_packets(r, *msn);
        *msn = !*msn;
        let reply_lens = reply_lens(dev, &pkts);
        out.push(Step::Down { pkts, reply_lens, what });
    }
    let mut dev = SbDev::default();
    let mut msn = false;
    let mut out = vec![];
    let w = sbmsg::I2cWr { dev: 0x50, data: vec![0], no_stop: true, delay: 0 };
    let reqs: [(Req, &'static str); 10] = [
        (Req::GetVersion { port: 0 }, "GET_MESSAGE_TRANSACTION_VERSION"),
        (Req::LinkAddress, "LINK_ADDRESS"),
        (Req::EnumPath { port: 1 }, "ENUM_PATH_RESOURCES"),
        (Req::QueryPayload { port: 1, vcpi: 1 }, "QUERY_PAYLOAD"),
        (Req::DpcdRead { port: 1, addr: 0, n: 12 }, "REMOTE_DPCD_READ"),
        (Req::DpcdWrite { port: 1, addr: 0x600, data: vec![2] }, "REMOTE_DPCD_WRITE"),
        (Req::I2cRead { port: 1, writes: vec![w], dev: 0x50, n: 16 }, "REMOTE_I2C_READ"),
        (Req::I2cWrite { port: 1, dev: 0x37, data: vec![0x51, 0x82, 0x01, 0x10] }, "REMOTE_I2C_WRITE"),
        (Req::PowerDown { port: 1 }, "POWER_DOWN_PHY"),
        (Req::PowerUp { port: 1 }, "POWER_UP_PHY"),
    ];
    for (r, what) in &reqs {
        down(&mut dev, &mut msn, r, what, &mut out);
    }
    // two requests to the same device before either reply is read
    let (a, b) = (Req::EnumPath { port: 1 }, Req::LinkAddress);
    let (pa, pb) = (request_packets(&a, msn), request_packets(&b, !msn));
    let mut lens = reply_lens(&mut dev, &pa);
    lens.extend(reply_lens(&mut dev, &pb));
    out.push(Step::DownPair { a: pa, b: pb, reply_lens: lens });
    for (r, what) in [(Req::Alloc { port: 1, vcpi: 3, pbn: 100, sinks: vec![0] }, "ALLOCATE_PAYLOAD"), (Req::QueryPayload { port: 1, vcpi: 3 }, "QUERY_PAYLOAD"), (Req::ClearTable, "CLEAR_PAYLOAD_ID_TABLE")] {
        down(&mut dev, &mut msn, &r, what, &mut out);
    }
    for (i, e) in dev.up_events().into_iter().enumerate() {
        dev.originate(&e);
        let mut lens = vec![];
        while let Some(p) = dev.next_up_req() {
            lens.push(p.len());
        }
        out.push(Step::Up { req_lens: lens, ack: up_ack_packets(e.id(), i % 2 == 1) });
    }
    out
}

/// One operation of the E2E source's sideband program (`rtl/dp_ref/sb_rom.svh`): write a packet to DOWN_REQ (`Wreq`), read a reply message from DOWN_REP and clear DOWN_REP_MSG_RDY
/// packet by packet until the packet with EMT (`Rrep`), read an up request from UP_REQ likewise (`Rup`), write a packet to UP_REP (`Wup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Wreq { off: usize, len: usize },
    Rrep,
    Rup,
    Wup { off: usize, len: usize },
}

/// The program ROM: the packet bytes and the operation lists of the variants. Variant 0 is the clean exchange; variants 1 .. 8 are the DPTX defects of the faults 190 .. 197 (the
/// defects 195 and 196 are behaviours of the source, their lists equal variant 0).
pub struct Rom {
    pub bytes: Vec<u8>,
    pub variants: Vec<Vec<Op>>,
}

/// The fault run (190 + i) that variant `i + 1` stands for.
pub const FAULT_BASE: u8 = 190;
pub const NVARIANTS: usize = 9;

pub fn rom() -> Rom {
    let mut bytes: Vec<u8> = vec![];
    // identical packets are stored once
    let mut seen: std::collections::HashMap<Vec<u8>, usize> = std::collections::HashMap::new();
    let mut put = |p: &[u8]| -> (usize, usize) {
        let o = *seen.entry(p.to_vec()).or_insert_with(|| {
            let o = bytes.len();
            bytes.extend_from_slice(p);
            o
        });
        (o, p.len())
    };
    let steps = program();
    let hdr0 = SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
    let bad_dpcd = {
        let mut b = Req::DpcdRead { port: 1, addr: 0, n: 12 }.encode();
        b.pop();
        packets(&hdr0, &b)
    };
    let bad_enum = packets(&hdr0, &[0x10, 0x11]);
    let bad_alloc = request_packets(&Req::Alloc { port: 1, vcpi: 0, pbn: 100, sinks: vec![0] }, false);
    let bcast = packets(&SbHeader { lct: 1, lcr: 6, rad: vec![], broadcast: true, path: false, smt: true, emt: true, msn: false }, &Req::LinkAddress.encode());
    let third = request_packets(&Req::EnumPath { port: 1 }, false);
    let wrong_ack = up_ack_packets(id::RESOURCE_STATUS_NOTIFY, false);
    let mut variants = vec![];
    for v in 0..NVARIANTS {
        let mut ops = vec![];
        let mut up_seen = 0;
        for st in &steps {
            match st {
                Step::Down { pkts, what, .. } => {
                    let pk: &Vec<Vec<u8>> = match (v, *what) {
                        (1, "REMOTE_DPCD_READ") => &bad_dpcd,
                        (2, "POWER_DOWN_PHY") => &bad_enum,
                        (3, "ALLOCATE_PAYLOAD") => &bad_alloc,
                        (4, "LINK_ADDRESS") => &bcast,
                        _ => pkts,
                    };
                    for p in pk {
                        let (off, len) = put(p);
                        ops.push(Op::Wreq { off, len });
                    }
                    ops.push(Op::Rrep);
                }
                Step::DownPair { a, b, .. } => {
                    for p in a.iter().chain(b) {
                        let (off, len) = put(p);
                        ops.push(Op::Wreq { off, len });
                    }
                    if v == 5 {
                        for p in &third {
                            let (off, len) = put(p);
                            ops.push(Op::Wreq { off, len });
                        }
                        ops.push(Op::Rrep);
                    }
                    ops.push(Op::Rrep);
                    ops.push(Op::Rrep);
                }
                Step::Up { ack, .. } => {
                    ops.push(Op::Rup);
                    let pk = if v == 8 && up_seen == 0 { &wrong_ack } else { ack };
                    for p in pk {
                        let (off, len) = put(p);
                        ops.push(Op::Wup { off, len });
                    }
                    up_seen += 1;
                }
            }
        }
        variants.push(ops);
    }
    Rom { bytes, variants }
}

/// The messages the DPRX has executed when it raises its up requests: the down requests of the program.
pub fn program_downs() -> u64 {
    program().iter().map(|s| match s { Step::Down { .. } => 1, Step::DownPair { .. } => 2, Step::Up { .. } => 0 }).sum()
}

/// `rtl/dp_ref/sb_rom.svh`: the ROM as SystemVerilog functions.
pub fn rom_svh() -> String {
    let r = rom();
    let mut s = String::from("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by crates/dp/tests/sbrom.rs (DP_WRITE_SBROM=1 cargo test -p dp --test sbrom); the test fails if this file and crates/dp/src/sbdev.rs rom() disagree.\n");
    s.push_str(&format!("// The sideband program of the E2E source: {} variants (0 clean, 1 .. 8 the defects of the faults {} .. {}), {} packet bytes.\n", r.variants.len(), FAULT_BASE, FAULT_BASE + 7, r.bytes.len()));
    s.push_str("// operation word: {type[1:0], len[7:0], off[15:0]}; type 0 write a packet to DOWN_REQ, 1 read a reply message from DOWN_REP, 2 read an up request from UP_REQ, 3 write a packet to UP_REP\n");
    s.push_str("function integer sb_nops(input integer v);\n  case (v)\n");
    for (i, v) in r.variants.iter().enumerate() {
        s.push_str(&format!("    {i}: sb_nops = {};\n", v.len()));
    }
    s.push_str("    default: sb_nops = 0;\n  endcase\nendfunction\n");
    s.push_str("function [25:0] sb_op(input integer v, input integer i);\n  case (v * 256 + i)\n");
    for (vi, v) in r.variants.iter().enumerate() {
        for (i, op) in v.iter().enumerate() {
            let (t, len, off) = match *op {
                Op::Wreq { off, len } => (0, len, off),
                Op::Rrep => (1, 0, 0),
                Op::Rup => (2, 0, 0),
                Op::Wup { off, len } => (3, len, off),
            };
            s.push_str(&format!("    {}: sb_op = {{2'd{t}, 8'd{len}, 16'd{off}}};\n", vi * 256 + i));
        }
    }
    s.push_str("    default: sb_op = 26'd0;\n  endcase\nendfunction\n");
    s.push_str("function [7:0] sb_byte(input integer idx);\n  case (idx)\n");
    for (i, b) in r.bytes.iter().enumerate() {
        s.push_str(&format!("    {i}: sb_byte = 8'h{b:02x};\n"));
    }
    s.push_str("    default: sb_byte = 8'h00;\n  endcase\nendfunction\n");
    s
}

/// Keep the CRC helper linked for the generator.
pub fn data_crc(d: &[u8]) -> u8 {
    crc8(d)
}
