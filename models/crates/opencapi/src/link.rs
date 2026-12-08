// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A host DL and a device DLX back to back through a wire with fault injection, the checker watching both transmitters. Beats are delivered when they have fully
//! arrived (start + duration); the two transmitters tick independently (a short idle flit lasts a quarter slot).

use crate::chk::{ChkCfg, Checker};
use crate::ep::{Cfg, Ep, Fault, TlFrame};
use crate::flit::*;
use crate::train::Beat;
use periph::Ps;
use std::collections::VecDeque;

pub struct Link {
    pub ep: [Ep; 2],
    pub chk: Checker,
    next: [Ps; 2],
    inbox: [VecDeque<(Ps, Ps, Beat)>; 2],
    flits: [u64; 2],
    /// indices (counting the Flit beats of that direction from 0) of the flits corrupted on the wire
    pub hit_flits: [Vec<u64>; 2],
    /// every flit of the direction starting at or after this time is corrupted (a dead wire)
    pub dead_after: [Option<Ps>; 2],
    /// ... until this time (a dead wire that comes back)
    pub dead_until: [Ps; 2],
    /// every beat: (direction, start time, beat, corrupted)
    pub log: Vec<(usize, Ps, Beat, bool)>,
    pub keep_log: bool,
    pub t: Ps,
}

impl Link {
    pub fn new(cat: Cat) -> Link {
        let mut h = Cfg::new(cat, true);
        let mut d = Cfg::new(cat, false);
        h.knob_delay = 40 * SLOT_PS;
        d.knob_delay = 40 * SLOT_PS;
        Link::with(h, d, ChkCfg::new(cat))
    }

    pub fn with(host: Cfg, dev: Cfg, mut chk: ChkCfg) -> Link {
        chk.buf_depth = host.buf_depth;
        chk.short_idle = host.short_idle;
        chk.t_a = host.t_a;
        chk.t_b = host.t_b;
        chk.fp_timeout = host.fp_timeout;
        let mut l = Link {
            ep: [Ep::new(host), Ep::new(dev)],
            chk: Checker::new(chk),
            next: [0, 0],
            inbox: [VecDeque::new(), VecDeque::new()],
            flits: [0; 2],
            hit_flits: [vec![], vec![]],
            dead_after: [None, None],
            dead_until: [Ps::MAX; 2],
            log: vec![],
            keep_log: false,
            t: 0,
        };
        l.ep[0].enable();
        l.ep[1].enable();
        l
    }

    pub fn knob(&mut self, side: usize, f: Fault, after: Ps) {
        self.ep[side].knob = f;
        self.ep[side].after = after;
    }

    pub fn trained(&self) -> bool {
        self.ep[0].is_run() && self.ep[1].is_run()
    }

    /// Advance the transmitter with the earlier next tick by one beat.
    pub fn step(&mut self) {
        let d = if self.next[1] < self.next[0] { 1 } else { 0 };
        let t = self.next[d];
        while let Some(&(arr, st, _)) = self.inbox[d].front() {
            if arr > t {
                break;
            }
            let (_, _, b) = self.inbox[d].pop_front().unwrap();
            self.ep[d].rx(st, &b);
        }
        let (beat, dur) = self.ep[d].tx(t);
        let mut hit = false;
        let mut wire = beat;
        if let Beat::Flit(f) = &beat {
            let idx = self.flits[d];
            self.flits[d] += 1;
            hit = self.hit_flits[d].contains(&idx) || self.dead_after[d].is_some_and(|a| t >= a && t < self.dead_until[d]);
            if hit {
                let mut g = *f;
                g.b[3] ^= 0x20;
                wire = Beat::Flit(g);
            }
        }
        self.chk.beat(d, t, &beat, hit);
        if self.keep_log {
            self.log.push((d, t, beat, hit));
        }
        self.inbox[1 - d].push_back((t + dur, t, wire));
        self.next[d] = t + dur;
        self.t = t;
    }

    pub fn run_until(&mut self, t_end: Ps) {
        while self.next[0].min(self.next[1]) < t_end {
            self.step();
        }
    }

    /// Run until both ends are in the run state (or the time is up); returns the time.
    pub fn train(&mut self, limit: Ps) -> Ps {
        while !self.trained() && self.next[0].min(self.next[1]) < limit {
            self.step();
        }
        self.t
    }

    pub fn submit(&mut self, side: usize, f: TlFrame) {
        self.ep[side].submit(f);
    }

    pub fn poll(&mut self, side: usize) -> Option<TlFrame> {
        self.ep[side].poll()
    }

    pub fn now(&self) -> Ps {
        self.next[0].min(self.next[1])
    }
}

/// A frame with recognizable content: `n` data flits, TL content derived from `seed`.
pub fn test_frame(seed: u8, n: usize) -> TlFrame {
    let mut ctl = vec![0u8; 56];
    for (i, b) in ctl.iter_mut().enumerate() {
        *b = seed.wrapping_mul(31).wrapping_add(i as u8);
    }
    let data = (0..n).map(|k| core::array::from_fn(|i| seed.wrapping_add(k as u8 * 17).wrapping_add(i as u8))).collect();
    TlFrame { tmpl: seed & 0x3F, ctl, bad: 0, data }
}
