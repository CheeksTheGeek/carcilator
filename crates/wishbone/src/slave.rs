// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Wishbone Slave model: a word memory with wait states (standard mode) or request latency and `STALL` (pipelined mode), ERR windows,
//! random `RTY`, and acknowledge anticipation for registered-feedback bursts (the acknowledge of the next beat is raised before the
//! Master presents it, B4 PERMISSION 4.15 / 4.40).
//!
//! Registered outputs only: [`Slave::sig`] is the drive of the current cycle (so the shortest response is one cycle after the request).
//! A write takes effect when its acknowledge is driven (pipelined) or seen (standard) and an ERR / RTY changes nothing.

use std::collections::VecDeque;

use amba::mem::Memory;
use amba::types::Rng;

use crate::master::{ErrWin, in_win};
use crate::types::*;

#[derive(Clone, Debug)]
pub struct SlaveCfg {
    pub cfg: WbCfg,
    pub seed: u64,
    /// wait states per beat (standard) / request latency (pipelined), uniform in `lo..=hi`
    pub waits: (u32, u32),
    /// pipelined: requests the Slave holds before it raises `STALL`
    pub depth: usize,
    /// pipelined: percent of cycles with `STALL` HIGH regardless of room
    pub stall_pct: u32,
    /// standard mode with CTI: anticipate the next beat of a burst (no wait state between beats)
    pub anticipate: bool,
    /// percent: an anticipated acknowledge is replaced by a normal (waited) response
    pub antic_skip_pct: u32,
    pub err: Vec<ErrWin>,
    /// percent of beats answered with `RTY` (when the interface has it)
    pub rty_pct: u32,
}

impl SlaveCfg {
    pub fn new(cfg: WbCfg) -> Self {
        SlaveCfg { cfg, seed: 1, waits: (0, 2), depth: 4, stall_pct: 20, anticipate: true, antic_skip_pct: 20, err: Vec::new(), rty_pct: 0 }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    beat: WbM,
    wait: u32,
}

pub struct Slave {
    pub sig: WbS,
    pub cfg: SlaveCfg,
    pub mem: Memory,
    rng: Rng,
    /// wait states left for the beat in front (standard)
    cnt: Option<u32>,
    /// anticipated next beat: (adr, direction)
    pred: Option<(u64, bool)>,
    q: VecDeque<Entry>,
}

impl Slave {
    pub fn new(cfg: SlaveCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Slave { sig: WbS::default(), cfg, mem: Memory::new(), rng, cnt: None, pred: None, q: VecDeque::new() }
    }

    pub fn idle(&self) -> bool {
        self.q.is_empty()
    }

    fn read_word(&self, adr: u64) -> u64 {
        let c = &self.cfg.cfg;
        let base = adr * c.data_bytes as u64;
        (0..c.data_bytes).fold(0u64, |v, l| v | u64::from(self.mem.read_byte(base + l as u64)) << (8 * l))
    }

    fn write_word(&mut self, m: &WbM) {
        let c = self.cfg.cfg.clone();
        let base = m.adr * c.data_bytes as u64;
        for l in 0..c.data_bytes {
            if m.sel >> l & 1 != 0 {
                self.mem.write_byte(base + l as u64, (m.dat >> (8 * l)) as u8);
            }
        }
    }

    fn tgd(&mut self) -> u64 {
        let b = self.cfg.cfg.tgd_bits;
        if b == 0 { 0 } else { self.rng.next_u64() & (u64::MAX >> (64 - b.min(64))) }
    }

    /// The response to a beat: ERR in an error window, sometimes RTY, else ACK with the data; executes a write.
    fn respond(&mut self, m: &WbM) -> WbS {
        let c = self.cfg.cfg.clone();
        let tgd = self.tgd();
        if c.err && in_win(&self.cfg.err, m.adr) {
            return WbS { err: true, tgd, ..Default::default() };
        }
        if c.rty && self.cfg.rty_pct > 0 && self.rng.pct(self.cfg.rty_pct) {
            return WbS { rty: true, tgd, ..Default::default() };
        }
        let mut s = WbS { ack: true, tgd, ..Default::default() };
        if m.we {
            if c.pipelined {
                self.write_word(m);
            }
        } else {
            s.dat = self.read_word(m.adr);
        }
        s
    }

    pub fn clock(&mut self, rst: bool, m: &WbM) {
        if rst {
            self.sig = WbS::default();
            self.cnt = None;
            self.pred = None;
            self.q.clear();
            return;
        }
        if self.cfg.cfg.pipelined { self.clock_pipelined(m) } else { self.clock_standard(m) }
    }

    fn pick_wait(&mut self) -> u32 {
        let (lo, hi) = self.cfg.waits;
        self.rng.range(u64::from(lo), u64::from(hi.max(lo))) as u32
    }

    fn clock_standard(&mut self, m: &WbM) {
        let c = self.cfg.cfg.clone();
        let own = self.sig.clone();
        let req = m.cyc && m.stb;
        let term = req && own.term();
        if !m.cyc {
            self.sig = WbS::default();
            self.cnt = None;
            self.pred = None;
            return;
        }
        if term {
            if m.we && own.ack {
                self.write_word(m);
            }
            self.cnt = None;
            self.pred = None;
            if c.cti && self.cfg.anticipate && own.ack && matches!(m.cti, CTI_CONST | CTI_INC) {
                let next = if m.cti == CTI_CONST { m.adr } else { next_adr(m.adr, m.bte) };
                self.pred = Some((next, m.we));
            }
            if let Some((adr, we)) = self.pred
                && !in_win(&self.cfg.err, adr)
                && !self.rng.pct(self.cfg.antic_skip_pct)
            {
                let mut s = WbS { ack: true, tgd: self.tgd(), ..Default::default() };
                if !we {
                    s.dat = self.read_word(adr);
                }
                self.sig = s;
                return;
            }
            self.pred = None;
            self.sig = WbS::default();
            return;
        }
        if own.ack && !req && self.pred.is_some() {
            return; // the anticipated acknowledge stays up until the Master presents the beat
        }
        if req {
            let n = match self.cnt {
                Some(n) => n,
                None => self.pick_wait(),
            };
            if n == 0 {
                self.cnt = Some(0);
                let mut s = self.respond_standard(m);
                s.tgd = self.tgd();
                self.sig = s;
            } else {
                self.cnt = Some(n - 1);
                self.sig = WbS::default();
            }
            return;
        }
        // CYC with no STB and no anticipation: nothing to say
        self.sig = WbS::default();
    }

    /// Standard mode: the write takes effect when the acknowledge is seen, so only the response is chosen here.
    fn respond_standard(&mut self, m: &WbM) -> WbS {
        let mut mm = m.clone();
        mm.we = true; // keep `respond` from touching memory twice; reads are served below
        let mut s = self.respond(&mm);
        if s.ack && !m.we {
            s.dat = self.read_word(m.adr);
        }
        s
    }

    fn clock_pipelined(&mut self, m: &WbM) {
        let own = self.sig.clone();
        if !m.cyc {
            self.q.clear();
            self.sig = WbS { stall: self.rng.pct(self.cfg.stall_pct), ..Default::default() };
            return;
        }
        if own.err || own.rty {
            self.q.clear(); // the bus cycle ends with the error: a request accepted in the same cycle is cancelled
        } else if m.stb && !own.stall {
            let wait = self.pick_wait();
            self.q.push_back(Entry { beat: m.clone(), wait });
        }
        let mut s = WbS::default();
        if let Some(head) = self.q.front_mut() {
            if head.wait == 0 {
                let e = self.q.pop_front().expect("head");
                s = self.respond(&e.beat);
                if s.err || s.rty {
                    self.q.clear();
                }
            } else {
                head.wait -= 1;
            }
        }
        s.stall = self.q.len() >= self.cfg.depth || self.rng.pct(self.cfg.stall_pct);
        self.sig = s;
    }
}
