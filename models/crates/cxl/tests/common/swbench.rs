// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A bench for the Type 1 window, Upstream routing and ACS rules: a switch model (`SwCfg`, two Downstream Ports with Port Numbers 1 and 2) and the checker, fed the same
//! configuration writes (raw) and the same TLPs, one event per microsecond-thousandth (1000 ps apart, from 1 us), so a violation carries the exact time of its event.
#![allow(dead_code)]

use cxl::swcfg::*;
use cxl::swref::acs;
use periph::Ps;

pub const T0: Ps = 1_000_000;

pub struct Bench {
    pub sw: SwCfg,
    pub chk: SwCfgChecker,
    pub t: Ps,
    /// The scenario helpers assert the routes they expect only when strict (a fault run leaves the judgement to the checker).
    pub strict: bool,
    /// Expectations (`exp`) a strict bench found wrong.
    pub bad: Vec<String>,
}

fn route(port: Option<usize>) -> CfgRoute {
    port.map_or(CfgRoute::Usp, CfgRoute::DspHdr)
}

impl Bench {
    /// Unprogrammed: every register zero (windows [0, 1 MB) at reset: software must program them).
    pub fn bare() -> Bench {
        Bench { sw: SwCfg::with_ports(vec![1, 2]), chk: SwCfgChecker::with_ports(vec![1, 2]), t: T0, strict: true, bad: vec![] }
    }

    /// Bus numbers 0 / 1..3 / 2 / 3, windows: non-prefetchable A000_0000.. (USP A000_0000..A01F_FFFF, port 0 first MB, port 1 second MB), prefetchable 40_0000_0000..
    /// (USP 2 MB, port 0 first MB, port 1 second MB), I/O 1000h..2FFFh (port 0 1000h..1FFFh, port 1 2000h..2FFFh), every port with I/O, Memory and Bus Master Enable.
    pub fn standard() -> Bench {
        let mut b = Bench::bare();
        b.wr(None, 0x18, 1 << 8 | 3 << 16);
        b.wr(Some(0), 0x18, 1 | 2 << 8 | 2 << 16);
        b.wr(Some(1), 0x18, 1 | 3 << 8 | 3 << 16);
        b.np(None, 0xA000_0000, 0xA01F_FFFF);
        b.np(Some(0), 0xA000_0000, 0xA00F_FFFF);
        b.np(Some(1), 0xA010_0000, 0xA01F_FFFF);
        b.pf(None, 0x40_0000_0000, 0x40_001F_FFFF);
        b.pf(Some(0), 0x40_0000_0000, 0x40_000F_FFFF);
        b.pf(Some(1), 0x40_0010_0000, 0x40_001F_FFFF);
        b.io(None, 0x1000, 0x2FFF);
        b.io(Some(0), 0x1000, 0x1FFF);
        b.io(Some(1), 0x2000, 0x2FFF);
        for p in [None, Some(0), Some(1)] {
            b.wr(p, 0x04, 7);
            // the alternate windows (CXL DVSEC for Ports) are programmed empty, as firmware does for a port without alternate ranges (the register default is the window 0 .. 1 MB)
            b.wr(p, DVSEC_OFF + 0x10, 0x0000_FFF0);
            b.wr(p, DVSEC_OFF + 0x14, 0x0000_FFF0);
            b.wr(p, DVSEC_OFF + 0x18, 0x1);
        }
        b
    }

    /// An expectation about what the switch did: recorded when strict and wrong (a fault run leaves the judgement to the checker).
    pub fn exp<T: std::fmt::Debug + PartialEq>(&mut self, label: &str, got: T, want: T) {
        if self.strict && got != want {
            self.bad.push(format!("{label}: got {got:?}, wanted {want:?}"));
        }
    }

    /// A Request of any kind (Memory, I/O, Message) with its header fields received at Downstream Port `i`.
    pub fn up_t(&mut self, i: usize, t: UpTlp) -> UpDid {
        let did = self.sw.up_tlp(i, &t);
        let tk = self.tick();
        self.chk.feed_at(tk, SwCfgEv::UpTlpEv { ingress: i, t, did });
        did
    }

    /// An Upstream Message with implicit routing to the Root Complex.
    pub fn msg(&mut self, i: usize, rid: u16) -> UpDid {
        let mut t = UpTlp::new(ReqKind::Msg, 0, 0, rid, true);
        t.hdr.fbe = 0x41;
        self.up_t(i, t)
    }

    /// A configuration request of the Upstream Port's link (`type1`, `bus`, `dev`) and the routing the switch applied.
    pub fn cfg_req(&mut self, type1: bool, bus: u8, dev: u8) -> CfgRoute {
        let did = self.sw.forward(type1, bus, dev);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::Req { type1, bus, dev, did });
        did
    }

    /// Make Downstream Port `i` ACS Enhanced Capable in the switch and in the checker's reference (`dsp` / `usp`: the Memory Target Access fields exist).
    pub fn enhance(&mut self, i: usize, dsp: bool, usp: bool) {
        let n = self.sw.ports[i];
        self.sw.acs[i] = cxl::swacs::AcsRegs::new(n).enhanced(dsp, usp);
        let r = self.chk.port_mut(Some(i));
        r.acs_cap |= acs::ENH;
        r.mta_dsp = dsp;
        r.mta_usp = usp;
    }

    /// Give Downstream Port `i` (or the Upstream Port) a BAR 0 at `base`.
    pub fn bar(&mut self, port: Option<usize>, base: u32) {
        match port {
            None => {}
            Some(i) => {
                self.sw.dsp[i].has_bar = true;
                self.chk.port_mut(port).has_bar = true;
            }
        }
        self.wr(port, 0x10, base);
    }

    /// Program the CXL DVSEC for Ports of a port: Port Control Extensions `ctl`, Alternate Bus Base / Limit, Alternate Memory, Alternate Prefetchable windows.
    pub fn alt(&mut self, port: Option<usize>, ctl: u16, bus: (u8, u8), mem: (u64, u64), pf: (u64, u64)) {
        self.wr(port, DVSEC_OFF + 0xC, ctl as u32 | (bus.0 as u32) << 16 | (bus.1 as u32) << 24);
        self.wr(port, DVSEC_OFF + 0x10, ((mem.0 >> 16) & 0xFFF0) as u32 | (((mem.1 >> 16) & 0xFFF0) as u32) << 16);
        self.wr(port, DVSEC_OFF + 0x14, ((pf.0 >> 16) & 0xFFF0) as u32 | (((pf.1 >> 16) & 0xFFF0) as u32) << 16);
        self.wr(port, DVSEC_OFF + 0x18, (pf.0 >> 32) as u32);
        self.wr(port, DVSEC_OFF + 0x1C, (pf.1 >> 32) as u32);
    }

    pub fn tick(&mut self) -> Ps {
        self.t += 1000;
        self.t
    }

    /// A raw configuration write of a port's header or ACS register.
    pub fn wr(&mut self, port: Option<usize>, off: u16, val: u32) {
        self.sw.write_hdr(route(port), off, val);
        self.chk.feed(SwCfgEv::Wr { port, off, val });
    }

    /// A configuration read; the checker is told the data the model returned.
    pub fn rd(&mut self, port: Option<usize>, off: u16) -> u32 {
        let val = self.sw.read_hdr(route(port), off);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::Rd { port, off, val });
        val
    }

    pub fn np(&mut self, port: Option<usize>, base: u64, limit: u64) {
        self.wr(port, 0x20, ((base >> 16) & 0xFFF0) as u32 | (((limit >> 16) & 0xFFF0) as u32) << 16);
    }

    pub fn pf(&mut self, port: Option<usize>, base: u64, limit: u64) {
        self.wr(port, 0x24, ((base >> 16) & 0xFFF0) as u32 | (((limit >> 16) & 0xFFF0) as u32) << 16);
        self.wr(port, 0x28, (base >> 32) as u32);
        self.wr(port, 0x2C, (limit >> 32) as u32);
    }

    pub fn io(&mut self, port: Option<usize>, base: u32, limit: u32) {
        self.wr(port, 0x1C, ((base >> 8) & 0xF0) | ((limit >> 8) & 0xF0) << 8);
        self.wr(port, 0x30, (base >> 16) | (limit >> 16) << 16);
    }

    pub fn mem(&mut self, addr: u64) -> MemRoute {
        self.mem_f(addr, addr > u32::MAX as u64)
    }

    pub fn mem_f(&mut self, addr: u64, wide: bool) -> MemRoute {
        let did = self.sw.forward_mem(addr);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::MemReqF { addr, wide, did });
        did
    }

    pub fn io_req(&mut self, addr: u32) -> IoRoute {
        let did = self.sw.forward_io(addr);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::IoReq { addr, did });
        did
    }

    /// A memory request (Posted if `posted`) with Requester ID `rid` and Address Type `at` received at Downstream Port `i`.
    pub fn up(&mut self, i: usize, addr: u64, at: u8, rid: u16, posted: bool) -> UpDid {
        let did = self.sw.up_request(i, false, addr, at, rid, posted);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::UpReq { ingress: i, io: false, addr, at, rid, posted, did });
        did
    }

    pub fn up_io(&mut self, i: usize, addr: u64, rid: u16, posted: bool) -> UpDid {
        let did = self.sw.up_request(i, true, addr, 0, rid, posted);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::UpReq { ingress: i, io: true, addr, at: 0, rid, posted, did });
        did
    }

    pub fn cpl(&mut self, i: usize, dest: u16, ro: bool) -> UpDid {
        let did = self.sw.up_completion(i, dest, ro);
        let t = self.tick();
        self.chk.feed_at(t, SwCfgEv::UpCpl { ingress: i, dest, ro, did });
        did
    }

    /// ACS Control Register of Downstream Port `i`.
    pub fn acs(&mut self, i: usize, ctl: u16) {
        self.wr(Some(i), acs::OFF + 4, (ctl as u32) << 16);
    }

    pub fn ecv(&mut self, i: usize, v: u32) {
        self.wr(Some(i), acs::OFF + 8, v);
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.chk.r.ids()
    }

    pub fn clean(&self) -> bool {
        self.chk.r.is_clean()
    }

    /// The time of the first violation.
    pub fn first_t(&self) -> Option<Ps> {
        self.chk.r.v.first().map(|v| v.t)
    }
}

/// Requester IDs of the devices behind Downstream Ports 0 and 1 (bus 2 and 3, device 0).
pub const RID0: u16 = 2 << 8;
pub const RID1: u16 = 3 << 8;
