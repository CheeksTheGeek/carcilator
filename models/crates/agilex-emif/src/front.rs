// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4 slave front end of the Agilex 5 / Agilex 7 M-Series EMIF (256-bit data, one 32-byte beat per transfer, see the rules in `rules.rs`).
//!
//! Burst types: Agilex 5 FIXED / INCR / WRAP, 'b11 reserved; M-Series INCR / WRAP, 'b00 (FIXED, "not supported") and 'b11 reserved. A reserved burst is not executed:
//! its write data is consumed, a write is answered SLVERR, every read beat returns zero data with SLVERR (defined here). Reads are answered in the order the
//! addresses were accepted (one internal stream, AXI4 A5.3.1 holds for every ID); a write is answered when the last beat has been handed to the controller (posted).
//! M-Series exclusive accesses (awlock / arlock = 1): AXI4 A7.2 with one monitor per ID. Agilex 5 ignores awlock / arlock (defined here).

use crate::back::{Backend, BeatOp};
use crate::{AxiIn, AxiOut, BEAT, Cfg, EXOKAY, FIXED, Family, INCR, OKAY, SLVERR, WRAP, beat_addrs};
use crate::fault::Fault;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
struct WBurst {
    id: u32,
    addrs: Vec<u64>,
    done: usize,
    /// Not executed (reserved burst type, or a failed exclusive write).
    skip: bool,
    resp: u8,
}

#[derive(Clone, Debug)]
struct RBurst {
    id: u32,
    addrs: Vec<u64>,
    done: usize,
    err: bool,
    resp: u8,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    id: u32,
    last: bool,
    resp: u8,
    data: Option<[u8; BEAT]>,
}

pub struct Front {
    cfg: Cfg,
    aw: VecDeque<WBurst>,
    wq: VecDeque<([u8; BEAT], u32, bool)>,
    ar: VecDeque<RBurst>,
    bq: VecDeque<(u32, u8)>,
    pend: VecDeque<Pend>,
    rq: VecDeque<(u32, [u8; BEAT], u8, bool)>,
    last: AxiOut,
    /// Exclusive monitors: (id, low byte address, high byte address exclusive).
    mon: Vec<(u32, u64, u64)>,
    stalls: u32,
    hold: u32,
    nohold: u8,
    bidx: usize,
}

fn range(addrs: &[u64], size: u8) -> (u64, u64) {
    let sz = 1u64 << size.min(6);
    let lo = addrs.iter().copied().min().unwrap_or(0);
    let hi = addrs.iter().copied().max().unwrap_or(0);
    (lo / sz * sz, hi / sz * sz + sz)
}

impl Front {
    pub fn new(cfg: Cfg) -> Front {
        Front { cfg, aw: VecDeque::new(), wq: VecDeque::new(), ar: VecDeque::new(), bq: VecDeque::new(), pend: VecDeque::new(), rq: VecDeque::new(), last: AxiOut::default(), mon: vec![], stalls: 0, hold: 0, nohold: 0, bidx: 0 }
    }

    fn reserved(&self, burst: u8) -> bool {
        match self.cfg.family {
            Family::Agx5 => burst == 3,
            Family::Agx7M => burst == 0 || burst == 3,
        }
    }

    /// One user clock: `i` is what the master drives, `be` the backend (pushed to, popped from). Returns the outputs the master sees in the next cycle.
    pub fn cycle(&mut self, i: &AxiIn, be: &mut dyn Backend) -> AxiOut {
        let f = self.cfg.fault;
        let lo = self.last;
        let m = self.cfg.family == Family::Agx7M;
        if i.awvalid && lo.awready {
            let reserved = self.reserved(i.awburst);
            let mut burst = i.awburst;
            if reserved && f == Fault::ReservedExec {
                burst = INCR;
            }
            let addrs = beat_addrs(i.awaddr, i.awlen, i.awsize, burst);
            let (mut skip, mut resp) = (reserved && f != Fault::ReservedExec, OKAY);
            if skip {
                resp = if f == Fault::ReservedDecerr { crate::DECERR } else { SLVERR };
            }
            let (rlo, rhi) = range(&addrs, i.awsize);
            if m && !reserved {
                if i.awlock & 1 == 1 {
                    let hit = self.mon.iter().any(|&(id, l, h)| id == i.awid && l == rlo && h == rhi);
                    if hit || f == Fault::ExclAlways {
                        resp = EXOKAY;
                        // ExclAlways: EXOKAY although the monitor was lost, and the write is not performed
                        skip = !hit;
                    } else {
                        resp = OKAY;
                        skip = f != Fault::ExclWritesAnyway;
                    }
                    if hit {
                        self.mon.retain(|&(_, l, h)| h <= rlo || l >= rhi);
                    }
                } else {
                    self.mon.retain(|&(_, l, h)| h <= rlo || l >= rhi);
                }
            }
            let same_pending = !self.bq.is_empty() || !self.aw.is_empty();
            self.aw.push_back(WBurst { id: i.awid, addrs, done: 0, skip, resp });
            if f == Fault::BEarly && !same_pending {
                self.bq.push_back((i.awid, resp));
            }
        }
        if i.wvalid && lo.wready {
            self.wq.push_back((i.wdata, i.wstrb, i.wlast));
        }
        if i.arvalid && lo.arready {
            let reserved = self.reserved(i.arburst);
            let mut burst = i.arburst;
            if reserved && f == Fault::ReservedExec {
                burst = INCR;
            }
            if (burst == FIXED && f == Fault::FixedAsIncr) || (burst == WRAP && f == Fault::WrapAsIncr) {
                burst = INCR;
            }
            let addrs = beat_addrs(i.araddr, i.arlen, i.arsize, burst);
            let mut resp = OKAY;
            let err = reserved && f != Fault::ReservedExec;
            if err {
                resp = if f == Fault::ReservedDecerr { crate::DECERR } else { SLVERR };
            } else if m && i.arlock & 1 == 1 {
                let (rlo, rhi) = range(&addrs, i.arsize);
                self.mon.retain(|&(id, _, _)| id != i.arid);
                self.mon.push((i.arid, rlo, rhi));
                resp = EXOKAY;
            }
            self.ar.push_back(RBurst { id: i.arid, addrs, done: 0, err, resp });
        }
        if lo.bvalid && i.bready {
            self.bq.pop_front();
        }
        if lo.rvalid && i.rready {
            self.rq.pop_front();
        }

        // write engine: one W beat per clock
        if let (Some(b), Some(&(data, strb, _wl))) = (self.aw.front_mut(), self.wq.front()) {
            let a = b.addrs[b.done];
            let beat = a / BEAT as u64;
            let ok = b.skip || be.can_push();
            if ok {
                self.wq.pop_front();
                if !b.skip {
                    let strb = if f == Fault::StrobeIgnored { u32::MAX } else { strb };
                    be.push(BeatOp { write: true, beat, data, strb });
                }
                b.done += 1;
                if b.done == b.addrs.len() {
                    let (id, resp) = (b.id, b.resp);
                    self.aw.pop_front();
                    self.bq.push_back((id, resp));
                }
            }
        }
        // read engine: one beat command per clock
        if self.pend.len() < 32
            && let Some(b) = self.ar.front_mut()
        {
            let last = b.done + 1 == b.addrs.len();
            if b.err {
                self.pend.push_back(Pend { id: b.id, last, resp: b.resp, data: Some([0; BEAT]) });
                b.done += 1;
            } else if be.can_push() {
                let beat = b.addrs[b.done] / BEAT as u64;
                be.push(BeatOp { write: false, beat, data: [0; BEAT], strb: 0 });
                self.pend.push_back(Pend { id: b.id, last, resp: b.resp, data: None });
                b.done += 1;
            }
            if b.done == b.addrs.len() {
                self.ar.pop_front();
            }
        }
        while let Some(d) = be.pop() {
            let p = self.pend.iter_mut().find(|p| p.data.is_none()).expect("read data without a pending beat");
            p.data = Some(d);
        }
        if f == Fault::OrdSwap {
            self.ord_swap();
        }
        while self.pend.front().is_some_and(|p| p.data.is_some()) && !self.hold_head() {
            let p = self.pend.pop_front().unwrap();
            let mut d = p.data.unwrap();
            let mut resp = p.resp;
            if f == Fault::DataFlip && resp == OKAY {
                d[0] ^= 1;
            }
            if f == Fault::OkayAsSlverr && resp == OKAY {
                resp = SLVERR;
            }
            let mut last = p.last;
            if f == Fault::RlastEarly && p.last && self.bidx > 0 && self.rq.back().is_some_and(|b| b.0 == p.id && !b.3) && !(self.rq.len() == 1 && self.last.rvalid) {
                // rlast one beat early: the beat before the last carries it, the last beat does not (a burst of at least two beats)
                self.rq.back_mut().unwrap().3 = true;
                last = false;
            }
            self.rq.push_back((p.id, d, resp, last));
            self.bidx += 1;
            if p.last {
                self.bidx = 0;
                self.hold = 0;
                self.nohold = self.nohold.saturating_sub(1);
            }
        }

        let mut o = AxiOut { cal: be.cal(), ..AxiOut::default() };
        let ready = o.cal || f == Fault::CalEarly;
        o.awready = ready && self.aw.len() < 2;
        o.wready = ready && self.wq.len() < 4;
        o.arready = ready && self.ar.len() < 2;
        if let Some(&(id, resp)) = self.bq.front() {
            o.bvalid = true;
            o.bid = if f == Fault::BidWrong { id ^ 0x40 } else { id };
            o.bresp = resp;
        }
        if let Some(&(id, d, resp, last)) = self.rq.front() {
            o.rvalid = true;
            o.rid = if f == Fault::RidWrong { id ^ 0x40 } else { id };
            o.rdata = d;
            o.rresp = resp;
            o.rlast = last;
        }
        if f == Fault::RStallDrop && lo.rvalid && !i.rready {
            // the response is withdrawn every other cycle while the master stalls
            self.stalls += 1;
            if self.stalls % 2 == 1 {
                o.rvalid = false;
            }
        }
        self.last = o;
        o
    }

    /// OrdSwap: the oldest complete read burst is held back (up to 600 clocks) until a burst with the same ID and length behind it is complete, then the two swap places.
    fn hold_head(&self) -> bool {
        self.cfg.fault == Fault::OrdSwap && self.nohold == 0 && self.hold < 600
    }

    fn ord_swap(&mut self) {
        if self.nohold > 0 {
            return;
        }
        let ends: Vec<usize> = self.pend.iter().enumerate().filter(|(_, p)| p.last).map(|(k, _)| k).collect();
        let complete = |n: usize, p: &VecDeque<Pend>| p.iter().take(n + 1).all(|x| x.data.is_some());
        if let Some(&e1) = ends.first() {
            if complete(e1, &self.pend) {
                if let Some(&e2) = ends.get(1)
                    && complete(e2, &self.pend)
                    && self.pend[0].id == self.pend[e2].id
                    && e1 + 1 == e2 - e1
                {
                    let all: Vec<Pend> = self.pend.drain(..).collect();
                    let (a, rest) = all.split_at(e1 + 1);
                    let (b, tail) = rest.split_at(e1 + 1);
                    self.pend.extend(b.iter().copied());
                    self.pend.extend(a.iter().copied());
                    self.pend.extend(tail.iter().copied());
                    self.nohold = 2;
                } else {
                    self.hold += 1;
                }
            }
        } else {
            self.hold = 0;
        }
    }

    pub fn idle(&self) -> bool {
        self.aw.is_empty() && self.wq.is_empty() && self.ar.is_empty() && self.bq.is_empty() && self.pend.is_empty() && self.rq.is_empty()
    }
}
