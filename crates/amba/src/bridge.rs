// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol bridge models, written with the same registered-output cycle contract as the other models:
//!
//! * [`AhbApb`]: an AHB Subordinate that is an APB Requester (AHB-to-APB, N Completers by address window); `PSLVERR` becomes the
//!   two-cycle `HRESP` ERROR (`docs/ref/apb/transfers.md`, E 3.4.3).
//! * [`AxiLiteApb`]: an AXI4-Lite Subordinate that is an APB Requester (one transaction at a time); `PSLVERR` becomes SLVERR.
//! * [`AxiAhb`]: an AXI4 / AXI5 Subordinate that is an AHB Manager (it drives the scripted interface of [`crate::ahb::mgr::Manager`]):
//!   INCR bursts are split at 1KB, WRAP4/8/16 map to WRAP, WRAP2 and FIXED to SINGLEs. Unaligned starts, atomics, exclusives and
//!   data-before-address write bursts are not bridged (gaps, listed in the README).

use std::collections::VecDeque;

use crate::ahb::mgr::{Burst, Manager, MgrCfg};
use crate::ahb::{self, AhbCfg, AhbM, AhbS, addr as ahb_addr};
use crate::apb::{ApbCfg, ApbM, ApbS};
use crate::types::*;

// ---------------------------------------------------------------------------------------------------------------------
// AHB -> APB

#[derive(Clone, Debug)]
pub struct AhbApbCfg {
    pub ahb: AhbCfg,
    pub apb: ApbCfg,
    /// Number of APB Completers; Completer `i` owns `[base + i * region, base + (i + 1) * region)`.
    pub n_sel: usize,
    pub region: u64,
    pub base: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum A2P {
    Idle,
    WData,
    Setup,
    Access,
    ErrFirst,
}

#[derive(Clone, Debug, Default)]
struct A2pReq {
    addr: u64,
    write: bool,
    size: u8,
    sel: usize,
}

pub struct AhbApb {
    /// the AHB-side drive (`hready` = HREADYOUT)
    pub ahb: AhbS,
    /// the APB-side drive (`psel` = any Completer selected); per-Completer selects in `psel`
    pub apb: ApbM,
    pub psel: Vec<bool>,
    pub cfg: AhbApbCfg,
    st: A2P,
    req: A2pReq,
    pub transfers: u64,
    pub errors: u64,
}

impl AhbApb {
    pub fn new(cfg: AhbApbCfg) -> Self {
        assert!(cfg.apb.data_bytes == 4 && matches!(cfg.ahb.data_bytes, 4 | 8), "AHB 32/64-bit to APB 32-bit");
        let bus = cfg.ahb.data_bytes;
        let n = cfg.n_sel;
        AhbApb { ahb: AhbS { hrdata: vec![0; bus], ..Default::default() }, apb: ApbM::default(), psel: vec![false; n], cfg, st: A2P::Idle, req: A2pReq::default(), transfers: 0, errors: 0 }
    }

    pub fn idle(&self) -> bool {
        self.st == A2P::Idle
    }

    /// The APB view of Completer `i`: the shared signals with its own `PSEL`.
    pub fn apb_for(&self, i: usize) -> ApbM {
        ApbM { psel: self.psel[i], penable: self.apb.penable && self.psel[i], ..self.apb.clone() }
    }

    fn word_off(&self, addr: u64) -> usize {
        if self.cfg.ahb.data_bytes == 8 && addr & 4 != 0 { 4 } else { 0 }
    }

    /// One clock edge. `m`: the AHB Manager side (HSEL tied by the caller), `s`: the (muxed) APB response of the selected Completer.
    pub fn clock(&mut self, reset_n: bool, m: &AhbM, hsel: bool, hready_in: bool, s: &ApbS) {
        let bus = self.cfg.ahb.data_bytes;
        if !reset_n {
            self.ahb = AhbS { hrdata: vec![0; bus], ..Default::default() };
            self.apb = ApbM::default();
            self.psel.iter_mut().for_each(|p| *p = false);
            self.st = A2P::Idle;
            return;
        }
        let has_ready = self.cfg.apb.has_ready();
        let mut next = self.st;
        match self.st {
            A2P::Idle => {}
            A2P::WData => {
                // HWDATA of the write whose address phase was accepted is valid now
                let w = self.word_off(self.req.addr);
                let mut d = 0u32;
                let mut strb = 0u8;
                let lane_mask = ahb_addr::lane_mask(self.req.addr, self.req.size, bus, self.cfg.ahb.endian);
                for l in 0..4 {
                    d |= u32::from(m.wbyte(w + l)) << (8 * l);
                    let live = lane_mask >> (w + l) & 1 != 0 && (!self.cfg.ahb.write_strobes || m.hwstrb >> (w + l) & 1 != 0);
                    strb |= u8::from(live) << l;
                }
                self.apb.pwdata = d;
                self.apb.pstrb = if self.cfg.apb.has_strb() { strb } else { 0 };
                self.apb.pwuser = m.hwuser;
                self.apb.psel = true;
                self.psel[self.req.sel] = true;
                self.apb.penable = false;
                next = A2P::Setup;
            }
            A2P::Setup => {
                self.apb.penable = true;
                next = A2P::Access;
            }
            A2P::Access => {
                if !has_ready || s.pready {
                    self.apb.psel = false;
                    self.apb.penable = false;
                    self.psel.iter_mut().for_each(|p| *p = false);
                    self.apb.pwakeup = false;
                    self.transfers += 1;
                    if s.pslverr && self.cfg.apb.has_slverr() {
                        self.errors += 1;
                        self.ahb.hready = false;
                        self.ahb.hresp = true;
                        next = A2P::ErrFirst;
                    } else {
                        let w = self.word_off(self.req.addr);
                        let mut r = vec![0u8; bus];
                        if !self.req.write {
                            for l in 0..4 {
                                r[w + l] = (s.prdata >> (8 * l)) as u8;
                            }
                        }
                        self.ahb.hrdata = r;
                        self.ahb.hready = true;
                        self.ahb.hresp = false;
                        next = A2P::Idle;
                    }
                }
            }
            A2P::ErrFirst => {
                self.ahb.hready = true;
                self.ahb.hresp = true;
                self.ahb.hrdata = vec![0; bus];
                next = A2P::Idle;
            }
        }
        // a completed response cycle (or idle): the address phase on the bus may be a new transfer
        if matches!(self.st, A2P::Idle | A2P::ErrFirst) && hready_in && next == A2P::Idle {
            if self.st == A2P::Idle {
                self.ahb.hready = true;
                self.ahb.hresp = false;
                self.ahb.hrdata = vec![0; bus];
            }
            if hsel && m.htrans >= ahb::NONSEQ {
                let sz = ahb_addr::size_bytes(m.hsize);
                let off = m.haddr.wrapping_sub(self.cfg.base);
                let sel = (off / self.cfg.region.max(1)) as usize;
                let bad = m.haddr < self.cfg.base || sel >= self.cfg.n_sel || sz > 4 || (self.cfg.ahb.data_bytes == 8 && sz > 4);
                self.req = A2pReq { addr: m.haddr, write: m.hwrite, size: m.hsize, sel: sel.min(self.cfg.n_sel.saturating_sub(1)) };
                self.ahb.hready = false;
                if bad {
                    self.ahb.hresp = true;
                    self.errors += 1;
                    next = A2P::ErrFirst;
                } else {
                    let c = &self.cfg;
                    self.apb.paddr = off & ((1u64 << c.apb.addr_bits.min(32)) - 1) & !3;
                    self.apb.pwrite = m.hwrite;
                    // HPROT[1] privileged -> PPROT[0]; HNONSEC -> PPROT[1]; HPROT[0] data/opcode -> !PPROT[2] (instruction)
                    self.apb.pprot = (m.hprot >> 1 & 1) | u8::from(m.hnonsec) << 1 | u8::from(m.hprot & 1 == 0) << 2;
                    self.apb.pauser = m.hauser;
                    self.apb.pwakeup = c.apb.wakeup;
                    if m.hwrite {
                        next = A2P::WData;
                    } else {
                        self.apb.pwdata = 0;
                        self.apb.pstrb = 0;
                        self.apb.psel = true;
                        self.psel[self.req.sel] = true;
                        self.apb.penable = false;
                        next = A2P::Setup;
                    }
                }
            }
        }
        self.st = next;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// AXI4-Lite -> APB

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum L2P {
    Idle,
    Setup,
    Access,
    Resp,
}

/// AXI4-Lite (32-bit) Subordinate, APB Requester; one transaction at a time, writes first.
pub struct AxiLiteApb {
    pub axi: SubSig,
    pub apb: ApbM,
    pub cfg: Cfg,
    pub apb_cfg: ApbCfg,
    st: L2P,
    aw: Option<Req>,
    w: Option<WBeat>,
    ar: Option<Req>,
    cur_write: bool,
    cur_id: u32,
    cur_addr: u64,
    cur_resp: u8,
    cur_data: u32,
    /// addresses `[lo, hi)` the APB side serves; others answer DECERR without an APB transfer (a decode error)
    pub window: Option<(u64, u64)>,
    pub transfers: u64,
    pub errors: u64,
}

impl AxiLiteApb {
    pub fn new(cfg: Cfg, apb_cfg: ApbCfg) -> Self {
        assert!(cfg.proto.lite() && cfg.data_bytes == 4 && apb_cfg.data_bytes == 4);
        AxiLiteApb { axi: SubSig::default(), apb: ApbM::default(), cfg, apb_cfg, st: L2P::Idle, aw: None, w: None, ar: None, cur_write: false, cur_id: 0, cur_addr: 0, cur_resp: 0, cur_data: 0, window: None, transfers: 0, errors: 0 }
    }

    pub fn idle(&self) -> bool {
        self.st == L2P::Idle && self.aw.is_none() && self.w.is_none() && self.ar.is_none()
    }

    fn outside(&self, a: u64) -> bool {
        self.window.is_some_and(|(lo, hi)| a < lo || a >= hi)
    }

    /// Present the AXI response of the transaction in progress.
    fn respond(&mut self, resp: u8, data: u32) {
        self.cur_resp = resp;
        self.cur_data = data;
        if resp != OKAY {
            self.errors += 1;
        }
        if self.cur_write {
            self.axi.bvalid = true;
            self.axi.b = BResp { id: self.cur_id, resp, ..Default::default() };
        } else {
            self.axi.rvalid = true;
            self.axi.r = RBeat { id: self.cur_id, data: if resp == OKAY { data.to_le_bytes().to_vec() } else { vec![0; 4] }, resp, last: true, ..Default::default() };
        }
        self.st = L2P::Resp;
    }

    pub fn clock(&mut self, reset_n: bool, m: &MgrSig, s: &ApbS) {
        if !reset_n {
            self.axi = SubSig::default();
            self.apb = ApbM::default();
            self.st = L2P::Idle;
            self.aw = None;
            self.w = None;
            self.ar = None;
            return;
        }
        // handshakes of this edge (what the ready outputs of the cycle that ended showed)
        if m.awvalid && self.axi.awready {
            self.aw = Some(m.aw.clone());
        }
        if m.wvalid && self.axi.wready {
            self.w = Some(m.w.clone());
        }
        if m.arvalid && self.axi.arready {
            self.ar = Some(m.ar.clone());
        }
        match self.st {
            L2P::Idle => {
                if let (Some(aw), Some(w)) = (self.aw.clone(), self.w.clone()) {
                    self.aw = None;
                    self.w = None;
                    self.cur_write = true;
                    self.cur_id = aw.id;
                    self.cur_addr = aw.addr;
                    if self.outside(aw.addr) {
                        self.respond(DECERR, 0);
                    } else {
                        self.apb = ApbM { psel: true, pwrite: true, paddr: aw.addr & 0xffff_fffc, pwdata: (0..4).fold(0u32, |v, l| v | u32::from(w.data.get(l).copied().unwrap_or(0)) << (8 * l)), pstrb: if self.apb_cfg.has_strb() { (w.strb & 0xf) as u8 } else { 0 }, pprot: aw.prot, ..Default::default() };
                        self.st = L2P::Setup;
                    }
                } else if let Some(ar) = self.ar.take() {
                    self.cur_write = false;
                    self.cur_id = ar.id;
                    self.cur_addr = ar.addr;
                    if self.outside(ar.addr) {
                        self.respond(DECERR, 0);
                    } else {
                        self.apb = ApbM { psel: true, pwrite: false, paddr: ar.addr & 0xffff_fffc, pprot: ar.prot, ..Default::default() };
                        self.st = L2P::Setup;
                    }
                }
            }
            L2P::Setup => {
                self.apb.penable = true;
                self.st = L2P::Access;
            }
            L2P::Access => {
                if !self.apb_cfg.has_ready() || s.pready {
                    let resp = if self.apb_cfg.has_slverr() && s.pslverr { SLVERR } else { OKAY };
                    self.transfers += 1;
                    self.apb.psel = false;
                    self.apb.penable = false;
                    self.respond(resp, s.prdata);
                }
            }
            L2P::Resp => {
                if (self.cur_write && m.bready && self.axi.bvalid) || (!self.cur_write && m.rready && self.axi.rvalid) {
                    self.axi.bvalid = false;
                    self.axi.rvalid = false;
                    self.st = L2P::Idle;
                }
            }
        }
        // ready outputs of the coming cycle: take AW / W / AR only while nothing of that kind is held and no response is pending
        let free = matches!(self.st, L2P::Idle);
        self.axi.awready = free && self.aw.is_none();
        self.axi.wready = free && self.w.is_none();
        self.axi.arready = free && self.ar.is_none();
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// AXI4 -> AHB

#[derive(Clone, Debug)]
struct Txn {
    write: bool,
    req: Req,
    data: Vec<WBeat>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum X2H {
    Idle,
    CollectW,
    Run,
    Resp,
}

pub struct AxiAhb {
    pub axi: SubSig,
    /// the AHB Manager engine; its `sig` is the AHB-side drive, `clock` is driven by [`AxiAhb::clock`]
    pub ahb: Manager,
    pub cfg: Cfg,
    st: X2H,
    queue: VecDeque<Txn>,
    cur: Option<Txn>,
    /// the AXI beat index each outstanding AHB beat result belongs to
    expect: VecDeque<usize>,
    results: Vec<Option<(Vec<u8>, bool)>>,
    resp_beat: usize,
    pub bursts: [u64; 8],
    pub split_1kb: u64,
    pub errors: u64,
    seq: u64,
}

impl AxiAhb {
    /// `ahb` is the AHB interface (needs `write_strobes`; HPROT 4 bits).
    pub fn new(cfg: Cfg, ahb: AhbCfg) -> Self {
        assert!(ahb.write_strobes && ahb.data_bytes == cfg.data_bytes && !ahb.ext_mem);
        let mut mc = MgrCfg::new(ahb);
        mc.n_txns = 0;
        mc.check = false;
        AxiAhb { axi: SubSig::default(), ahb: Manager::new(mc), cfg, st: X2H::Idle, queue: VecDeque::new(), cur: None, expect: VecDeque::new(), results: Vec::new(), resp_beat: 0, bursts: [0; 8], split_1kb: 0, errors: 0, seq: 0 }
    }

    pub fn idle(&self) -> bool {
        self.st == X2H::Idle && self.queue.is_empty() && self.ahb.done()
    }

    fn hprot(r: &Req) -> u8 {
        // AxPROT[2] instruction -> HPROT[0] opcode (LOW); [0] privileged -> HPROT[1]; AxCACHE[0] bufferable -> HPROT[2]; [1] modifiable -> HPROT[3]
        u8::from(r.prot & 4 == 0) | (r.prot & 1) << 1 | (r.cache & 1) << 2 | (r.cache >> 1 & 1) << 3
    }

    /// The AHB bursts of one AXI transaction: `(addr, kind, beats, first AXI beat index, addresses of the AXI beats it covers)`.
    fn plan(&mut self, r: &Req) -> Vec<(u64, u8, u32, usize)> {
        let n = r.beats() as usize;
        let sz = r.bytes_per_beat();
        let mut out = Vec::new();
        match r.burst {
            FIXED => {
                for i in 0..n {
                    out.push((r.addr, ahb::SINGLE, 1, i));
                }
            }
            WRAP if matches!(n, 4 | 8 | 16) => {
                out.push((r.addr, [ahb::WRAP4, ahb::WRAP8, ahb::WRAP16][n.trailing_zeros() as usize - 2], n as u32, 0));
            }
            WRAP => {
                // WRAP2: no AHB equivalent, two SINGLEs
                let b = crate::addr::beat_addrs(r.addr, r.size, r.beats(), r.burst);
                for (i, a) in b.iter().enumerate() {
                    out.push((*a, ahb::SINGLE, 1, i));
                }
            }
            _ => {
                let mut a = r.addr;
                let mut i = 0usize;
                while i < n {
                    let room = ahb_addr::beats_to_1k(a, r.size).min((n - i) as u32);
                    if room < (n - i) as u32 {
                        self.split_1kb += 1;
                    }
                    let kind = match room {
                        1 => ahb::SINGLE,
                        4 => ahb::INCR4,
                        8 => ahb::INCR8,
                        16 => ahb::INCR16,
                        _ => ahb::INCR,
                    };
                    out.push((a, kind, room, i));
                    a += u64::from(room) * sz;
                    i += room as usize;
                }
            }
        }
        out
    }

    fn start(&mut self, t: Txn) {
        let r = t.req.clone();
        let n = r.beats() as usize;
        self.results = vec![None; n];
        self.resp_beat = 0;
        let plan = self.plan(&r);
        let bus = self.cfg.data_bytes;
        for (addr, kind, beats, first) in plan {
            self.seq += 1;
            let mut data = Vec::new();
            let mut strb = Vec::new();
            for k in 0..beats as usize {
                if t.write {
                    let w = &t.data[first + k];
                    data.push(w.data.clone());
                    strb.push(w.strb);
                } else {
                    data.push(vec![0; bus]);
                    strb.push(0);
                }
                // beats of a WRAP / INCR burst map to consecutive AXI beats; SINGLEs of a FIXED / WRAP2 map to `first`
                self.expect.push_back(first + k);
            }
            self.bursts[(kind & 7) as usize] += 1;
            self.ahb.push(Burst { write: t.write, addr, size: r.size, kind, beats, busy: vec![0; beats as usize], prot: Self::hprot(&r), nonsec: r.prot & 2 != 0, master: 0, gap: 0, data, strb, tag: self.seq, ..Default::default() });
        }
        self.cur = Some(t);
        self.st = X2H::Run;
    }

    /// One clock edge: `m` is the AXI Manager's drive, `s` the AHB bus response (`HREADY` etc.).
    pub fn clock(&mut self, reset_n: bool, m: &MgrSig, s: &AhbS) {
        self.ahb.clock(reset_n, s);
        if !reset_n {
            self.axi = SubSig::default();
            self.st = X2H::Idle;
            self.queue.clear();
            self.cur = None;
            self.expect.clear();
            return;
        }
        // AXI handshakes of this edge
        let mut accepted_aw = None;
        if m.awvalid && self.axi.awready {
            accepted_aw = Some(m.aw.clone());
        }
        if m.arvalid && self.axi.arready {
            self.queue.push_back(Txn { write: false, req: m.ar.clone(), data: Vec::new() });
        }
        if let Some(aw) = accepted_aw {
            self.queue.push_front(Txn { write: true, req: aw, data: Vec::new() });
            // the write is collected first: it sits at the front only if nothing is running
        }
        match self.st {
            X2H::Idle => {
                if let Some(t) = self.queue.pop_front() {
                    if t.write {
                        self.cur = Some(t);
                        self.st = X2H::CollectW;
                    } else {
                        self.start(t);
                    }
                }
            }
            X2H::CollectW => {
                if m.wvalid && self.axi.wready {
                    let c = self.cur.as_mut().expect("write");
                    c.data.push(m.w.clone());
                }
                let c = self.cur.as_ref().expect("write");
                if c.data.len() == c.req.beats() as usize {
                    let t = self.cur.take().expect("write");
                    self.start(t);
                }
            }
            X2H::Run => {
                while let Some(res) = self.ahb.results.pop_front() {
                    let beat = self.expect.pop_front().expect("an expected beat");
                    if res.err {
                        self.errors += 1;
                    }
                    self.results[beat] = Some((res.data, res.err));
                }
                if self.expect.is_empty() && self.ahb.done() {
                    let c = self.cur.as_ref().expect("transaction");
                    if c.write {
                        let err = self.results.iter().any(|r| r.as_ref().is_some_and(|x| x.1));
                        self.axi.bvalid = true;
                        self.axi.b = BResp { id: c.req.id, resp: if err { SLVERR } else { OKAY }, ..Default::default() };
                    } else {
                        self.present_r();
                    }
                    self.st = X2H::Resp;
                }
            }
            X2H::Resp => {
                let c = self.cur.as_ref().expect("transaction");
                if c.write {
                    if m.bready && self.axi.bvalid {
                        self.axi.bvalid = false;
                        self.cur = None;
                        self.st = X2H::Idle;
                    }
                } else if m.rready && self.axi.rvalid {
                    self.resp_beat += 1;
                    if self.resp_beat == c.req.beats() as usize {
                        self.axi.rvalid = false;
                        self.cur = None;
                        self.st = X2H::Idle;
                    } else {
                        self.present_r();
                    }
                }
            }
        }
        let idle = self.st == X2H::Idle && self.queue.is_empty();
        self.axi.awready = idle;
        self.axi.arready = idle;
        self.axi.wready = self.st == X2H::CollectW;
    }

    fn present_r(&mut self) {
        let c = self.cur.as_ref().expect("read");
        let (data, err) = self.results[self.resp_beat].clone().unwrap_or((vec![0; self.cfg.data_bytes], true));
        self.axi.rvalid = true;
        self.axi.r = RBeat { id: c.req.id, data, resp: if err { SLVERR } else { OKAY }, last: self.resp_beat + 1 == c.req.beats() as usize, ..Default::default() };
    }
}
