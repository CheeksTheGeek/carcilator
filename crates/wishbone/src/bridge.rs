// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Wishbone <-> AXI4 bridges (written against the `amba` signal bundles; the AXI side is checked by `amba::check::Checker`).
//!
//! * [`WbToAxi`]: a Wishbone Slave that is an AXI4 Manager. One request at a time: each Wishbone beat becomes one single-beat full-width
//!   AXI4 transfer (`SEL` becomes `WSTRB`), `SLVERR` / `DECERR` become `ERR` (an interface without `ERR` gets `ACK`). Standard and pipelined
//!   (`STALL` HIGH while a request is in flight). CTI / BTE burst information is not used (every beat is a separate transfer).
//! * [`AxiToWb`]: an AXI4 Subordinate that is a Wishbone Master (the scripted interface of [`crate::master::Master`]): an INCR burst of
//!   full-width beats becomes one Wishbone bus cycle (CTI incrementing burst with `EOB`, or classic beats without CTI); write strobes
//!   become `SEL`; an `ERR` becomes `SLVERR`. FIXED / WRAP bursts, narrow and unaligned transfers are not bridged (listed in the README).

use std::collections::VecDeque;

use amba::types::{BResp, INCR, MgrSig, RBeat, Req, SLVERR, SubSig, WBeat};

use crate::master::{Beat, Kind, Master, MasterCfg, WbCycle};
use crate::types::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum W2A {
    Idle,
    Addr,
    Ack,
}

pub struct WbToAxi {
    /// the Wishbone-side drive (`dat` = `DAT_I`)
    pub wb: WbS,
    /// the AXI-side drive
    pub axi: MgrSig,
    cfg: WbCfg,
    st: W2A,
    req: WbM,
    aw_done: bool,
    w_done: bool,
    err: bool,
    rdata: u64,
    pub transfers: u64,
}

impl WbToAxi {
    pub fn new(cfg: WbCfg) -> Self {
        WbToAxi { wb: WbS::default(), axi: MgrSig::default(), cfg, st: W2A::Idle, req: WbM::default(), aw_done: false, w_done: false, err: false, rdata: 0, transfers: 0 }
    }

    pub fn idle(&self) -> bool {
        self.st == W2A::Idle
    }

    fn bytes(&self, v: u64) -> Vec<u8> {
        v.to_le_bytes()[..self.cfg.data_bytes].to_vec()
    }

    fn size(&self) -> u8 {
        self.cfg.data_bytes.trailing_zeros() as u8
    }

    pub fn clock(&mut self, rst: bool, m: &WbM, a: &amba::types::SubSig) {
        if rst {
            self.wb = WbS::default();
            self.axi = MgrSig::default();
            self.st = W2A::Idle;
            return;
        }
        let c = self.cfg.clone();
        match self.st {
            W2A::Idle => {
                // standard mode accepts on a request seen; pipelined mode on a request seen while STALL was LOW
                let accepted = m.cyc && m.stb && (!c.pipelined || !self.wb.stall);
                if accepted {
                    self.req = m.clone();
                    let addr = m.adr * c.data_bytes as u64;
                    let r = Req { id: 0, addr, len: 0, size: self.size(), burst: INCR, ..Default::default() };
                    if m.we {
                        self.axi.awvalid = true;
                        self.axi.aw = r;
                        self.axi.wvalid = true;
                        self.axi.w = WBeat { id: 0, data: self.bytes(m.dat), strb: u128::from(m.sel), last: true, user: 0 };
                        self.axi.bready = true;
                    } else {
                        self.axi.arvalid = true;
                        self.axi.ar = r;
                        self.axi.rready = true;
                    }
                    self.aw_done = false;
                    self.w_done = false;
                    self.st = W2A::Addr;
                    self.wb.stall = c.pipelined;
                } else {
                    self.wb.stall = false;
                }
                self.wb.ack = false;
                self.wb.err = false;
            }
            W2A::Addr => {
                if self.axi.awvalid && a.awready {
                    self.axi.awvalid = false;
                    self.aw_done = true;
                }
                if self.axi.wvalid && a.wready {
                    self.axi.wvalid = false;
                    self.w_done = true;
                }
                if self.axi.arvalid && a.arready {
                    self.axi.arvalid = false;
                    self.aw_done = true;
                }
                let mut resp = None;
                if self.req.we {
                    if a.bvalid && self.axi.bready {
                        resp = Some((a.b.resp, 0u64));
                    }
                } else if a.rvalid && self.axi.rready {
                    let mut v = [0u8; 8];
                    v[..c.data_bytes].copy_from_slice(&a.r.data[..c.data_bytes]);
                    resp = Some((a.r.resp, u64::from_le_bytes(v)));
                }
                if let Some((r, d)) = resp {
                    self.axi.bready = false;
                    self.axi.rready = false;
                    self.err = r >= SLVERR && c.err;
                    self.rdata = d;
                    self.wb = WbS { ack: !self.err, err: self.err, stall: c.pipelined, dat: if self.req.we { 0 } else { d & c.data_mask() }, ..Default::default() };
                    self.st = W2A::Ack;
                    self.transfers += 1;
                }
            }
            W2A::Ack => {
                self.wb = WbS { stall: false, ..Default::default() };
                self.st = W2A::Idle;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------

pub struct AxiToWb {
    /// the AXI-side drive
    pub axi: SubSig,
    pub master: Master,
    cfg: WbCfg,
    awq: Option<Req>,
    arq: Option<Req>,
    wq: VecDeque<WBeat>,
    busy: Option<(bool, u32, usize)>,
    bq: VecDeque<BResp>,
    rq: VecDeque<RBeat>,
    pub writes: u64,
    pub reads: u64,
    next_tag: u64,
}

impl AxiToWb {
    pub fn new(cfg: WbCfg, seed: u64) -> Self {
        let mut mc = MasterCfg::new(cfg.clone());
        mc.n_cycles = 0;
        mc.stb_gap_pct = 25;
        mc.idle_max = 1;
        let mut master = Master::new(mc);
        master.keep_results = true;
        AxiToWb { axi: SubSig::default(), master, cfg, awq: None, arq: None, wq: VecDeque::new(), busy: None, bq: VecDeque::new(), rq: VecDeque::new(), writes: 0, reads: 0, next_tag: seed << 32 }
    }

    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.awq.is_none() && self.arq.is_none() && self.bq.is_empty() && self.rq.is_empty() && self.master.done()
    }

    /// State summary for failure messages.
    pub fn describe(&self) -> String {
        format!("busy={:?} awq={} arq={} wq={} bq={} rq={} master.done={} cyc={} stb={} w/r={}/{}", self.busy, self.awq.is_some(), self.arq.is_some(), self.wq.len(), self.bq.len(), self.rq.len(), self.master.done(), self.master.sig.cyc, self.master.sig.stb, self.writes, self.reads)
    }

    fn word(&self, b: &[u8]) -> u64 {
        let mut v = [0u8; 8];
        v[..self.cfg.data_bytes].copy_from_slice(&b[..self.cfg.data_bytes]);
        u64::from_le_bytes(v)
    }

    /// The beats of one AXI burst. A Wishbone burst keeps `SEL` constant (RULE 4.40), so a write whose strobes change is split into runs
    /// of equal `SEL`, each run ending with its own end-of-burst beat, all inside one bus cycle.
    fn burst_beats(&self, adr: u64, n: usize, write: bool, data: &[(u64, u8)]) -> Vec<Beat> {
        let full = self.cfg.sel_mask();
        (0..n)
            .map(|i| {
                let (dat, sel) = if write { data[i] } else { (0, full) };
                let run_end = i + 1 == n || (write && data[i + 1].1 != sel);
                let cti = if !self.cfg.cti { CTI_CLASSIC } else if run_end { CTI_EOB } else { CTI_INC };
                Beat { write, adr: adr + i as u64, dat, sel, cti, bte: 0 }
            })
            .collect()
    }

    pub fn clock(&mut self, rst: bool, m: &MgrSig, s: &WbS) {
        if rst {
            self.axi = SubSig::default();
            self.awq = None;
            self.arq = None;
            self.wq.clear();
            self.busy = None;
            self.bq.clear();
            self.rq.clear();
            self.master.clock(true, s);
            return;
        }
        // AXI handshakes of this edge
        if self.axi.awready && m.awvalid {
            self.awq = Some(m.aw.clone());
        }
        if self.axi.wready && m.wvalid {
            self.wq.push_back(m.w.clone());
        }
        if self.axi.arready && m.arvalid {
            self.arq = Some(m.ar.clone());
        }
        if self.axi.bvalid && m.bready {
            self.bq.pop_front();
        }
        if self.axi.rvalid && m.rready {
            self.rq.pop_front();
        }
        self.master.clock(false, s);
        // finished Wishbone bus cycle
        if let Some(res) = self.master.results.pop_front() {
            let (write, id, n) = self.busy.take().expect("a bus cycle result without a transaction");
            if write {
                self.bq.push_back(BResp { id, resp: if res.err { SLVERR } else { 0 }, ..Default::default() });
                self.writes += 1;
            } else {
                for i in 0..n {
                    let d = if res.err { 0 } else { res.reads.get(i).copied().unwrap_or(0) };
                    self.rq.push_back(RBeat { id, data: d.to_le_bytes()[..self.cfg.data_bytes].to_vec(), resp: if res.err { SLVERR } else { 0 }, last: i + 1 == n, ..Default::default() });
                }
                self.reads += 1;
            }
        }
        // start the next transaction
        if self.busy.is_none() {
            let wr_ready = self.awq.as_ref().is_some_and(|a| self.wq.len() > a.len as usize);
            if wr_ready {
                let a = self.awq.take().expect("aw");
                let n = a.len as usize + 1;
                let data: Vec<(u64, u8)> = (0..n)
                    .map(|_| {
                        let b = self.wq.pop_front().expect("w beat");
                        (self.word(&b.data), b.strb as u8)
                    })
                    .collect();
                let adr = a.addr / self.cfg.data_bytes as u64;
                let beats = self.burst_beats(adr, n, true, &data);
                self.next_tag += 1;
                self.master.push(WbCycle { tag: self.next_tag, kind: if n == 1 { Kind::Single } else { Kind::Block }, beats });
                self.busy = Some((true, a.id, n));
            } else if let Some(a) = self.arq.take() {
                let n = a.len as usize + 1;
                let beats = self.burst_beats(a.addr / self.cfg.data_bytes as u64, n, false, &[]);
                self.next_tag += 1;
                self.master.push(WbCycle { tag: self.next_tag, kind: if n == 1 { Kind::Single } else { Kind::Burst }, beats });
                self.busy = Some((false, a.id, n));
            }
        }
        // drive
        self.axi.awready = self.awq.is_none() && self.busy.is_none_or(|b| !b.0);
        self.axi.wready = self.wq.len() < 300;
        self.axi.arready = self.arq.is_none();
        if let Some(b) = self.bq.front() {
            self.axi.bvalid = true;
            self.axi.b = b.clone();
        } else {
            self.axi.bvalid = false;
        }
        if let Some(r) = self.rq.front() {
            self.axi.rvalid = true;
            self.axi.r = r.clone();
        } else {
            self.axi.rvalid = false;
        }
    }
}
