// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TileLink uncached Slave (TL-UL, TL-UH): a byte memory serving Get, PutFullData, PutPartialData, ArithmeticData, LogicalData and
//! Intent, with request assembly of bursts, response latency spread, out-of-order responses, gaps inside response bursts, random
//! `a_ready` backpressure and `denied` / `corrupt` windows.
//!
//! Registered outputs: [`Slave::out`] is the drive of the current cycle. A request is executed when its last beat is accepted (a Get or
//! Intent at its only beat), so the effect is complete before its response is offered (TL 5.5).

use amba::mem::Memory;
use amba::types::Rng;

use crate::master::{Win, atomic, in_win, lane_addr};
use crate::types::*;

#[derive(Clone, Debug)]
pub struct SlaveCfg {
    pub cfg: TlCfg,
    pub seed: u64,
    /// percent of cycles with `a_ready` HIGH
    pub a_ready_pct: u32,
    /// response latency in cycles after execution, uniform in `lo..=hi`
    pub lat: (u32, u32),
    /// answer ready responses in any order
    pub reorder: bool,
    /// percent: `d_valid` is held LOW in a cycle where a response beat is ready
    pub gap_pct: u32,
    pub denied: Vec<Win>,
    pub corrupt: Vec<Win>,
    /// requests accepted and not yet answered (`a_ready` drops when full)
    pub max_pending: usize,
}

impl SlaveCfg {
    pub fn new(cfg: TlCfg) -> Self {
        SlaveCfg { cfg, seed: 1, a_ready_pct: 75, lat: (1, 6), reorder: true, gap_pct: 20, denied: Vec::new(), corrupt: Vec::new(), max_pending: 8 }
    }
}

struct Asm {
    first: Beat,
    beats: Vec<(Vec<u8>, u128)>,
}

struct Resp {
    ready_at: u64,
    beats: Vec<Beat>,
    next: usize,
}

pub struct Slave {
    pub out: SOut,
    pub cfg: SlaveCfg,
    pub mem: Memory,
    rng: Rng,
    cycle: u64,
    asm: Option<Asm>,
    resp: Vec<Resp>,
    /// index of the response burst in progress
    cur: Option<usize>,
    pub accepted: u64,
    pub answered: u64,
}

impl Slave {
    pub fn new(cfg: SlaveCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Slave { out: SOut::default(), cfg, mem: Memory::new(), rng, cycle: 0, asm: None, resp: Vec::new(), cur: None, accepted: 0, answered: 0 }
    }

    pub fn idle(&self) -> bool {
        self.asm.is_none() && self.resp.is_empty()
    }

    fn lat(&mut self) -> u64 {
        let (lo, hi) = self.cfg.lat;
        self.rng.range(u64::from(lo), u64::from(hi.max(lo)))
    }

    /// Execute a complete request and queue its response.
    fn execute(&mut self, first: &Beat, beats: &[(Vec<u8>, u128)]) {
        let c = self.cfg.cfg.clone();
        let (addr, size) = (first.address, first.size);
        let w = c.data_bytes;
        let denied = in_win(&self.cfg.denied, addr);
        let corrupt = in_win(&self.cfg.corrupt, addr);
        let nresp = c.beats(size, matches!(first.opcode, A_GET | A_ARITH | A_LOGIC));
        let mk = |op: u8| Beat { opcode: op, size, source: first.source, denied, ..Default::default() };
        let mut out = Vec::new();
        match first.opcode {
            A_PUT_FULL | A_PUT_PARTIAL => {
                if !denied {
                    for (i, (d, m)) in beats.iter().enumerate() {
                        for l in 0..w {
                            if m >> l & 1 != 0 {
                                self.mem.write_byte(lane_addr(&c, addr, size, i as u32, l), d[l]);
                            }
                        }
                    }
                }
                out.push(mk(D_ACCESS_ACK));
            }
            A_GET => {
                for i in 0..nresp {
                    let d: Vec<u8> = (0..w).map(|l| if denied { self.rng.next_u64() as u8 } else { self.mem.read_byte(lane_addr(&c, addr, size, i, l)) }).collect();
                    out.push(Beat { data: d, corrupt: corrupt || denied, ..mk(D_ACCESS_ACK_DATA) });
                }
            }
            A_ARITH | A_LOGIC => {
                let lane0 = (addr & (w as u64 - 1)) as usize;
                let n = 1usize << size;
                let old: Vec<u8> = (0..n).map(|k| self.mem.read_byte(lane_addr(&c, addr, size, 0, lane0 + k))).collect();
                if !denied {
                    let new = atomic(first.opcode == A_ARITH, first.param, size, &old, &beats[0].0[lane0..lane0 + n]);
                    for (k, b) in new.iter().enumerate() {
                        self.mem.write_byte(lane_addr(&c, addr, size, 0, lane0 + k), *b);
                    }
                }
                let mut d = vec![0u8; w];
                d[lane0..lane0 + n].copy_from_slice(&old);
                out.push(Beat { data: d, corrupt: corrupt || denied, ..mk(D_ACCESS_ACK_DATA) });
            }
            _ => out.push(mk(D_HINT_ACK)),
        }
        let ready_at = self.cycle + self.lat();
        self.resp.push(Resp { ready_at, beats: out, next: 0 });
        self.accepted += 1;
    }

    pub fn clock(&mut self, rst: bool, m: &MOut) {
        if rst {
            self.out = SOut::default();
            self.asm = None;
            self.resp.clear();
            self.cur = None;
            return;
        }
        self.cycle += 1;
        let c = self.cfg.cfg.clone();
        // channel A beat accepted at this edge
        if m.a.valid && self.out.a_ready {
            let b = m.a.beat.clone();
            match self.asm.take() {
                None => {
                    if has_data(Chan::A, b.opcode) && c.beats(b.size, true) > 1 {
                        self.asm = Some(Asm { beats: vec![(b.data.clone(), b.mask)], first: b });
                    } else {
                        let beats = vec![(b.data.clone(), b.mask)];
                        self.execute(&b, &beats);
                    }
                }
                Some(mut a) => {
                    a.beats.push((b.data.clone(), b.mask));
                    if a.beats.len() as u32 == c.beats(a.first.size, true) {
                        let (f, bs) = (a.first.clone(), a.beats.clone());
                        self.execute(&f, &bs);
                    } else {
                        self.asm = Some(a);
                    }
                }
            }
        }
        // channel D beat accepted at this edge
        if self.out.d.valid && m.d_ready
            && let Some(i) = self.cur
        {
            let r = &mut self.resp[i];
            r.next += 1;
            if r.next == r.beats.len() {
                self.resp.remove(i);
                self.cur = None;
                self.answered += 1;
            }
        }
        // next D drive
        if self.cur.is_none() {
            let ready: Vec<usize> = (0..self.resp.len()).filter(|&i| self.resp[i].ready_at <= self.cycle).collect();
            if !ready.is_empty() {
                self.cur = Some(if self.cfg.reorder { ready[self.rng.below(ready.len() as u64) as usize] } else { ready[0] }).filter(|&i| self.cfg.reorder || i == 0);
            }
        }
        match self.cur {
            Some(i) if !(self.out.d.valid && !m.d_ready) && self.rng.pct(100 - self.cfg.gap_pct) => {
                let r = &self.resp[i];
                self.out.d = Out { valid: true, beat: r.beats[r.next].clone() };
            }
            Some(_) if self.out.d.valid && !m.d_ready => {}
            _ => self.out.d.valid = false,
        }
        self.out.a_ready = self.resp.len() < self.cfg.max_pending && self.rng.pct(self.cfg.a_ready_pct);
        self.out.c_ready = true;
        self.out.e_ready = true;
    }
}
