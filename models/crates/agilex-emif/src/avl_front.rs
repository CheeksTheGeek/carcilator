// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-MM slave front end of the Agilex 7 F-Series / I-Series EMIF IP, DDR4 (UG-683216 Tables 28 and 29): `ctrl_amm` over a 32-byte-word `Backend`.
//!
//! Semantics (Avalon Interface Specifications MNL-AVABUSREF-683091, "AVL", and the guide):
//! * `amm_ready` is a ready (Table 28), the inverse of waitrequest. A cycle carries a command when `(amm_read | amm_write) & amm_ready` (AVL 3.5.1). Both high: the write is
//!   taken and the read is ignored (defined here).
//! * Addresses are word addresses of one 256-bit word (`BeatOp.beat`); a burst of `burstcount` n is n consecutive words from the address captured with the FIRST beat
//!   ("the bursting agent must capture address and burstcount only once for each burst", AVL 3.5.5): address and burstcount of the later beats of a write burst are ignored.
//!   A write burst takes n beats (a beat is a cycle with `amm_write & amm_ready`; `amm_write` may drop in between, AVL 3.5.5.1). A read burst is one command, answered by n
//!   `amm_readdatavalid` pulses in command order with at least one cycle between the accepted command and the first pulse (AVL 3.5.4.1 / 3.5.5.2); the read data has no
//!   back-pressure. Commands run in acceptance order (a read sees every write accepted before it; defined here). A burstcount of 0 is executed as 1 (defined here).
//! * `amm_byteenable` selects the lanes of a write; a write with byteenable 0 changes nothing (AVL 3.5.5.1); it is ignored on reads. `amm_beginbursttransfer` is ignored
//!   (AVL: "an agent can always internally calculate the start of the next write burst"), `ctrl_auto_precharge_req` and `ctrl_user_priority_hi` have no effect.
//! * `amm_early_ready` (Table 29) in cycle t is `amm_ready` of cycle t+1. The ready of cycle t+1 is therefore decided from the state at the START of cycle t, before the
//!   command of cycle t is known: the threshold below leaves room for the two commands that can still arrive (defined here).
//! * Calibration: no ready before `local_cal_success` (section 3.5, defined here); `local_cal_fail` is never raised by the model.

use crate::BEAT;
use crate::avl_rules::AvlFault;
use crate::back::{Backend, BeatOp};
use std::collections::VecDeque;

pub const ADDR_BITS: u32 = 27;
pub const ADDR_MASK: u32 = (1 << ADDR_BITS) - 1;
pub const MAX_BURST: u8 = 127;
pub const ALL_LANES: u32 = u32::MAX;
/// amm_ready of the next cycle but one is low once this many beat operations wait for the controller.
const OPS_LIMIT: usize = 48;

#[derive(Clone, Copy, Debug)]
pub struct AvlIn {
    pub read: bool,
    pub write: bool,
    pub address: u32,
    pub writedata: [u8; BEAT],
    pub burstcount: u8,
    pub byteenable: u32,
    pub bbt: bool,
}

impl Default for AvlIn {
    fn default() -> AvlIn {
        AvlIn { read: false, write: false, address: 0, writedata: [0; BEAT], burstcount: 1, byteenable: ALL_LANES, bbt: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AvlOut {
    /// local_cal_success.
    pub cal: bool,
    /// local_cal_fail.
    pub cal_fail: bool,
    pub ready: bool,
    pub early_ready: bool,
    pub readdatavalid: bool,
    pub readdata: [u8; BEAT],
}

#[derive(Clone, Copy, Debug)]
pub struct AvlCfg {
    /// Data masking enabled (half-rate controller: wordAddrDivBy 1 and any byteenable; disabled: even addresses and full byteenable).
    pub dm: bool,
    pub fault: AvlFault,
}

impl AvlCfg {
    pub fn new() -> AvlCfg {
        AvlCfg { dm: true, fault: AvlFault::None }
    }
}

impl Default for AvlCfg {
    fn default() -> AvlCfg {
        AvlCfg::new()
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    W { word: u32, data: [u8; BEAT], be: u32 },
    R { word: u32, last: bool },
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    last: bool,
    data: Option<[u8; BEAT]>,
}

/// The burstcount a command is executed with: 0 counts as 1 (defined here).
pub fn burst_of(bc: u8) -> u32 {
    (bc & MAX_BURST).max(1) as u32
}

pub struct AvlFront {
    cfg: AvlCfg,
    ops: VecDeque<Op>,
    /// The write burst in progress: (next word, beats left).
    wcur: Option<(u32, u32)>,
    pend: VecDeque<Pend>,
    rq: VecDeque<[u8; BEAT]>,
    last: AvlOut,
    /// The ready of the coming cycle (decided one call ago).
    e_cur: bool,
    hold: u32,
    nohold: u8,
    idle_run: u32,
    reads: u64,
}

impl AvlFront {
    pub fn new(cfg: AvlCfg) -> AvlFront {
        AvlFront { cfg, ops: VecDeque::new(), wcur: None, pend: VecDeque::new(), rq: VecDeque::new(), last: AvlOut::default(), e_cur: false, hold: 0, nohold: 0, idle_run: 0, reads: 0 }
    }

    /// One user clock: `i` is what the master drives, `be` the backend. Returns the outputs of the next clock.
    pub fn cycle(&mut self, i: &AvlIn, be: &mut dyn Backend) -> AvlOut {
        let f = self.cfg.fault;
        let lo = self.last;
        if lo.ready && (i.read || i.write) {
            if i.write {
                let (addr, left) = self.wcur.unwrap_or((i.address & ADDR_MASK, burst_of(i.burstcount)));
                let at = if f == AvlFault::AddrRelatch && self.wcur.is_some() { i.address & ADDR_MASK } else { addr };
                self.ops.push_back(Op::W { word: at, data: i.writedata, be: i.byteenable });
                self.wcur = if left <= 1 { None } else { Some(((addr + 1) & ADDR_MASK, left - 1)) };
            } else {
                let (addr, n) = (i.address & ADDR_MASK, burst_of(i.burstcount));
                for k in 0..n {
                    self.ops.push_back(Op::R { word: (addr + k) & ADDR_MASK, last: k + 1 == n });
                }
                self.reads += 1;
            }
        }
        // one beat operation per clock into the backend, in acceptance order
        if let Some(&op) = self.ops.front()
            && be.can_push()
        {
            self.ops.pop_front();
            match op {
                Op::W { word, data, be: en } => {
                    let strb = if f == AvlFault::BeIgnored { ALL_LANES } else { en };
                    if strb != 0 {
                        be.push(BeatOp { write: true, beat: word as u64, data, strb });
                    }
                }
                Op::R { word, last } => {
                    be.push(BeatOp { write: false, beat: word as u64, data: [0; BEAT], strb: 0 });
                    self.pend.push_back(Pend { last, data: None });
                }
            }
        }
        while let Some(d) = be.pop() {
            let p = self.pend.iter_mut().find(|p| p.data.is_none()).expect("read data without a pending beat");
            p.data = Some(d);
        }
        if f == AvlFault::OrdSwap {
            self.ord_swap();
        }
        while self.pend.front().is_some_and(|p| p.data.is_some()) && !self.hold_head() {
            let p = self.pend.pop_front().unwrap();
            let mut d = p.data.unwrap();
            if f == AvlFault::DataFlip {
                d[0] ^= 1;
            }
            self.rq.push_back(d);
            if p.last {
                self.hold = 0;
                self.nohold = self.nohold.saturating_sub(1);
            }
        }

        let mut o = AvlOut { cal: be.cal(), ..AvlOut::default() };
        o.cal_fail = f == AvlFault::CalBoth && o.cal;
        if let Some(d) = self.rq.pop_front() {
            o.readdatavalid = true;
            o.readdata = d;
        }
        if f == AvlFault::ExtraValid {
            if !o.readdatavalid && self.ops.is_empty() && self.pend.is_empty() && self.rq.is_empty() && self.reads > 0 {
                self.idle_run += 1;
            } else {
                self.idle_run = 0;
            }
            if self.idle_run == 3 {
                o.readdatavalid = true;
                o.readdata = [0xa5; BEAT];
            }
        }
        // ready: the value of the coming cycle was decided one call ago; the one decided now is that of the cycle after (= the early ready of the coming cycle)
        let e_next = (be.cal() || f == AvlFault::CalEarly) && self.ops.len() < OPS_LIMIT;
        o.ready = self.e_cur;
        o.early_ready = if f == AvlFault::EarlyLate { o.ready } else { e_next };
        self.e_cur = e_next;
        self.last = o;
        o
    }

    /// OrdSwap: the oldest complete read burst is held back (up to 600 clocks) until a burst of equal length behind it is complete, then the two swap places.
    fn hold_head(&self) -> bool {
        self.cfg.fault == AvlFault::OrdSwap && self.nohold == 0 && self.hold < 600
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
        self.ops.is_empty() && self.pend.is_empty() && self.rq.is_empty() && self.wcur.is_none()
    }
}
