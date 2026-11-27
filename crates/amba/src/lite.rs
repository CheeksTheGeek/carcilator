// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI4-Lite / AXI5-Lite subset (`docs/ref/axi/lite.md`): a scripted Manager and a register-block Subordinate.
//!
//! The checker ([`crate::check::Checker`]) has a Lite mode (`Proto::Axi4Lite` / `Proto::Axi5Lite`, rules `LT-*`); these models use the
//! same registered-output cycle contract as the full models. Responses are in order, one fixed ID (AXI4-Lite) or the request ID
//! reflected (AXI5-Lite).

use std::collections::VecDeque;

use crate::types::*;

/// One scripted access (full bus width, as AXI4-Lite requires).
#[derive(Clone, Debug)]
pub enum LiteOp {
    Write { addr: u64, data: Vec<u8>, strb: u128 },
    Read { addr: u64 },
}

/// A finished access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiteResult {
    Write { addr: u64, resp: u8 },
    Read { addr: u64, data: Vec<u8>, resp: u8 },
}

pub struct LiteManager {
    pub cfg: Cfg,
    pub sig: MgrSig,
    pub results: Vec<LiteResult>,
    /// percent chance a pending channel is presented in a cycle
    pub valid_pct: u32,
    pub ready_pct: u32,
    /// outstanding accesses per direction
    pub max_out: usize,
    rng: Rng,
    ops: VecDeque<LiteOp>,
    aw_q: VecDeque<u64>,
    w_q: VecDeque<(Vec<u8>, u128)>,
    ar_q: VecDeque<u64>,
    out_w: VecDeque<u64>,
    out_r: VecDeque<u64>,
    next_id: u32,
}

impl LiteManager {
    pub fn new(cfg: Cfg, seed: u64) -> Self {
        assert!(cfg.proto.lite());
        LiteManager { cfg, sig: MgrSig::default(), results: Vec::new(), valid_pct: 100, ready_pct: 100, max_out: 4, rng: Rng::new(seed), ops: VecDeque::new(), aw_q: VecDeque::new(), w_q: VecDeque::new(), ar_q: VecDeque::new(), out_w: VecDeque::new(), out_r: VecDeque::new(), next_id: 0 }
    }

    pub fn push(&mut self, op: LiteOp) {
        self.ops.push_back(op);
    }

    pub fn done(&self) -> bool {
        self.ops.is_empty() && self.aw_q.is_empty() && self.w_q.is_empty() && self.ar_q.is_empty() && self.out_w.is_empty() && self.out_r.is_empty()
    }

    fn req(&mut self, addr: u64) -> Req {
        let id = if self.cfg.proto == Proto::Axi5Lite { self.next_id % (self.cfg.id_mask() + 1) } else { 0 };
        self.next_id += 1;
        Req { id, addr, len: 0, size: self.cfg.full_size(), burst: INCR, ..Default::default() }
    }

    pub fn clock(&mut self, reset_n: bool, s: &SubSig) {
        if !reset_n {
            self.sig = MgrSig::default();
            return;
        }
        let (aw_hs, w_hs, ar_hs) = (self.sig.awvalid && s.awready, self.sig.wvalid && s.wready, self.sig.arvalid && s.arready);
        if aw_hs {
            let a = self.aw_q.pop_front().expect("aw");
            self.out_w.push_back(a);
        }
        if w_hs {
            self.w_q.pop_front();
        }
        if ar_hs {
            let a = self.ar_q.pop_front().expect("ar");
            self.out_r.push_back(a);
        }
        if s.bvalid && self.sig.bready {
            let addr = self.out_w.pop_front().unwrap_or(0);
            self.results.push(LiteResult::Write { addr, resp: s.b.resp });
        }
        if s.rvalid && self.sig.rready {
            let addr = self.out_r.pop_front().unwrap_or(0);
            self.results.push(LiteResult::Read { addr, data: s.r.data.clone(), resp: s.r.resp });
        }
        // take the next scripted op when there is room
        if let Some(op) = self.ops.front() {
            let room = match op {
                LiteOp::Write { .. } => self.aw_q.len() + self.out_w.len() < self.max_out,
                LiteOp::Read { .. } => self.ar_q.len() + self.out_r.len() < self.max_out,
            };
            if room {
                match self.ops.pop_front().expect("op") {
                    LiteOp::Write { addr, data, strb } => {
                        self.aw_q.push_back(addr);
                        self.w_q.push_back((data, strb));
                    }
                    LiteOp::Read { addr } => self.ar_q.push_back(addr),
                }
            }
        }
        if !self.sig.awvalid || aw_hs {
            if let Some(&a) = self.aw_q.front()
                && self.rng.pct(self.valid_pct)
            {
                self.sig.aw = self.req(a);
                self.next_id -= 0;
                self.sig.awvalid = true;
            } else {
                self.sig.awvalid = false;
            }
        }
        if !self.sig.wvalid || w_hs {
            if let Some((d, st)) = self.w_q.front()
                && self.rng.pct(self.valid_pct)
            {
                self.sig.w = WBeat { id: 0, data: d.clone(), strb: *st, last: true, user: 0 };
                self.sig.wvalid = true;
            } else {
                self.sig.wvalid = false;
            }
        }
        if !self.sig.arvalid || ar_hs {
            if let Some(&a) = self.ar_q.front()
                && self.rng.pct(self.valid_pct)
            {
                self.sig.ar = self.req(a);
                self.sig.arvalid = true;
            } else {
                self.sig.arvalid = false;
            }
        }
        self.sig.bready = self.rng.pct(self.ready_pct);
        self.sig.rready = self.rng.pct(self.ready_pct);
    }
}

/// A register block: `n_regs` registers of `data_bytes` each at `base`; byte strobes honoured; registers below `ro_regs` are read
/// only (SLVERR on write, nothing changes); addresses outside the block answer DECERR.
pub struct LiteRegs {
    pub cfg: Cfg,
    pub sig: SubSig,
    pub base: u64,
    pub regs: Vec<Vec<u8>>,
    pub ro_regs: usize,
    pub lat: (u32, u32),
    pub ready_pct: u32,
    rng: Rng,
    now: u64,
    aw_q: VecDeque<Req>,
    w_q: VecDeque<WBeat>,
    b_q: VecDeque<(u64, BResp)>,
    r_q: VecDeque<(u64, RBeat)>,
    pub writes: u64,
    pub reads: u64,
}

impl LiteRegs {
    pub fn new(cfg: Cfg, base: u64, n_regs: usize, seed: u64) -> Self {
        assert!(cfg.proto.lite());
        let regs = vec![vec![0u8; cfg.data_bytes]; n_regs];
        LiteRegs { cfg, sig: SubSig::default(), base, regs, ro_regs: 0, lat: (1, 3), ready_pct: 100, rng: Rng::new(seed), now: 0, aw_q: VecDeque::new(), w_q: VecDeque::new(), b_q: VecDeque::new(), r_q: VecDeque::new(), writes: 0, reads: 0 }
    }

    fn index(&self, addr: u64) -> Option<usize> {
        let off = addr.checked_sub(self.base)?;
        let i = (off / self.cfg.data_bytes as u64) as usize;
        (i < self.regs.len()).then_some(i)
    }

    pub fn idle(&self) -> bool {
        self.aw_q.is_empty() && self.w_q.is_empty() && self.b_q.is_empty() && self.r_q.is_empty()
    }

    pub fn clock(&mut self, reset_n: bool, m: &MgrSig) {
        if !reset_n {
            self.sig = SubSig::default();
            self.aw_q.clear();
            self.w_q.clear();
            self.b_q.clear();
            self.r_q.clear();
            return;
        }
        self.now += 1;
        let (aw_hs, w_hs, ar_hs) = (self.sig.awready && m.awvalid, self.sig.wready && m.wvalid, self.sig.arready && m.arvalid);
        if aw_hs {
            self.aw_q.push_back(m.aw.clone());
        }
        if w_hs {
            self.w_q.push_back(m.w.clone());
        }
        if ar_hs {
            let r = m.ar.clone();
            let lat = self.rng.range(u64::from(self.lat.0), u64::from(self.lat.1));
            let (resp, data) = match self.index(r.addr) {
                Some(i) => (OKAY, self.regs[i].clone()),
                None => (DECERR, vec![0; self.cfg.data_bytes]),
            };
            let id = if self.cfg.proto == Proto::Axi5Lite { r.id } else { 0 };
            self.reads += 1;
            self.r_q.push_back((self.now + lat, RBeat { id, data, resp, last: true, user: 0, idunq: false }));
        }
        // a write executes when its address and data are both here
        while !self.aw_q.is_empty() && !self.w_q.is_empty() {
            let a = self.aw_q.pop_front().expect("aw");
            let w = self.w_q.pop_front().expect("w");
            let lat = self.rng.range(u64::from(self.lat.0), u64::from(self.lat.1));
            let resp = match self.index(a.addr) {
                None => DECERR,
                Some(i) if i < self.ro_regs => SLVERR,
                Some(i) => {
                    for l in 0..self.cfg.data_bytes {
                        if w.strb >> l & 1 != 0 {
                            self.regs[i][l] = w.data[l];
                        }
                    }
                    OKAY
                }
            };
            let id = if self.cfg.proto == Proto::Axi5Lite { a.id } else { 0 };
            self.writes += 1;
            self.b_q.push_back((self.now + lat, BResp { id, resp, user: 0, idunq: false }));
        }
        if s_hs(self.sig.bvalid, m.bready) {
            self.sig.bvalid = false;
            self.b_q.pop_front();
        }
        if !self.sig.bvalid
            && let Some((t, b)) = self.b_q.front()
            && *t <= self.now
        {
            self.sig.b = b.clone();
            self.sig.bvalid = true;
        }
        if s_hs(self.sig.rvalid, m.rready) {
            self.sig.rvalid = false;
            self.r_q.pop_front();
        }
        if !self.sig.rvalid
            && let Some((t, r)) = self.r_q.front()
            && *t <= self.now
        {
            self.sig.r = r.clone();
            self.sig.rvalid = true;
        }
        self.sig.awready = self.aw_q.len() < 4 && self.rng.pct(self.ready_pct);
        self.sig.wready = self.w_q.len() < 4 && self.rng.pct(self.ready_pct);
        self.sig.arready = self.r_q.len() < 4 && self.rng.pct(self.ready_pct);
    }
}

fn s_hs(valid: bool, ready: bool) -> bool {
    valid && ready
}
