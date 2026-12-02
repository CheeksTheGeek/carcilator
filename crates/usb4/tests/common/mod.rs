// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A wire history under construction: helpers shared by the negative and the boundary tests.
#![allow(dead_code)]

use std::collections::BTreeSet;
use usb4::Rule;
use usb4::cfg::{PathEntry, adp, rtr};
use usb4::chk::Checker;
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


    /// A DROM image read through DROM Read Router Operations (16 DWs at a time).
    pub fn drom_read(&mut self, path: &[u8], img: &[u8]) {
        let mut padded = img.to_vec();
        while !padded.len().is_multiple_of(4) {
            padded.push(0);
        }
        let words: Vec<u32> = padded.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let mut dw = 0usize;
        let mut sn = 1u8;
        while dw < words.len() {
            let n = (words.len() - dw).min(16);
            self.op(path, 0x24, ((dw as u32) << 2) | ((n as u32) << 15), 0, sn);
            self.rop(path, 0);
            let mut d = vec![0u32; 18];
            d[..n].copy_from_slice(&words[dw..dw + n]);
            d[17] = 0x24;
            self.read_op(path, d, sn.wrapping_add(1));
            dw += n;
            sn = sn.wrapping_add(2);
        }
    }

    /// Feed what the Host Interface did (Memory BAR accesses, interrupt causes and messages, in order) to the checker.
    pub fn nhi_flush(&mut self, r: &mut usb4::nhi_regs::NhiRegs) {
        use usb4::nhi_regs::Ev;
        for e in r.log.drain(..) {
            match e {
                Ev::Bar(b) => self.c.nhi_bar(b.t, b.write, b.off, b.val),
                Ev::Cause(t, c) => self.c.nhi_cause(t, c as usize),
                Ev::Irq(t, v) => self.c.nhi_irq(t, v as usize),
            }
        }
    }

    pub fn nhi_wr(&mut self, r: &mut usb4::nhi_regs::NhiRegs, off: u32, v: u32) {
        self.step(1);
        r.write(self.t, off, v);
        self.nhi_flush(r);
    }

    pub fn nhi_rd(&mut self, r: &mut usb4::nhi_regs::NhiRegs, off: u32) -> u32 {
        self.step(1);
        let v = r.read(self.t, off);
        self.nhi_flush(r);
        v
    }

    /// `us` microseconds pass.
    pub fn nhi_wait(&mut self, r: &mut usb4::nhi_regs::NhiRegs, us: u64) {
        self.step(us);
        r.tick(self.t);
        self.nhi_flush(r);
        self.c.advance(self.t);
    }

    /// A Read Request of the Router Configuration Space answered with `data`.
    pub fn router_read(&mut self, path: &[u8], addr: u16, data: Vec<u32>, sn: u8) {
        let route = Route::to_router(path);
        let size = data.len() as u8;
        self.hi(Dir::Down, &Ctrl { route, body: Body::ReadReq { addr, size, adp: 0, cs: Cs::Router, sn } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr, size, adp: 1, cs: Cs::Router, sn, data } });
    }

    /// A Write Request of the Adapter Configuration Space and its Write Response.
    pub fn adp_write(&mut self, path: &[u8], a: u8, addr: u16, data: Vec<u32>, sn: u8) {
        let route = Route::to_router(path);
        let size = data.len() as u8;
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr, size, adp: a, cs: Cs::Adapter, sn, data } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr, size, adp: a, cs: Cs::Adapter, sn } });
    }

    /// A Read Request of the Adapter Configuration Space answered with `data`.
    pub fn adp_read(&mut self, path: &[u8], a: u8, addr: u16, data: Vec<u32>, sn: u8) {
        let route = Route::to_router(path);
        let size = data.len() as u8;
        self.hi(Dir::Down, &Ctrl { route, body: Body::ReadReq { addr, size, adp: a, cs: Cs::Adapter, sn } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr, size, adp: a, cs: Cs::Adapter, sn, data } });
    }

    /// The Connection Manager reads ADP_CS_2 of Adapter `a` (so the checker learns its type).
    pub fn adp_kind(&mut self, path: &[u8], a: u8, kind: usb4::cfg::Kind, sn: u8) {
        self.adp_read(path, a, adp::CS_2 as u16, vec![kind.type_reg()], sn);
    }

    pub fn path_write(&mut self, path: &[u8], a: u8, hop: u8, e: &PathEntry, sn: u8) {
        let route = Route::to_router(path);
        let d = e.dws().to_vec();
        self.hi(Dir::Down, &Ctrl { route, body: Body::WriteReq { addr: 2 * hop as u16, size: 2, adp: a, cs: Cs::Path, sn, data: d } });
        self.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr: 2 * hop as u16, size: 2, adp: a, cs: Cs::Path, sn } });
    }
}

