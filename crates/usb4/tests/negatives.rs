// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a deliberately defective wire history must be reported by exactly that rule's ID and by nothing else. `neg` is an exhaustive `match` over `Rule`, so a
//! rule without a negative test cannot exist.

use std::collections::BTreeSet;
use usb4::Rule;
use usb4::cfg::{PathEntry, adp, rtr};
use usb4::chk::Checker;
use usb4::codec;
use usb4::ctrl::{Body, Cs, Ctrl, Route, ev};
use usb4::net::Dir;
use usb4::router::{MS, Ps, US};
use usb4::tlp::{self, GrantRec, Tlp};

/// A wire history under construction.
pub struct W {
    pub c: Checker,
    pub t: Ps,
}

impl W {
    pub fn new() -> W {
        W { c: Checker::new(), t: 10 * MS }
    }

    pub fn step(&mut self, us: u64) {
        self.t += us * US;
    }

    pub fn pkt(&mut self, dir: Dir, p: &Tlp) {
        self.step(1);
        self.c.pkt(self.t, 0, dir, &p.to_dws());
    }

    pub fn raw(&mut self, dir: Dir, dws: &[u32]) {
        self.step(1);
        self.c.pkt(self.t, 0, dir, dws);
    }

    pub fn hi(&mut self, dir: Dir, c: &Ctrl) {
        self.step(1);
        self.c.hi(self.t, dir, &c.to_tlp().to_dws());
    }

    pub fn grant(&mut self, dir: Dir, hop: u8, credits: u8) {
        self.pkt(dir, &tlp::credit_grant(&[GrantRec::path(hop, credits)]));
    }

    pub fn rules(&mut self) -> BTreeSet<Rule> {
        let r = self.c.rules();
        for v in &self.c.viol {
            eprintln!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg);
        }
        r
    }

    /// An enumerated Router at `path` whose Upstream Adapter is `up` and Max Adapter `max`, as read and written by the Connection Manager.
    pub fn enumerate(&mut self, path: &[u8], up: u8, max: u8) {
        let route = Route::to_router(path);
        let cs1 = ((up as u32) << 8) | ((max as u32) << 14);
        self.hi(Dir::Down, &Ctrl { route, body: Body::ReadReq { addr: 0, size: 5, adp: 0, cs: Cs::Router, sn: 1 } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr: 0, size: 5, adp: up, cs: Cs::Router, sn: 1, data: vec![0x8086_1d6b, cs1, 0, 0, 0x4000_000a] } });
        let topo = route.topo;
        let depth = path.len() as u32;
        let w = vec![cs1 | (depth << 20), topo as u32, ((topo >> 32) as u32) | rtr::TOPO_VALID, 0x4000_200a];
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr: 1, size: 4, adp: 0, cs: Cs::Router, sn: 2, data: w } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr: 1, size: 4, adp: 0, cs: Cs::Router, sn: 2 } });
    }

    pub fn unlock(&mut self, path: &[u8], a: u8) {
        let route = Route::to_router(path);
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr: adp::CS_4 as u16, size: 1, adp: a, cs: Cs::Adapter, sn: 1, data: vec![0] } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr: adp::CS_4 as u16, size: 1, adp: a, cs: Cs::Adapter, sn: 1 } });
    }

    pub fn write_router(&mut self, path: &[u8], addr: u16, data: Vec<u32>, sn: u8) {
        let route = Route::to_router(path);
        let size = data.len() as u8;
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr, size, adp: 0, cs: Cs::Router, sn, data } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr, size, adp: 0, cs: Cs::Router, sn } });
    }

    pub fn op(&mut self, path: &[u8], opc: u16, meta: u32, data0: u32, sn: u8) {
        let mut d = vec![0u32; 18];
        d[0] = data0;
        d[16] = meta;
        d[17] = opc as u32 | rtr::OV;
        self.write_router(path, 9, d, sn);
    }

    pub fn rop(&mut self, path: &[u8], info: u8) {
        let route = Route::to_router(path);
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::Notif { code: ev::ROP_CMPLT, info, sq: false, pg: 0 } });
    }

    /// Read ROUTER_CS_9..26 and answer with `data`.
    pub fn read_op(&mut self, path: &[u8], data: Vec<u32>, sn: u8) {
        let route = Route::to_router(path);
        self.hi(Dir::Down, &Ctrl { route, body: Body::ReadReq { addr: 9, size: 18, adp: 0, cs: Cs::Router, sn } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr: 9, size: 18, adp: 1, cs: Cs::Router, sn, data } });
    }

    pub fn path_write(&mut self, path: &[u8], a: u8, hop: u8, e: &PathEntry, sn: u8) {
        let route = Route::to_router(path);
        let d = e.dws().to_vec();
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr: 2 * hop as u16, size: 2, adp: a, cs: Cs::Path, sn, data: d } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr: 2 * hop as u16, size: 2, adp: a, cs: Cs::Path, sn } });
    }
}

fn good_entry() -> PathEntry {
    PathEntry { out_hopid: 9, out_adapter: 5, credits: 4, valid: true, weight: 4, priority: 2, ifc: true, efc: true, ..Default::default() }
}

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

fn notif(code: u8, info: u8, sq: bool) -> Ctrl {
    Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::Notif { code, info, sq, pg: 0 } }
}

fn tunneled(hop: u8, n: usize) -> Tlp {
    Tlp::tunneled(3, hop, &vec![0x55; n])
}

fn rd_req(route: Route, addr: u16, size: u8, sn: u8) -> Ctrl {
    Ctrl { route, body: Body::ReadReq { addr, size, adp: 0, cs: Cs::Router, sn } }
}

fn rd_resp(route: Route, addr: u16, size: u8, sn: u8, data: Vec<u32>) -> Ctrl {
    Ctrl { route: route.response(), body: Body::ReadResp { addr, size, adp: 1, cs: Cs::Router, sn, data } }
}

fn neg(r: Rule) -> BTreeSet<Rule> {
    use Rule::*;
    let mut w = W::new();
    let host = Route::to_router(&[]);
    match r {
        HecValid => {
            let mut d = tunneled(9, 8).to_dws();
            d[0] ^= 1 << 12;
            w.raw(Dir::Down, &d);
        }
        LengthMatches => {
            let h = codec::with_hec((3 << 28) | (9 << 16) | (12 << 8));
            w.raw(Dir::Down, &[h]);
        }
        HeaderReserved => {
            let mut p = tunneled(9, 8);
            p.rsvd = 1;
            w.pkt(Dir::Down, &p);
        }
        SuppIdUse => w.pkt(Dir::Down, &Tlp::new(3, true, 9, vec![0; 4])),
        LinkHopId => w.pkt(Dir::Down, &Tlp::new(0, false, 5, vec![0; 4])),
        IdleFormat => {
            let h = codec::with_hec(0x0801_0400);
            w.raw(Dir::Down, &[h, 0]);
        }
        PathKnown => {
            w.c.strict_paths = true;
            w.pkt(Dir::Down, &tunneled(20, 8));
        }
        GrantFormat => w.pkt(Dir::Up, &Tlp::new(1, false, 1, vec![0; 6])),
        GrantRecord => {
            let rec = GrantRec::path(9, 3).dw() ^ 1;
            w.pkt(Dir::Up, &Tlp::new(1, false, 1, rec.to_le_bytes().to_vec()));
        }
        SyncFormat => w.pkt(Dir::Up, &Tlp::new(0, true, 9, vec![0; 8])),
        PmFormat => w.pkt(Dir::Down, &Tlp::new(0xe, false, 9, vec![2, 0, 0, 0])),
        NoCredit => {
            w.grant(Dir::Up, 9, 1);
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tunneled(9, 8));
        }
        GrantAhead => {
            w.grant(Dir::Up, 9, 4);
            w.grant(Dir::Up, 9, 9);
        }
        GrantInterval => {
            w.grant(Dir::Up, 9, 4);
            w.step(300);
            w.grant(Dir::Up, 9, 4);
        }
        FirstGrant => {
            w.c.link_active(w.t, 0, true);
            w.step(1000);
            w.pkt(Dir::Down, &Tlp::idle());
        }
        SyncCount => {
            w.grant(Dir::Up, 9, 8);
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 5));
        }
        SyncInterval => {
            w.grant(Dir::Up, 9, 8);
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
            for _ in 0..700 {
                w.step(100);
                w.grant(Dir::Up, 9, 8);
            }
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
        }
        SyncLowPower => {
            w.grant(Dir::Up, 9, 8);
            w.c.low_power(w.t, 0, Dir::Down, true);
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
        }
        SyncUnused => w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0)),
        CtrlCrc => {
            let mut t = rd_req(host, 0, 5, 1).to_tlp();
            let n = t.payload.len();
            t.payload[n - 1] ^= 0x10;
            w.pkt(Dir::Down, &t);
        }
        CtrlFormat => w.pkt(Dir::Down, &Tlp::new(9, false, 0, vec![0; 12])),
        CtrlReserved => w.pkt(Dir::Down, &rd_req(Route { cm: false, rsvd: 1, topo: 0 }, 0, 5, 1).to_tlp()),
        CmBit => w.pkt(Dir::Up, &Ctrl { route: Route { cm: false, rsvd: 0, topo: 0 }, body: Body::Notif { code: ev::ERR_ADDR, info: 1, sq: false, pg: 0 } }.to_tlp()),
        ReqSize => w.hi(Dir::Down, &rd_req(host, 0, 61, 1)),
        RespMatches => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.hi(Dir::Up, &rd_resp(host, 3, 2, 1, vec![0, 0]));
        }
        RespTime => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.step(5000);
            w.hi(Dir::Up, &rd_resp(host, 0, 2, 1, vec![0, 0]));
        }
        RespUnsolicited => w.hi(Dir::Up, &rd_resp(host, 0, 2, 1, vec![0, 0])),
        OneOutstanding => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.step(1000);
            w.hi(Dir::Down, &rd_req(host, 0, 2, 2));
        }
        NotifFields => w.hi(Dir::Up, &notif(3, 0, false)),
        RetransmitLate => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(20_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        RetransmitEarly => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(2000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        RetryLimit => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x32, 4 | (1 << 8), 1, 3);
            w.rop(&[], 0);
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        OnePendingNotif => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(100);
            w.hi(Dir::Up, &notif(ev::ERR_HEC, 1, false));
        }
        OnePendingHotPlug => {
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 5, unplug: false } });
        }
        HotPlugAlternate => {
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
            w.hi(Dir::Down, &usb4::ctrl::hot_plug_ack(host, 3, false));
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
        }
        SeqBit => w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, true)),
        AckKind => w.hi(Dir::Down, &Ctrl { route: host, body: Body::EnhNotifAck { sq: false } }),
        EnumSingleWrite => {
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 2, size: 2, adp: 0, cs: Cs::Router, sn: 1, data: vec![0, rtr::TOPO_VALID] } });
        }
        EnumFields => {
            let cs1 = (9u32 << 8) | (12 << 14) | (3 << 20);
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 1, size: 4, adp: 0, cs: Cs::Router, sn: 1, data: vec![cs1, 0, rtr::TOPO_VALID, 0x4000_200a] } });
        }
        WriteUninitialized => w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 5, size: 1, adp: 0, cs: Cs::Router, sn: 1, data: vec![1] } }),
        PathBeforeConfigValid => {
            w.unlock(&[], 3);
            w.enumerate(&[3], 1, 8);
            w.path_write(&[3], 1, 8, &good_entry(), 3);
        }
        TunnelOnExclusive => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 5, vec![rtr::UTO | rtr::HCO], 3);
        }
        DfpUnlock => {
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(Route::to_router(&[3]), 0, 5, 3));
        }
        ReadBack => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 2, vec![0x1234], 3);
            w.hi(Dir::Down, &rd_req(host, 2, 1, 1));
            w.hi(Dir::Up, &rd_resp(host, 2, 1, 1, vec![0x4321]));
        }
        ErrLen => {
            w.c.dut_is_router = true;
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 9, size: 3, adp: 0, cs: Cs::Router, sn: 1, data: vec![1, 2] } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::WriteResp { addr: 9, size: 3, adp: 0, cs: Cs::Router, sn: 1 } });
        }
        ErrAdp => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::ReadReq { addr: 0, size: 2, adp: 30, cs: Cs::Adapter, sn: 3 } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::ReadResp { addr: 0, size: 2, adp: 30, cs: Cs::Adapter, sn: 3, data: vec![0, 0] } });
        }
        ErrLock => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(Route::to_router(&[3]), 0, 2, 3));
            w.hi(Dir::Up, &rd_resp(Route::to_router(&[3]), 0, 2, 3, vec![0, 0]));
        }
        ErrAddr => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(host, 50, 10, 3));
            w.hi(Dir::Up, &rd_resp(host, 50, 10, 3, vec![0; 10]));
        }
        OpComplete => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x31, 0, 0, 3);
            let mut d = vec![0u32; 18];
            d[17] = 0x31 | rtr::OV;
            w.read_op(&[], d, 4);
        }
        OpUnknown => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x0f, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[17] = 0x0f;
            w.read_op(&[], d, 4);
        }
        OpStatus => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x31, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[16] = 5;
            d[17] = 0x31 | (5 << 24);
            w.read_op(&[], d, 4);
        }
        OpIndexReset => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x30, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[16] = 2 | (1 << 8);
            d[17] = 0x30;
            w.read_op(&[], d, 4);
        }
        OpCapabilities => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x32, 2 | (1 << 8), 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[17] = 0x32;
            w.read_op(&[], d, 4);
            w.op(&[], 0x31, 2, 0, 5);
            w.rop(&[], 0);
            let mut g = vec![0u32; 18];
            g[16] = 5 | (2 << 8) | (1 << 30);
            g[17] = 0x31;
            w.read_op(&[], g, 6);
        }
        PathEntryRanges => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &PathEntry { weight: 0, ..good_entry() }, 3);
        }
        PathHopUnique => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &good_entry(), 3);
            w.path_write(&[], 3, 8, &good_entry(), 4);
        }
        PathImmutable => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &good_entry(), 3);
            w.path_write(&[], 1, 8, &PathEntry { out_hopid: 10, ..good_entry() }, 4);
        }
        PathTeardownOrder => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 5, vec![rtr::CV], 3);
            w.unlock(&[], 3);
            w.enumerate(&[3], 1, 8);
            w.write_router(&[3], 5, vec![rtr::CV], 4);
            w.path_write(&[], 9, 8, &PathEntry { out_adapter: 3, out_hopid: 8, ..good_entry() }, 5);
            w.path_write(&[3], 1, 8, &PathEntry { out_adapter: 5, out_hopid: 8, ..good_entry() }, 6);
            let mut off = PathEntry { out_adapter: 3, out_hopid: 8, ..good_entry() };
            off.valid = false;
            w.path_write(&[], 9, 8, &off, 7);
        }
    }
    let _ = adp::CS_4;
    w.c.finish(w.t);
    w.rules()
}

#[test]
fn every_rule_is_caught_by_itself_alone() {
    let mut bad = vec![];
    for r in Rule::ALL {
        let got = neg(*r);
        if got != set(&[*r]) {
            bad.push(format!("{} {:?}: got {:?}", r.id(), r, got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
