// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Connection Manager as a host program (USB4 Connection Manager Guide 2.0, USB4 6.7, 8.2, 8.3): enumerate a Domain over Control Packets, read the DROM, configure the Routers,
//! set up and tear down Paths for PCIe, USB3 and DP tunnels, handle hot plug. It talks to the Domain through `CmIo`: the direct `Domain` of `net.rs`, or a channel to a Carcilator
//! foreign module (`usb4-carc`). One Read or Write Request is outstanding at a time (6.4.2.3 note).

use crate::cfg::*;
use crate::ctrl::{self, Body, Cs, Ctrl, Route, ev};
use crate::drom;
use crate::net::{CM_TIMEOUT, Domain};
use crate::ops;
use crate::router::{MS, Ps, US};
use crate::tlp::Tlp;
use std::collections::{BTreeMap, VecDeque};

/// How the Connection Manager reaches the Host Router.
pub trait CmIo {
    fn send(&mut self, c: &Ctrl);
    /// The next Control Packet that arrives within `timeout`, `None` if none does.
    fn recv(&mut self, timeout: Ps) -> Option<Ctrl>;
    fn now(&self) -> Ps;
    /// Let `d` of simulation time pass.
    fn wait(&mut self, d: Ps);
}

impl CmIo for Domain {
    fn send(&mut self, c: &Ctrl) {
        self.cm_send(c)
    }

    fn recv(&mut self, timeout: Ps) -> Option<Ctrl> {
        loop {
            let t: Tlp = self.cm_wait(timeout)?;
            let d = ctrl::decode(&t);
            if let (true, Some(c)) = (d.crc_ok, d.ctrl) {
                return Some(c);
            }
        }
    }

    fn now(&self) -> Ps {
        self.now
    }

    fn wait(&mut self, d: Ps) {
        self.run_for(d)
    }
}

/// The DP bandwidth allocation policy of the Connection Manager (10.7): the bandwidth (in units of the Granularity) the DP tunnels of the Domain may use together and what each
/// DP IN Adapter is allocated ("defined here": the specification leaves the algorithm to the Connection Manager).
#[derive(Clone, Debug, Default)]
pub struct DpBwPolicy {
    pub capacity: u32,
    pub alloc: BTreeMap<u8, u32>,
}

impl DpBwPolicy {
    pub fn new(capacity: u32) -> DpBwPolicy {
        DpBwPolicy { capacity, alloc: BTreeMap::new() }
    }

    /// What the DP IN Adapter `a` could be allocated: the capacity less what the other Adapters hold.
    pub fn available_to(&self, a: u8) -> u32 {
        self.capacity.saturating_sub(self.alloc.iter().filter(|(k, _)| **k != a).map(|(_, v)| *v).sum::<u32>())
    }
}

/// What can go wrong with one Configuration Space access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CmErr {
    /// The Router answered with this Notification (Event Code, Event Info) instead of a Response.
    Notif(u8, u8),
    Timeout,
    /// An operation finished with this Status.
    Status(u32),
    NotSupported,
    Depth,
    Other(String),
}

pub type Res<T> = Result<T, CmErr>;

/// One Adapter as the Connection Manager sees it.
#[derive(Clone, Debug)]
pub struct AdpInfo {
    pub number: u8,
    pub kind: Kind,
    pub max_in_hopid: u8,
    pub max_out_hopid: u8,
    pub total_buffers: u16,
    pub plugged: bool,
    pub counter_sets: u16,
}

/// One Router of the Domain.
#[derive(Clone, Debug)]
pub struct RouterInfo {
    /// Lane 0 Adapter Numbers from the Host Router down to this Router (empty for the Host Router).
    pub path: Vec<u8>,
    pub depth: u8,
    pub uuid: u64,
    pub usb4_version: u8,
    pub max_adapter: u8,
    pub upstream: u8,
    pub adapters: Vec<AdpInfo>,
    pub drom: Option<drom::Drom>,
    pub drom_defects: Vec<drom::Defect>,
    pub caps: Vec<(u8, bool, bool)>,
    next_hop: BTreeMap<u8, u8>,
    buf_left: BTreeMap<u8, u32>,
    pub pcie_on: bool,
    pub usb3_on: bool,
}

impl RouterInfo {
    pub fn route(&self) -> Route {
        Route::to_router(&self.path)
    }

    pub fn adapters_of(&self, k: Kind) -> Vec<u8> {
        self.adapters.iter().filter(|a| a.kind == k).map(|a| a.number).collect()
    }

    pub fn lane0_dfps(&self) -> Vec<u8> {
        self.adapters.iter().filter(|a| matches!(a.kind, Kind::Lane { upstream: false, lane1: false })).map(|a| a.number).collect()
    }
}

/// One Router's part of a Path: the Path Configuration Space entry to write at the ingress Adapter.
#[derive(Clone, Copy, Debug)]
pub struct PathHop {
    pub router: usize,
    pub in_adp: u8,
    pub in_hop: u8,
    pub out_adp: u8,
    pub out_hop: u8,
}

/// A tunnel the Connection Manager set up: the Paths of both directions.
#[derive(Clone, Debug)]
pub struct Tunnel {
    pub kind: &'static str,
    pub paths: Vec<Vec<PathHop>>,
}

/// The Connection Manager.
pub struct Cm<I: CmIo> {
    pub io: I,
    pub routers: Vec<RouterInfo>,
    pub tunnels: Vec<Tunnel>,
    pub events: VecDeque<Ctrl>,
    sn: u8,
    pub log: Vec<String>,
    pub seq_notif: bool,
    pub notif_timeout_ms: u8,
    pub retry_limit: Option<u8>,
    /// Weight / priority of the Paths this CM sets up ("defined here").
    pub weight: u8,
    pub accepted_hp: u32,
    /// Do not acknowledge Notifications (a test of the retransmission rules).
    pub noack: bool,
    /// Hot Plug Event Packets are not acknowledged (Router retransmission and one-pending tests).
    pub noack_hp: bool,
    /// Path Credits Allocated of the flow controlled Paths this CM sets up.
    pub credits: u8,
    /// A defect of this Connection Manager (`+USB4_CMFAULT`): 3: the Estimated BW of a DP IN Adapter is 4 units too low, 4: it ignores what the other DP tunnels hold, 5: CM Ack is
    /// cleared without waiting for DPTX Req = 0; 1: the USB3 Allocated Bandwidth is written without the Request / Ack handshake, 2: Time Posting is activated without
    /// the Time Disruption bit.
    pub bw_fault: u8,
}

pub fn decode_kind(cs2: u32) -> Kind {
    // sub-type 7:0, version 15:8, protocol 23:16 (Table 8-10); Lane 1 / upstream are told apart by the CM from the number
    match ((cs2 >> 16) & 0xff, (cs2 >> 8) & 0xff, cs2 & 0xff) {
        (0, 0, 1) => Kind::Lane { upstream: false, lane1: false },
        (0, 0, 2) => Kind::HostInterface,
        (0x10, 1, 1) => Kind::PcieDown,
        (0x10, 1, 2) => Kind::PcieUp,
        (0x0e, 1, 1) => Kind::DpIn,
        (0x0e, 1, 2) => Kind::DpOut,
        (0x0e, 1, 3) => Kind::DpOutAux,
        (0x20, 1, 1) => Kind::Usb3GxDown,
        (0x20, 1, 2) => Kind::Usb3GxUp,
        (0x21, 1, 1) => Kind::Usb3GtDown,
        (0x21, 1, 2) => Kind::Usb3GtUp,
        _ => Kind::Unsupported,
    }
}

impl<I: CmIo> Cm<I> {
    pub fn new(io: I) -> Cm<I> {
        Cm { io, routers: vec![], tunnels: vec![], events: VecDeque::new(), sn: 0, log: vec![], seq_notif: true, notif_timeout_ms: 10, retry_limit: None, weight: 4, accepted_hp: 0, noack: false, noack_hp: false, credits: 8, bw_fault: 0 }
    }

    fn next_sn(&mut self) -> u8 {
        self.sn = (self.sn + 1) & 3;
        self.sn
    }

    /// Answer a Notification that needs an acknowledgement and queue it (6.6).
    fn on_packet(&mut self, c: Ctrl) {
        match &c.body {
            Body::Notif { code, sq, .. } if ev::needs_ack(*code) && !self.noack => {
                let r = c.route.request();
                let ack = if self.seq_notif { Ctrl { route: r, body: Body::EnhNotifAck { sq: *sq } } } else { Ctrl { route: r, body: Body::NotifAck } };
                self.io.send(&ack);
            }
            Body::HotPlug { adp, unplug } if !self.noack_hp => {
                let ack = ctrl::hot_plug_ack(c.route, *adp, *unplug);
                self.io.send(&ack);
                self.accepted_hp += 1;
            }
            _ => {}
        }
        self.events.push_back(c);
    }

    /// One Request / Response exchange with the Router at `route`; Notifications that arrive meanwhile go to `events`.
    pub fn xact(&mut self, req: Ctrl) -> Res<Ctrl> {
        self.io.send(&req);
        let (want_cs, want_adp, want_addr, want_sn, want_pdf) = match &req.body {
            Body::ReadReq { addr, adp, cs, sn, .. } => (*cs, *adp, *addr, *sn, ctrl::PDF_READ),
            Body::WriteReq { addr, adp, cs, sn, .. } => (*cs, *adp, *addr, *sn, ctrl::PDF_WRITE),
            _ => return Err(CmErr::Other("not a request".into())),
        };
        let start = self.io.now();
        loop {
            let left = CM_TIMEOUT.saturating_sub(self.io.now() - start);
            if left == 0 {
                self.log.push(format!("timeout: {:?} {:?} adp {want_adp} addr {want_addr:#x}", req.route, want_cs));
                return Err(CmErr::Timeout);
            }
            let Some(c) = self.io.recv(left) else {
                self.log.push(format!("timeout: {:?} {:?} adp {want_adp} addr {want_addr:#x}", req.route, want_cs));
                return Err(CmErr::Timeout);
            };
            match &c.body {
                Body::ReadResp { cs, adp, addr, sn, .. } if want_pdf == ctrl::PDF_READ && *cs == want_cs && *addr == want_addr && *sn == want_sn && (want_cs == Cs::Router || *adp == want_adp) => return Ok(c),
                Body::WriteResp { cs, adp, addr, sn, .. } if want_pdf == ctrl::PDF_WRITE && *cs == want_cs && *addr == want_addr && *sn == want_sn && (want_cs == Cs::Router || *adp == want_adp) => return Ok(c),
                Body::Notif { code, info, .. } if (*code <= ev::ERR_LOCK && *code != ev::HP_ACK) && !matches!(*code, ev::ERR_HEC | ev::ERR_FC | ev::ERR_LINK | ev::ERR_PLUG) => {
                    let (code, info) = (*code, *info);
                    self.on_packet(c);
                    return Err(CmErr::Notif(code, info));
                }
                _ => self.on_packet(c),
            }
        }
    }

    pub fn read(&mut self, path: &[u8], cs: Cs, adp: u8, addr: u16, n: u8) -> Res<Vec<u32>> {
        let sn = self.next_sn();
        let req = Ctrl { route: Route::to_router(path), body: Body::ReadReq { addr, size: n, adp, cs, sn } };
        match self.xact(req)?.body {
            Body::ReadResp { data, .. } => Ok(data),
            _ => Err(CmErr::Other("bad response".into())),
        }
    }

    pub fn write(&mut self, path: &[u8], cs: Cs, adp: u8, addr: u16, data: &[u32]) -> Res<()> {
        let sn = self.next_sn();
        let req = Ctrl { route: Route::to_router(path), body: Body::WriteReq { addr, size: data.len() as u8, adp, cs, sn, data: data.to_vec() } };
        self.xact(req).map(|_| ())
    }

    /// Wait for a Notification matching `f`; other packets are processed.
    pub fn wait_event(&mut self, timeout: Ps, f: impl Fn(&Ctrl) -> bool) -> Option<Ctrl> {
        let start = self.io.now();
        loop {
            if let Some(p) = self.events.iter().position(&f) {
                return self.events.remove(p);
            }
            let left = timeout.saturating_sub(self.io.now() - start);
            if left == 0 {
                return None;
            }
            let c = self.io.recv(left)?;
            self.on_packet(c);
        }
    }

    /// A Router Operation (8.3.1): write Data, Metadata and Opcode with OV = 1, wait for ROP_CMPLT, read back Metadata, Opcode (Status, ONS) and Data.
    pub fn router_op(&mut self, path: &[u8], op: u16, meta: u32, data: &[u32]) -> Res<(u32, Vec<u32>)> {
        let mut w = vec![0u32; 18];
        w[..data.len().min(16)].copy_from_slice(&data[..data.len().min(16)]);
        w[16] = meta;
        w[17] = op as u32 | rtr::OV;
        self.write(path, Cs::Router, 0, rtr::DATA0 as u16, &w)?;
        let r = Route::to_router(path);
        let got = self.wait_event(CM_TIMEOUT, |c| c.route.topo == r.topo && matches!(c.body, Body::Notif { code: ev::ROP_CMPLT, info: 0, .. }));
        let rd = self.read(path, Cs::Router, 0, rtr::DATA0 as u16, 18)?;
        if got.is_none() {
            return Err(CmErr::Timeout);
        }
        let opw = rd[17];
        if opw & rtr::ONS != 0 {
            return Err(CmErr::NotSupported);
        }
        let st = (opw >> 24) & 0x3f;
        if st != 0 {
            return Err(CmErr::Status(st));
        }
        Ok((rd[16], rd[..16].to_vec()))
    }

    fn router_idx(&self, path: &[u8]) -> Option<usize> {
        self.routers.iter().position(|r| r.path == path)
    }

    /// Enumerate the Host Router and everything below it.
    pub fn enumerate_domain(&mut self) -> Res<()> {
        if self.routers.is_empty() {
            self.enumerate_router(&[], 0)?;
        }
        let mut i = 0;
        while i < self.routers.len() {
            let ri = self.routers[i].clone();
            for dfp in ri.lane0_dfps() {
                let mut p = ri.path.clone();
                let plugged = self.read(&ri.path, Cs::Adapter, dfp, adp::CS_4 as u16, 1).map(|v| v[0] & adp::PLUGGED != 0).unwrap_or(false);
                if !plugged {
                    continue;
                }
                // unlock the DFP, then enumerate (6.7, Guide 3.2.1)
                let v = self.read(&ri.path, Cs::Adapter, dfp, adp::CS_4 as u16, 1)?[0];
                self.write(&ri.path, Cs::Adapter, dfp, adp::CS_4 as u16, &[v & !adp::LOCK])?;
                p.push(dfp);
                if self.router_idx(&p).is_some() {
                    continue;
                }
                match self.enumerate_router(&p, ri.depth + 1) {
                    Ok(()) | Err(CmErr::Depth) => {}
                    Err(CmErr::Notif(ev::ERR_ENUM, _)) | Err(CmErr::Notif(ev::ERR_NUA, _)) => {
                        self.log.push(format!("{p:?}: already enumerated / not connected"));
                    }
                    Err(e) => return Err(e),
                }
            }
            i += 1;
        }
        Ok(())
    }

    /// Enumerate one Router (Guide 3.2.1): read, enumerate with one Write Request, wait for Router Ready, scan Adapters, read the DROM, set capabilities, enable tunneling.
    pub fn enumerate_router(&mut self, path: &[u8], depth: u8) -> Res<()> {
        if depth > 5 {
            return Err(CmErr::Depth);
        }
        let cs = self.read(path, Cs::Router, 0, 0, 5)?;
        let version = (cs[4] >> 24) as u8;
        let upstream = ((cs[1] >> 8) & 0x3f) as u8;
        let max_adapter = ((cs[1] >> 14) & 0x3f) as u8;
        let topo = Route::to_router(path).topo;
        let w = [(cs[1] & !(7 << 20)) | ((depth as u32) << 20), topo as u32, ((topo >> 32) as u32 & 0x00ff_ffff) | rtr::TOPO_VALID, (cs[4] & !(0xff << 8) & !0xff) | (0x20 << 8) | self.notif_timeout_ms as u32];
        let host = path.is_empty();
        self.write(path, Cs::Router, 0, 1, &w)?;
        // Router Ready: ROP_CMPLT with Event Info 01h, then read the bit
        let route = Route::to_router(path);
        let _ = self.wait_event(20 * MS, |c| c.route.topo == route.topo && matches!(c.body, Body::Notif { code: ev::ROP_CMPLT, info: 1, .. }));
        let r6 = self.read(path, Cs::Router, 0, rtr::CS_6 as u16, 1)?[0];
        if r6 & rtr::RR == 0 {
            return Err(CmErr::Other("Router Ready not set".into()));
        }
        let uuid = (self.read(path, Cs::Router, 0, rtr::UUID_HIGH as u16, 2)?.iter().fold(0u64, |a, v| (a << 32) | *v as u64)).rotate_left(0);
        // Adapters
        let mut adapters = vec![];
        let mut next_hop = BTreeMap::new();
        let mut buf_left = BTreeMap::new();
        for n in 1..=max_adapter {
            let a = match self.read(path, Cs::Adapter, n, 0, 6) {
                Ok(a) => a,
                Err(CmErr::Notif(ev::ERR_ADDR, _)) => continue,
                Err(e) => return Err(e),
            };
            let mut kind = decode_kind(a[2]);
            if let Kind::Lane { .. } = kind {
                let lane1 = adapters.last().is_some_and(|p: &AdpInfo| matches!(p.kind, Kind::Lane { lane1: false, .. }));
                let up = n == upstream || (n == upstream + 1 && !host && lane1);
                kind = Kind::Lane { upstream: up, lane1 };
            }
            let total = ((a[4] >> 20) & 0x3ff) as u16;
            adapters.push(AdpInfo { number: n, kind, max_in_hopid: (a[5] & 0x7f) as u8, max_out_hopid: ((a[5] >> 11) & 0x7f) as u8, total_buffers: total, plugged: a[4] & adp::PLUGGED != 0, counter_sets: ((a[1] >> 8) & 0x7ff) as u16 });
            next_hop.insert(n, if kind == Kind::HostInterface { 1 } else { 8 });
            buf_left.insert(n, (total as u32).saturating_sub(4));
        }
        let info = RouterInfo { path: path.to_vec(), depth, uuid, usb4_version: version, max_adapter, upstream, adapters, drom: None, drom_defects: vec![], caps: vec![], next_hop, buf_left, pcie_on: false, usb3_on: false };
        self.routers.push(info);
        let ri = self.routers.len() - 1;
        // capabilities (Get / Set Capabilities)
        if let Ok((meta, data)) = self.router_op(path, ops::OP_GET_CAPS, 0, &[]) {
            let max = (meta & 0xff) as u8;
            let mut caps = vec![];
            for i in 1..=max {
                let (dw, bit) = ((i / 16) as usize, 2 * (i % 16) as u32);
                caps.push((i, (data[dw] >> bit) & 1 == 1, (data[dw] >> (bit + 1)) & 1 == 1));
            }
            self.routers[ri].caps = caps.clone();
            for (i, sup, _) in caps {
                let want = match i {
                    ops::CAP_HOT_PLUG_FAILURE => true,
                    ops::CAP_SEQ_BIT => self.seq_notif,
                    ops::CAP_RETRY_LIMIT => self.retry_limit.is_some(),
                    _ => false,
                };
                if sup && want {
                    let d = if i == ops::CAP_RETRY_LIMIT { vec![self.retry_limit.unwrap_or(0) as u32] } else { vec![] };
                    self.router_op(path, ops::OP_SET_CAPS, i as u32 | (1 << 8), &d)?;
                    if i == ops::CAP_SEQ_BIT {
                        // from now on the Router sends the Sequence bit and expects an Enhanced Notification Acknowledgement
                    }
                }
            }
        }
        // PCIe downstream entries: one execution per entry, then one more to see the index wrap
        let nds = self.routers[ri].adapters_of(Kind::PcieDown).len();
        if nds > 0 {
            for _ in 0..=nds {
                let _ = self.router_op(path, ops::OP_PCIE_DS_ENTRY, 0, &[]);
            }
        }
        // DROM (Device Routers always have one; Host Routers may)
        self.read_drom(ri);
        // enable tunneling and Configuration Valid (Guide 3.2.3)
        if !host {
            let r = self.routers[ri].clone();
            let mut v = self.read(path, Cs::Router, 0, rtr::CS_5 as u16, 1)?[0];
            if !r.adapters_of(Kind::PcieUp).is_empty() {
                v |= rtr::PTO;
                self.routers[ri].pcie_on = true;
            }
            if !r.adapters_of(Kind::Usb3GxUp).is_empty() {
                v |= rtr::UTO;
                self.routers[ri].usb3_on = true;
            }
            v |= rtr::CV;
            self.write(path, Cs::Router, 0, rtr::CS_5 as u16, &[v])?;
            let got = self.wait_event(60 * MS, |c| c.route.topo == route.topo && matches!(c.body, Body::Notif { code: ev::ROP_CMPLT, info: 2, .. }));
            if got.is_none() {
                return Err(CmErr::Timeout);
            }
            let r6 = self.read(path, Cs::Router, 0, rtr::CS_6 as u16, 1)?[0];
            if r6 & rtr::CR == 0 {
                return Err(CmErr::Other("Configuration Ready not set".into()));
            }
        }
        // aggregate the Lane Adapters of every connected USB4 Port (Guide 7.1)
        for d in self.routers[ri].lane0_dfps() {
            let pc = (adp::CAPS + lane::LEN + tmua::LEN) as u16;
            let _ = pc;
            let l = (adp::CAPS + lane::CS_1) as u16;
            if let Ok(v) = self.read(path, Cs::Adapter, d, l, 1) {
                let _ = self.write(path, Cs::Adapter, d, l, &[v[0] | lane::LB]);
            }
        }
        Ok(())
    }

    fn read_drom(&mut self, ri: usize) {
        let path = self.routers[ri].path.clone();
        let mut img = vec![];
        let first = self.router_op(&path, ops::OP_DROM_READ, (16 << 15) as u32, &[]);
        let Ok((_, d0)) = first else { return };
        for w in d0.iter().take(16) {
            img.extend_from_slice(&w.to_le_bytes());
        }
        let len = (u16::from_le_bytes([img[14], img[15]]) & 0x0fff) as usize + drom::OFF_VERSION;
        let mut dw = 16usize;
        while img.len() < len {
            let n = ((len - img.len()).div_ceil(4)).min(16);
            let Ok((_, d)) = self.router_op(&path, ops::OP_DROM_READ, ((dw as u32) << 2) | ((n as u32) << 15), &[]) else { return };
            for w in d.iter().take(n) {
                img.extend_from_slice(&w.to_le_bytes());
            }
            dw += n;
        }
        img.truncate(len);
        self.routers[ri].drom_defects = drom::check(&img);
        self.routers[ri].drom = drom::parse(&img);
    }

    /// The Routers on the tree path from Router `a` to Router `b` (indices), `a` first, `b` last.
    fn tree_path(&self, a: usize, b: usize) -> Vec<usize> {
        let (pa, pb) = (&self.routers[a].path, &self.routers[b].path);
        let mut l = 0;
        while l < pa.len() && l < pb.len() && pa[l] == pb[l] {
            l += 1;
        }
        let mut v = vec![];
        for k in (l..=pa.len()).rev() {
            v.push(self.router_idx(&pa[..k]).unwrap());
        }
        for k in (l + 1)..=pb.len() {
            v.push(self.router_idx(&pb[..k]).unwrap());
        }
        v
    }

    fn alloc_hop(&mut self, r: usize, adp: u8) -> Res<u8> {
        let ri = &mut self.routers[r];
        let max = ri.adapters.iter().find(|a| a.number == adp).map(|a| a.max_in_hopid).unwrap_or(0);
        let h = ri.next_hop.get_mut(&adp).ok_or(CmErr::Other("no adapter".into()))?;
        if *h > max {
            return Err(CmErr::Other("out of HopIDs".into()));
        }
        let v = *h;
        *h += 1;
        Ok(v)
    }

    /// Build the hop list of a Path from the protocol Adapter `src_adp` of router `a` to the protocol Adapter `dst_adp` of router `b`. `src_hop` / `dst_hop` are the HopIDs the
    /// two protocol Adapters use (their own ingress HopID, and the HopID they receive with).
    pub fn plan_path(&mut self, a: usize, src_adp: u8, src_hop: u8, b: usize, dst_adp: u8, dst_hop: u8) -> Res<Vec<PathHop>> {
        let rs = self.tree_path(a, b);
        let mut hops = vec![];
        let mut cur_in = src_adp;
        let mut cur_hop = src_hop;
        for (k, &r) in rs.iter().enumerate() {
            let last = k + 1 == rs.len();
            let (out_adp, out_hop) = if last {
                (dst_adp, dst_hop)
            } else {
                let nxt = rs[k + 1];
                // leaving through the Lane 0 Adapter that faces `nxt`; entering `nxt` on its upstream Lane 0 Adapter or, going up, on the DFP of the parent
                let (rp, np) = (&self.routers[r].path, &self.routers[nxt].path);
                let (egress, ingress_next) = if np.len() > rp.len() { (np[rp.len()], self.routers[nxt].upstream) } else { (self.routers[r].upstream, *rp.last().unwrap()) };
                let h = self.alloc_hop(nxt, ingress_next)?;
                // the DFP side of a lane is always the Lane 0 Adapter; upstream Lane 0 is `upstream`
                let _ = h;
                hops.push(PathHop { router: r, in_adp: cur_in, in_hop: cur_hop, out_adp: egress, out_hop: h });
                cur_in = ingress_next;
                cur_hop = h;
                continue;
            };
            hops.push(PathHop { router: r, in_adp: cur_in, in_hop: cur_hop, out_adp, out_hop });
        }
        Ok(hops)
    }

    /// Write the Path entries of a planned Path, destination first (Guide 5.2).
    pub fn program_path(&mut self, hops: &[PathHop], credits: u8, prio: u8, weight: u8, ifc_lane: bool) -> Res<()> {
        for h in hops.iter().rev() {
            let path = self.routers[h.router].path.clone();
            let in_lane = self.routers[h.router].adapters.iter().any(|a| a.number == h.in_adp && a.kind.is_lane());
            let out_lane = self.routers[h.router].adapters.iter().any(|a| a.number == h.out_adp && a.kind.is_lane());
            let mut c = 0u8;
            if in_lane && ifc_lane {
                let left = self.routers[h.router].buf_left.get_mut(&h.in_adp).unwrap();
                c = credits.min(*left as u8);
                *left -= c as u32;
            }
            let e = PathEntry { out_hopid: h.out_hop, out_adapter: h.out_adp, credits: c, valid: true, weight, priority: prio, ifc: in_lane && ifc_lane, efc: out_lane && ifc_lane, ..Default::default() };
            self.write(&path, Cs::Path, h.in_adp, (2 * h.in_hop as u16) & 0x1fff, &e.dws())?;
        }
        Ok(())
    }

    /// Tear a Path down from the destination end to the source end (5.4): clear Valid in every ingress entry.
    pub fn teardown_path(&mut self, hops: &[PathHop]) -> Res<()> {
        for h in hops.iter().rev() {
            let path = self.routers[h.router].path.clone();
            let cur = self.read(&path, Cs::Path, h.in_adp, 2 * h.in_hop as u16, 2)?;
            let mut e = PathEntry::from_dws([cur[0], cur[1]]);
            e.valid = false;
            self.write(&path, Cs::Path, h.in_adp, 2 * h.in_hop as u16, &e.dws())?;
        }
        Ok(())
    }

    /// Set up a bidirectional PCIe tunnel between the Host Router and the Device Router `dev` (Guide 5.3): Host Downstream PCIe Adapter paired with the Port on the way to `dev`,
    /// Device Upstream PCIe Adapter.
    pub fn setup_pcie(&mut self, dev: usize) -> Res<usize> {
        let host_adp = self.paired_host_adapter(dev, Kind::PcieDown)?;
        let dev_adp = *self.routers[dev].adapters_of(Kind::PcieUp).first().ok_or(CmErr::NotSupported)?;
        // Extended Encapsulation when both Routers are Version 2 (11.1.1.1.3 CM note)
        if self.routers[0].usb4_version >= 0x40 && self.routers[dev].usb4_version >= 0x40 {
            for (r, ad) in [(0usize, host_adp), (dev, dev_adp)] {
                let path = self.routers[r].path.clone();
                let off = adp::CAPS as u16 + pcie::CS_1 as u16;
                let v = self.read(&path, Cs::Adapter, ad, off, 1)?[0];
                self.write(&path, Cs::Adapter, ad, off, &[v | pcie::EE])?;
            }
        }
        self.setup_bidir("pcie", 0, host_adp, dev, dev_adp, self.credits)
    }

    pub fn setup_usb3(&mut self, dev: usize) -> Res<usize> {
        let host_adp = self.paired_host_adapter(dev, Kind::Usb3GxDown)?;
        let dev_adp = *self.routers[dev].adapters_of(Kind::Usb3GxUp).first().ok_or(CmErr::NotSupported)?;
        self.setup_bidir("usb3", 0, host_adp, dev, dev_adp, self.credits)
    }

    /// The Downstream protocol Adapter of the Host Router paired with the USB4 Port on the way to `dev` (5.2.5).
    fn paired_host_adapter(&self, dev: usize, k: Kind) -> Res<u8> {
        let first = *self.routers[dev].path.first().ok_or(CmErr::NotSupported)?;
        let host = &self.routers[0];
        let lanes = host.lane0_dfps();
        let idx = lanes.iter().position(|l| *l == first).ok_or(CmErr::NotSupported)?;
        host.adapters_of(k).get(idx).copied().ok_or(CmErr::NotSupported)
    }

    fn setup_bidir(&mut self, kind: &'static str, a: usize, a_adp: u8, b: usize, b_adp: u8, credits: u8) -> Res<usize> {
        let (ah_tx, bh_tx) = (self.alloc_hop(a, a_adp)?, self.alloc_hop(b, b_adp)?);
        // forward: a_adp -> b_adp, entering b's adapter with hop `bh_rx`; the destination Adapter's out HopID is the HopID the Adapter receives on (here = its own tx hop id of the reverse path)
        let fwd = self.plan_path(a, a_adp, ah_tx, b, b_adp, bh_tx)?;
        let rev = self.plan_path(b, b_adp, bh_tx, a, a_adp, ah_tx)?;
        self.program_path(&fwd, credits, 2, self.weight, true)?;
        self.program_path(&rev, credits, 2, self.weight, true)?;
        let p = [a_adp, b_adp];
        let _ = p;
        // enable the Protocol Adapter at the Device end: PCIe / USB3 Valid + Path Enable
        if kind == "usb3" {
            for (r, ad) in [(a, a_adp), (b, b_adp)] {
                let path = self.routers[r].path.clone();
                let off = adp::CAPS as u16 + usb3::CS_0 as u16;
                let v = self.read(&path, Cs::Adapter, ad, off, 1)?[0];
                self.write(&path, Cs::Adapter, ad, off, &[v | usb3::VALID | usb3::PE])?;
            }
        }
        self.tunnels.push(Tunnel { kind, paths: vec![fwd, rev] });
        Ok(self.tunnels.len() - 1)
    }

    /// DP tunnel between a DP IN Adapter of the Host Router and the DP OUT / DP OUT AUX Adapters of `dev` (Guide 6): main link Path and the two AUX Paths.
    pub fn setup_dp(&mut self, dev: usize) -> Res<usize> {
        self.setup_dp_n(dev, 0, 0)
    }

    /// The same for the `n_in`-th DP IN Adapter of the Host Router (a Host Router may have several) and the `n_out`-th DP OUT Adapter of `dev`.
    pub fn setup_dp_n(&mut self, dev: usize, n_in: usize, n_out: usize) -> Res<usize> {
        let dp_in = *self.routers[0].adapters_of(Kind::DpIn).get(n_in).ok_or(CmErr::NotSupported)?;
        let dp_out = *self.routers[dev].adapters_of(Kind::DpOut).get(n_out).ok_or(CmErr::NotSupported)?;
        let dp_aux = *self.routers[dev].adapters_of(Kind::DpOutAux).get(n_out).ok_or(CmErr::NotSupported)?;
        // allocate the DP resource and discover (Query / Allocate DP Resource)
        self.router_op(&[], ops::OP_ALLOC_DP, dp_in as u32, &[])?;
        let aux_hop = 8u8; // AUX Tx / Rx HopID are 8 (ADP_DP_CS_1): the video HopID is the next one
        self.routers[0].next_hop.insert(dp_in, 9);
        let v_hop = self.alloc_hop(0, dp_in)?; // AUX Tx / Rx HopID are 8 (ADP_DP_CS_1)
        let main = self.plan_path(0, dp_in, v_hop, dev, dp_out, 8)?;
        let aux_fwd = self.plan_path(0, dp_in, aux_hop, dev, dp_aux, 8)?;
        let aux_rev = self.plan_path(dev, dp_aux, 8, 0, dp_in, aux_hop)?;
        // 5.3.2: the DP main link Path has Flow Control Disabled (CM note), the AUX Paths are flow controlled
        self.program_path(&main, 0, 3, self.weight, false)?;
        self.program_path(&aux_fwd, 4, 1, 2, true)?;
        self.program_path(&aux_rev, 4, 1, 2, true)?;
        let path0 = self.routers[0].path.clone();
        let off = adp::CAPS as u16 + dpa::CS_0 as u16;
        let v = self.read(&path0, Cs::Adapter, dp_in, off, 1)?[0];
        self.write(&path0, Cs::Adapter, dp_in, off, &[(v & !(0x7f << 16)) | ((v_hop as u32) << 16) | dpa::AE | dpa::VE])?;
        self.tunnels.push(Tunnel { kind: "dp", paths: vec![main, aux_fwd, aux_rev] });
        Ok(self.tunnels.len() - 1)
    }

    pub fn teardown_tunnel(&mut self, t: usize) -> Res<()> {
        let tun = self.tunnels[t].clone();
        for p in &tun.paths {
            self.teardown_path(p)?;
        }
        Ok(())
    }

    /// Enable Enhanced Uni-Directional time synchronization on the Link between a Router and the Router `child` below it (7.3.1.3, ECN "Configuration and Behavior When TMU is
    /// Disabled"): not when the child reports Time Synchronization Protocol Not Supported or when either Router is Version 1; Upstream Facing Port first, then the Downstream Facing
    /// Port. Returns whether it was enabled.
    pub fn enable_tmu(&mut self, child: usize, dir_switch_n: u8, interval_us: u16) -> Res<bool> {
        let cpath = self.routers[child].path.clone();
        let parent_path = cpath[..cpath.len() - 1].to_vec();
        let parent = self.router_idx(&parent_path).ok_or(CmErr::Other("no parent".into()))?;
        let cs0 = self.read(&cpath, Cs::Router, 0, (rtr::TMU_CAP + tmur::CS_0) as u16, 1)?[0];
        let both_v2 = self.routers[child].usb4_version >= 0x40 && self.routers[parent].usb4_version >= 0x40;
        if !crate::tmu::tmu_enable_allowed(cs0 & tmur::NOT_SUPPORTED != 0, both_v2, true) {
            return Ok(false);
        }
        let off = (adp::CAPS + lane::LEN + tmua::CS_8) as u16;
        let data = [tmua::EUDM, ((interval_us as u32) << 16) | ((dir_switch_n as u32) << 8)];
        let up = self.routers[child].upstream;
        self.write(&cpath, Cs::Adapter, up, off, &data)?;
        let dfp = *cpath.last().unwrap();
        self.write(&parent_path, Cs::Adapter, dfp, off, &data)?;
        Ok(true)
    }

    /// Set the DP IN Adapters of the Host Router up for DP BW Allocation Mode (10.7): CM BW Allocation Mode Support, Granularity 1 Gbps, the Estimated BW of each.
    pub fn dp_bw_init(&mut self, pol: &mut DpBwPolicy) -> Res<()> {
        for a in self.routers[0].adapters_of(Kind::DpIn) {
            pol.alloc.insert(a, 0);
            self.dp_bw_set_estimate(pol, a, false)?;
        }
        Ok(())
    }

    /// Write the Estimated BW of the DP IN Adapter `a` (the bandwidth available to it, including what is allocated to it, CM note 10.7.2.1); `ack` is the CM Ack bit to leave.
    fn dp_bw_set_estimate(&mut self, pol: &DpBwPolicy, a: u8, ack: bool) -> Res<()> {
        let off = (adp::CAPS + dpa::CS_2) as u16;
        let v = self.read(&[], Cs::Adapter, a, off, 1)?[0];
        let avail = if self.bw_fault == 4 { pol.capacity } else { pol.available_to(a) };
        let est = if self.bw_fault == 3 { avail.saturating_sub(4) } else { avail };
        let v = (v & !(0xff << 24) & !dpa::ACK) | (est.min(255) << 24) | dpa::CMMS | (2 << dpa::GR_SHIFT) | if ack { dpa::ACK } else { 0 };
        self.write(&[], Cs::Adapter, a, off, &[v])
    }

    /// Serve one DP_BW Notification Packet (10.7.3, Figure 10-70): read the Requested BW, allocate, write the Allocated BW, set CM Ack, wait for DPTX Req = 0, clear CM Ack and
    /// update the Estimated BW of every DP IN Adapter. Returns `(adapter, requested, allocated)`; `requested` is 0 for the notification of the mode being enabled; `None` when no
    /// DP_BW Notification Packet came within `timeout`.
    pub fn dp_bw_serve(&mut self, pol: &mut DpBwPolicy, timeout: Ps) -> Res<Option<(u8, u8, u32)>> {
        let Some(n) = self.wait_event(timeout, |c| matches!(c.body, Body::Notif { code: ev::DP_BW, .. })) else { return Ok(None) };
        let Body::Notif { info: a, .. } = n.body else { return Ok(None) };
        let cs8 = (adp::CAPS + dpa::CS_8) as u16;
        let v = self.read(&[], Cs::Adapter, a, cs8, 1)?[0];
        if v & dpa::DR == 0 {
            return Ok(Some((a, 0, pol.alloc.get(&a).copied().unwrap_or(0))));
        }
        let req = v & 0xff;
        let cur = pol.alloc.get(&a).copied().unwrap_or(0);
        // a request not above the allocation is granted as asked; more is allocated from what is available (CM note 10.7.3)
        let avail = if self.bw_fault == 4 { pol.capacity } else { pol.available_to(a) };
        let new = if req <= cur { req } else { req.min(avail) };
        self.write(&[], Cs::Adapter, a, (adp::CAPS + dpa::STATUS) as u16, &[new << 24])?;
        pol.alloc.insert(a, new);
        let cs2 = (adp::CAPS + dpa::CS_2) as u16;
        let c = self.read(&[], Cs::Adapter, a, cs2, 1)?[0];
        self.write(&[], Cs::Adapter, a, cs2, &[c | dpa::ACK])?;
        if self.bw_fault != 5 {
            let mut ok = false;
            for _ in 0..100 {
                if self.read(&[], Cs::Adapter, a, cs8, 1)?[0] & dpa::DR == 0 {
                    ok = true;
                    break;
                }
                self.io.wait(20 * US);
            }
            if !ok {
                return Err(CmErr::Other(format!("DPTX Req of adapter {a} did not clear")));
            }
        }
        self.dp_bw_set_estimate(pol, a, false)?;
        let others: Vec<u8> = pol.alloc.keys().copied().filter(|k| *k != a).collect();
        for o in others {
            self.dp_bw_set_estimate(pol, o, false)?;
        }
        Ok(Some((a, req as u8, new)))
    }

    /// The Nanoseconds field of the LocalTime of router `r` (TMU_RTR_CS_1..3, read together: Register Locking Mechanism, 8.2.1.2.1).
    pub fn read_local_time(&mut self, r: usize) -> Res<u64> {
        let path = self.routers[r].path.clone();
        let d = self.read(&path, Cs::Router, 0, (rtr::TMU_CAP + tmur::LOCAL_LOW) as u16, 3)?;
        Ok((((d[2] & 0xffff) as u64) << 48) | ((d[1] as u64) << 16) | (d[0] >> 16) as u64)
    }

    /// The Post Time Mechanism (7.6.3, CTS Time Posting #1 / #3): set the Time Disruption bit, write the Post Local Time, activate with Post Time High = FFFFFFFFh, write Post Time Low
    /// and High (1 for an immediate post), poll Post Time until the Router clears it (at most `wait`), read the LocalTime, clear the Time Disruption bit. Returns the LocalTime (ns).
    pub fn post_time(&mut self, r: usize, local_ns: u64, post_ns: u64, wait: Ps) -> Res<u64> {
        let path = self.routers[r].path.clone();
        let b = rtr::TMU_CAP;
        let cs0 = self.read(&path, Cs::Router, 0, (b + tmur::CS_0) as u16, 1)?[0];
        if self.bw_fault != 2 {
            self.write(&path, Cs::Router, 0, (b + tmur::CS_0) as u16, &[cs0 | tmur::TD])?;
        }
        self.write(&path, Cs::Router, 0, (b + tmur::POST_LOCAL_LOW) as u16, &[local_ns as u32, (local_ns >> 32) as u32])?;
        self.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16 + 1, &[u32::MAX])?;
        self.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16, &[post_ns as u32])?;
        self.write(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16 + 1, &[(post_ns >> 32) as u32])?;
        let start = self.io.now();
        loop {
            let d = self.read(&path, Cs::Router, 0, (b + tmur::POST_TIME_LOW) as u16, 2)?;
            if d[0] == 0 && d[1] == 0 {
                break;
            }
            if self.io.now() - start > wait {
                return Err(CmErr::Other(format!("Time Posting of router {r} did not complete within {} us", wait / US)));
            }
            self.io.wait(100 * US);
        }
        let lt = self.read_local_time(r)?;
        self.write(&path, Cs::Router, 0, (b + tmur::CS_0) as u16, &[cs0 & !tmur::TD])?;
        Ok(lt)
    }

    /// USB3 bandwidth negotiation with the Internal USB3 Host Controller of the Host Router (USB4 9.1.2, Figure 9-13): wait for Ack = 0, set Request, wait for Ack = 1, read the Consumed
    /// Bandwidth, write Scale and the Allocated Upstream / Downstream Bandwidth, clear Request, wait for Ack = 0. Returns the Consumed Bandwidth (upstream, downstream) read while the
    /// Ack bit was 1 and the one read after the negotiation.
    pub fn negotiate_usb3_bw(&mut self, alloc_up: u16, alloc_down: u16, scale: u8) -> Res<((u16, u16), (u16, u16))> {
        let a = *self.routers[0].adapters_of(Kind::Usb3GxDown).first().ok_or(CmErr::NotSupported)?;
        let (cs1, cs2, cs3) = ((adp::CAPS + usb3::CS_1) as u16, (adp::CAPS + usb3::CS_2) as u16, (adp::CAPS + usb3::CS_3) as u16);
        let wait_ack = |cm: &mut Self, want: bool| -> Res<u32> {
            for _ in 0..(if want { 200 } else { 20 }) {
                let v = cm.read(&[], Cs::Adapter, a, cs1, 1)?[0];
                if (v & usb3::HCA != 0) == want {
                    return Ok(v);
                }
                cm.io.wait(MS);
            }
            Err(CmErr::Other(format!("Host Controller Ack did not become {want}")))
        };
        self.read(&[], Cs::Adapter, a, (adp::CAPS + usb3::CS_4) as u16, 1)?;
        wait_ack(self, false)?;
        if self.bw_fault == 1 {
            self.write(&[], Cs::Adapter, a, cs2, &[(alloc_up as u32 & 0xfff) | ((alloc_down as u32 & 0xfff) << 12)])?;
        }
        let cur = self.read(&[], Cs::Adapter, a, cs2, 1)?[0] & usb3::BW_MASK;
        self.write(&[], Cs::Adapter, a, cs2, &[cur | usb3::CMR])?;
        let c = wait_ack(self, true)?;
        let consumed = ((c & 0xfff) as u16, ((c >> 12) & 0xfff) as u16);
        self.write(&[], Cs::Adapter, a, cs3, &[scale as u32])?;
        let new = (alloc_up as u32 & 0xfff) | ((alloc_down as u32 & 0xfff) << 12);
        self.write(&[], Cs::Adapter, a, cs2, &[new | usb3::CMR])?;
        self.write(&[], Cs::Adapter, a, cs2, &[new])?;
        let c = wait_ack(self, false)?;
        Ok((consumed, ((c & 0xfff) as u16, ((c >> 12) & 0xfff) as u16)))
    }

    /// Handle the Hot Plug Events received so far: a Hot Unplug removes the Routers behind that Adapter from the Domain (and its tunnels), a Hot Plug is found by the next
    /// `enumerate_domain`. Returns the number of Routers removed.
    pub fn handle_hotplug(&mut self) -> usize {
        let mut removed = 0;
        let evs: Vec<Ctrl> = self.events.drain(..).collect();
        for c in evs {
            if let Body::HotPlug { adp, unplug: true } = c.body {
                let mut base = vec![];
                for l in 0..7 {
                    let a = c.route.level(l);
                    if a == 0 {
                        break;
                    }
                    base.push(a);
                }
                base.push(adp);
                let before = self.routers.len();
                self.routers.retain(|r| !(r.path.len() >= base.len() && r.path[..base.len()] == base[..]));
                removed += before - self.routers.len();
                self.tunnels.clear();
            }
        }
        removed
    }

    /// Drain pending notifications for `d` of simulation time (hot plug events and the like are acknowledged).
    pub fn pump(&mut self, d: Ps) {
        let end = self.io.now() + d;
        while self.io.now() < end {
            let left = end - self.io.now();
            if let Some(c) = self.io.recv(left.min(MS)) { self.on_packet(c) }
        }
    }
}
