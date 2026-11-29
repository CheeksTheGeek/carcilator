// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon-MM <-> AXI4 bridges (written against the `amba` signal bundles; the AXI side is checked by `amba::check::Checker`).
//!
//! * [`AvmToAxi`]: an Avalon-MM Agent that is an AXI4 Manager. One transaction at a time (`waitrequest` HIGH while it is in flight): an
//!   Avalon write burst becomes AXI INCR bursts (`byteenable` becomes `WSTRB` per beat), a read burst AR commands with `len = beats - 1`; a burst that
//!   would cross a 4 KB boundary (AXI REQ-7, H A3.4.1) is split at the boundary into consecutive AXI bursts.
//!   `writeresponsevalid` / `response` are produced when the interface has them (SLVERR / DECERR map to response 2 / 3).
//! * [`AxiToAvm`]: an AXI4 Subordinate that is an Avalon-MM Host (the scripted interface of [`crate::mm::Host`]): INCR bursts of
//!   full-width aligned beats become Avalon bursts (split at the interface's longest burst); `WSTRB` becomes `byteenable`.
//!   FIXED / WRAP bursts, narrow and unaligned transfers are not bridged (listed in the README).

use std::collections::VecDeque;

use amba::types::{BResp, DECERR, INCR, MgrSig, RBeat, Req, SLVERR, SubSig, WBeat};

use crate::mm::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum A2X {
    Idle,
    Collect,
    WrAxi,
    RdAxi,
}

pub struct AvmToAxi {
    /// the Avalon-side drive
    pub avs: AvS,
    /// the AXI-side drive
    pub axi: MgrSig,
    cfg: AvmCfg,
    st: A2X,
    addr: u64,
    total: u32,
    beats: VecDeque<(Vec<u8>, u128)>,
    w_sent: usize,
    aw_done: bool,
    ar_done: bool,
    rq: VecDeque<RBeat>,
    got: u32,
    resp_out: Option<u8>,
    /// the AXI bursts still to issue for the current Avalon burst: (byte address, first beat, beats)
    chunks: VecDeque<(u64, usize, usize)>,
    /// write: one past the last beat of the burst being sent
    chunk_end: usize,
    /// worst response of the AXI bursts of the current write
    wresp: u8,
    pub transfers: u64,
    /// Avalon bursts that were split at a 4 KB boundary
    pub splits: u64,
}

/// Split `beats` words of `nb` bytes starting at byte address `addr` at 4 KB boundaries.
fn split_4k(addr: u64, beats: usize, nb: u64) -> VecDeque<(u64, usize, usize)> {
    let mut out = VecDeque::new();
    let mut first = 0;
    while first < beats {
        let a = addr + first as u64 * nb;
        let room = ((4096 - a % 4096) / nb).max(1) as usize;
        let n = room.min(beats - first);
        out.push_back((a, first, n));
        first += n;
    }
    out
}

fn avs_resp(r: u8) -> u8 {
    match r {
        SLVERR => RESP_SLVERR,
        DECERR => RESP_DECODEERROR,
        _ => RESP_OKAY,
    }
}

impl AvmToAxi {
    pub fn new(cfg: AvmCfg) -> Self {
        let avs = AvS { readdata: vec![0; cfg.data_bytes], ..Default::default() };
        AvmToAxi { avs, axi: MgrSig::default(), cfg, st: A2X::Idle, addr: 0, total: 0, beats: VecDeque::new(), w_sent: 0, aw_done: false, ar_done: false, rq: VecDeque::new(), got: 0, resp_out: None, chunks: VecDeque::new(), chunk_end: 0, wresp: 0, transfers: 0, splits: 0 }
    }

    /// State summary for failure messages.
    pub fn describe(&self) -> String {
        format!("st={:?} total={} beats={} w_sent={} aw_done={} ar_done={} got={} rq={} aw={} w={} wlast={}", self.st, self.total, self.beats.len(), self.w_sent, self.aw_done, self.ar_done, self.got, self.rq.len(), self.axi.awvalid, self.axi.wvalid, self.axi.w.last)
    }

    pub fn idle(&self) -> bool {
        self.st == A2X::Idle && self.rq.is_empty() && self.resp_out.is_none()
    }

    /// Issue the next AXI write burst of the current Avalon burst: AW now, its W beats as the channel allows.
    fn start_write_chunk(&mut self) {
        let (addr, first, n) = self.chunks.pop_front().expect("a write chunk");
        self.axi.awvalid = true;
        self.axi.aw = Req { id: 0, addr, len: (n - 1) as u8, size: self.size(), burst: INCR, ..Default::default() };
        self.aw_done = false;
        self.w_sent = first;
        self.chunk_end = first + n;
        self.axi.bready = true;
    }

    /// Issue the next AXI read burst of the current Avalon burst.
    fn start_read_chunk(&mut self) {
        let (addr, _, n) = self.chunks.pop_front().expect("a read chunk");
        self.axi.arvalid = true;
        self.axi.ar = Req { id: 0, addr, len: (n - 1) as u8, size: self.size(), burst: INCR, ..Default::default() };
        self.ar_done = false;
        self.axi.rready = true;
    }

    fn size(&self) -> u8 {
        self.cfg.data_bytes.trailing_zeros() as u8
    }

    pub fn clock(&mut self, reset_n: bool, m: &AvM, a: &SubSig) {
        let c = self.cfg.clone();
        let nb = c.data_bytes;
        if !reset_n {
            self.avs = AvS { readdata: vec![0; nb], waitrequest: true, ..Default::default() };
            self.axi = MgrSig::default();
            self.st = A2X::Idle;
            self.beats.clear();
            self.rq.clear();
            self.resp_out = None;
            return;
        }
        // Avalon responses driven this cycle were seen
        self.avs.readdatavalid = false;
        self.avs.writeresponsevalid = false;
        // AXI handshakes
        if self.axi.awvalid && a.awready {
            self.axi.awvalid = false;
            self.aw_done = true;
        }
        if self.axi.wvalid && a.wready {
            self.axi.wvalid = false;
            self.w_sent += 1;
        }
        if self.axi.arvalid && a.arready {
            self.axi.arvalid = false;
            self.ar_done = true;
        }
        // a command accepted at this edge
        let cmd = m.read || m.write;
        let accepted = cmd && !self.avs.waitrequest;
        if accepted {
            let bc = if c.burst_bits > 0 { m.burstcount.max(1) } else { 1 };
            if m.write {
                if self.st == A2X::Idle {
                    self.addr = m.address;
                    self.total = bc;
                    self.beats.clear();
                    self.st = A2X::Collect;
                }
                let be = if c.byteenable { m.byteenable } else { c.be_mask() };
                self.beats.push_back((m.writedata.clone(), be));
                if self.beats.len() as u32 == self.total {
                    self.chunks = split_4k(self.addr * nb as u64, self.beats.len(), nb as u64);
                    self.splits += u64::from(self.chunks.len() > 1);
                    self.wresp = 0;
                    self.start_write_chunk();
                    self.st = A2X::WrAxi;
                }
            } else if self.st == A2X::Idle {
                self.chunks = split_4k(m.address * nb as u64, bc as usize, nb as u64);
                self.splits += u64::from(self.chunks.len() > 1);
                self.got = 0;
                self.total = bc;
                self.start_read_chunk();
                self.st = A2X::RdAxi;
            }
        }
        match self.st {
            A2X::WrAxi => {
                if !self.axi.wvalid && self.w_sent < self.chunk_end {
                    let (d, be) = self.beats[self.w_sent].clone();
                    self.axi.wvalid = true;
                    self.axi.w = WBeat { id: 0, data: d, strb: be, last: self.w_sent + 1 == self.chunk_end, user: 0 };
                }
                if a.bvalid && self.axi.bready {
                    self.axi.bready = false;
                    self.wresp = self.wresp.max(a.b.resp);
                    if self.chunks.is_empty() {
                        self.resp_out = Some(avs_resp(self.wresp));
                        self.transfers += 1;
                        self.st = A2X::Idle;
                        self.beats.clear();
                    } else {
                        self.start_write_chunk();
                    }
                }
            }
            A2X::RdAxi if a.rvalid && self.axi.rready => {
                self.rq.push_back(a.r.clone());
                self.got += 1;
                if self.got == self.total {
                    self.axi.rready = false;
                    self.transfers += 1;
                    self.st = A2X::Idle;
                } else if a.r.last && !self.chunks.is_empty() {
                    self.start_read_chunk();
                }
            }
            _ => {}
        }
        // Avalon drive for the next cycle
        if let Some(r) = self.rq.pop_front() {
            self.avs.readdatavalid = true;
            self.avs.readdata = r.data.clone();
            self.avs.response = avs_resp(r.resp);
        } else if let Some(r) = self.resp_out.take()
            && c.wrv
        {
            self.avs.writeresponsevalid = true;
            self.avs.response = r;
        }
        self.avs.waitrequest = !matches!(self.st, A2X::Idle | A2X::Collect) || !self.rq.is_empty() || self.resp_out.is_some();
    }
}

// ---------------------------------------------------------------------------------------------------------------------

struct Txn {
    write: bool,
    id: u32,
    beats: usize,
    chunks_left: usize,
    data: Vec<Vec<u8>>,
    resp: u8,
}

pub struct AxiToAvm {
    /// the AXI-side drive
    pub axi: SubSig,
    pub host: Host,
    cfg: AvmCfg,
    awq: Option<Req>,
    arq: Option<Req>,
    wq: VecDeque<WBeat>,
    busy: Option<Txn>,
    bq: VecDeque<BResp>,
    rq: VecDeque<RBeat>,
    pub writes: u64,
    pub reads: u64,
}

impl AxiToAvm {
    pub fn new(cfg: AvmCfg, seed: u64) -> Self {
        let mut hc = HostCfg::new(cfg.clone());
        hc.n_ops = 0;
        hc.seed = seed;
        hc.valid_pct = 85;
        hc.pause_pct = 15;
        let mut host = Host::new(hc);
        host.keep_results = true;
        AxiToAvm { axi: SubSig::default(), host, cfg, awq: None, arq: None, wq: VecDeque::new(), busy: None, bq: VecDeque::new(), rq: VecDeque::new(), writes: 0, reads: 0 }
    }

    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.awq.is_none() && self.arq.is_none() && self.bq.is_empty() && self.rq.is_empty() && self.host.done()
    }

    pub fn clock(&mut self, reset_n: bool, m: &MgrSig, s: &AvS) {
        let c = self.cfg.clone();
        if !reset_n {
            self.axi = SubSig::default();
            self.awq = None;
            self.arq = None;
            self.wq.clear();
            self.busy = None;
            self.bq.clear();
            self.rq.clear();
            self.host.clock(false, s);
            return;
        }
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
        self.host.clock(true, s);
        while let Some(res) = self.host.results.pop_front() {
            let t = self.busy.as_mut().expect("an Avalon result without a transaction");
            t.chunks_left -= 1;
            if res.resp != RESP_OKAY && t.resp == 0 {
                t.resp = res.resp;
            }
            t.data.extend(res.data);
            if t.chunks_left == 0 {
                let t = self.busy.take().expect("txn");
                let resp = match t.resp {
                    RESP_SLVERR => SLVERR,
                    RESP_DECODEERROR => DECERR,
                    _ => 0,
                };
                if t.write {
                    self.bq.push_back(BResp { id: t.id, resp, ..Default::default() });
                    self.writes += 1;
                } else {
                    for i in 0..t.beats {
                        let data = if resp == 0 { t.data[i].clone() } else { vec![0; c.data_bytes] };
                        self.rq.push_back(RBeat { id: t.id, data, resp, last: i + 1 == t.beats, ..Default::default() });
                    }
                    self.reads += 1;
                }
            }
        }
        if self.busy.is_none() {
            let wr_ready = self.awq.as_ref().is_some_and(|a| self.wq.len() > a.len as usize);
            let max = c.max_burst() as usize;
            if wr_ready {
                let a = self.awq.take().expect("aw");
                let n = a.len as usize + 1;
                let nb = c.data_bytes as u64;
                let words: Vec<(Vec<u8>, u128)> = (0..n)
                    .map(|_| {
                        let b = self.wq.pop_front().expect("w beat");
                        (b.data, b.strb)
                    })
                    .collect();
                // a beat whose strobes are not adjacent (Avalon requires adjacent byteenable lanes) is written as one Avalon write per run
                let mut chunks = 0;
                let mut burst: Vec<(Vec<u8>, u128)> = Vec::new();
                let mut start = a.addr / nb;
                let flush = |host: &mut Host, burst: &mut Vec<(Vec<u8>, u128)>, start: u64, chunks: &mut usize| {
                    if !burst.is_empty() {
                        host.push(AvOp::Write { addr: start, beats: std::mem::take(burst), tag: 0 });
                        *chunks += 1;
                    }
                };
                for (word, (d, be)) in (start..).zip(words) {
                    let tz = be.trailing_zeros();
                    let contiguous = be == 0 || ((be >> tz) & ((be >> tz) + 1)) == 0;
                    if contiguous {
                        if burst.len() == max {
                            flush(&mut self.host, &mut burst, start, &mut chunks);
                            start = word;
                        }
                        if burst.is_empty() {
                            start = word;
                        }
                        burst.push((d, be));
                    } else {
                        flush(&mut self.host, &mut burst, start, &mut chunks);
                        let mut rest = be;
                        while rest != 0 {
                            let tz = rest.trailing_zeros();
                            let run = (rest >> tz).trailing_ones();
                            let m = ((1u128 << run) - 1) << tz;
                            self.host.push(AvOp::Write { addr: word, beats: vec![(d.clone(), m)], tag: 0 });
                            chunks += 1;
                            rest &= !m;
                        }
                    }
                }
                flush(&mut self.host, &mut burst, start, &mut chunks);
                self.busy = Some(Txn { write: true, id: a.id, beats: n, chunks_left: chunks, data: Vec::new(), resp: 0 });
            } else if let Some(a) = self.arq.take() {
                let n = a.len as usize + 1;
                let nb = c.data_bytes as u64;
                let mut chunks = 0;
                let mut done = 0;
                while done < n {
                    let k = (n - done).min(max);
                    self.host.push(AvOp::Read { addr: a.addr / nb + done as u64, n: k as u32, be: c.be_mask(), tag: 0 });
                    chunks += 1;
                    done += k;
                }
                self.busy = Some(Txn { write: false, id: a.id, beats: n, chunks_left: chunks, data: Vec::new(), resp: 0 });
            }
        }
        self.axi.awready = self.awq.is_none() && self.busy.as_ref().is_none_or(|t| !t.write);
        self.axi.wready = self.wq.len() < 300;
        self.axi.arready = self.arq.is_none();
        match self.bq.front() {
            Some(b) => {
                self.axi.bvalid = true;
                self.axi.b = b.clone();
            }
            None => self.axi.bvalid = false,
        }
        match self.rq.front() {
            Some(r) => {
                self.axi.rvalid = true;
                self.axi.r = r.clone();
            }
            None => self.axi.rvalid = false,
        }
    }
}
