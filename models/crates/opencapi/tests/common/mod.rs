// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test benches: a hand-built flit stream feeder (`H`) and a feeder for edited logs of a real training (`feed`).
#![allow(dead_code)]

use opencapi::chk::{ChkCfg, Checker};
use opencapi::flit::*;
use opencapi::link::Link;
use opencapi::rules::Rule;
use opencapi::train::Beat;
use periph::Ps;

pub const FAR: Ps = 1_000_000_000_000_000;

/// Hand-built streams for the two directions, the checker assumed to be trained.
pub struct H {
    pub c: Checker,
    pub cat: Cat,
    pub t: [Ps; 2],
    pub acc: [Vec<Flit>; 2],
}

pub fn cfg_loose(cat: Cat) -> ChkCfg {
    let mut c = ChkCfg::new(cat);
    c.ack_window = FAR;
    c.fp_timeout = FAR;
    c.nack_window = FAR;
    c.replay_window = FAR;
    c
}

/// A data flit that cannot be mistaken for a DL flit (run length nibble x'C' is reserved and its CRC would not hold anyway).
pub fn data_flit(seed: u8) -> Flit {
    let mut f = Flit::zero(FLIT);
    for (i, b) in f.b.iter_mut().enumerate() {
        *b = seed.wrapping_mul(13).wrapping_add((i as u8).wrapping_mul(7));
    }
    f.b[56] = 0xCC;
    f
}

pub fn tl_bytes(seed: u8) -> [u8; 56] {
    core::array::from_fn(|i| seed.wrapping_mul(29).wrapping_add(i as u8))
}

impl H {
    pub fn new(cat: Cat) -> H {
        H::with(cfg_loose(cat))
    }

    pub fn with(cfg: ChkCfg) -> H {
        let cat = cfg.cat;
        let mut c = Checker::new(cfg);
        c.assume_trained(0);
        H { c, cat, t: [10_000, 10_000], acc: [vec![], vec![]] }
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.c.rules()
    }

    pub fn only(&self, r: Rule) -> bool {
        self.rules() == vec![r]
    }

    pub fn none(&self) -> bool {
        self.c.violations().is_empty()
    }

    pub fn dump(&self) -> String {
        self.c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
    }

    pub fn first_t(&self, r: Rule) -> Ps {
        self.c.violations().iter().find(|v| v.rule == r).unwrap_or_else(|| panic!("no {r:?}: {}", self.dump())).t
    }

    pub fn at(&mut self, d: usize, t: Ps) {
        self.t[d] = t;
    }

    /// Put a flit as the next beat of direction `d` at its current time (returns the start time).
    pub fn raw(&mut self, d: usize, f: Flit, hit: bool) -> Ps {
        let t = self.t[d];
        self.c.beat(d, t, &Beat::Flit(f), hit);
        self.t[d] += if f.len == 16 { SHORT_PS } else { SLOT_PS };
        t
    }

    pub fn put(&mut self, d: usize, f: Flit) -> Ps {
        self.raw(d, f, false)
    }

    pub fn data(&mut self, d: usize, seed: u8) -> Ps {
        let f = data_flit(seed);
        self.acc[d].push(f);
        self.put(d, f)
    }

    pub fn ctl_flit(&self, d: usize, rl: u8, seed: u8, f: impl FnOnce(&mut Dlc)) -> Flit {
        let mut dl = Dlc { rl, tmpl: seed & 0x3F, ..Default::default() };
        f(&mut dl);
        Flit::ctl(self.cat, &tl_bytes(seed), &dl, &self.acc[d])
    }

    pub fn ctl(&mut self, d: usize, rl: u8, seed: u8, f: impl FnOnce(&mut Dlc)) -> Ps {
        let fl = self.ctl_flit(d, rl, seed, f);
        self.acc[d].clear();
        self.put(d, fl)
    }

    /// A control flit with the CRC inverted in one bit.
    pub fn ctl_bad_crc(&mut self, d: usize, rl: u8, seed: u8) -> Ps {
        let mut fl = self.ctl_flit(d, rl, seed, |_| {});
        fl.b[63] ^= 0x10;
        self.acc[d].clear();
        self.put(d, fl)
    }

    /// A frame: control flit with `rl` data flits (the data are validated by the next control flit).
    pub fn frame(&mut self, d: usize, rl: u8, seed: u8) -> Ps {
        let t = self.ctl(d, rl, seed, |_| {});
        for k in 0..rl {
            self.data(d, seed.wrapping_add(k + 1));
        }
        t
    }

    pub fn idle(&mut self, d: usize, short: bool, f: impl FnOnce(&mut Dlc)) -> Ps {
        let mut dl = Dlc::default();
        f(&mut dl);
        let fl = Flit::idle(self.cat, &dl, short);
        self.put(d, fl)
    }

    /// The acknowledge sequence number a replay flit of `d` must carry when `d` received `count` TL flits.
    pub fn ack_seq(&self, count: u64) -> u64 {
        let m = self.cat.seq_mask();
        if self.cat == Cat::Dl31 { count & m } else { count.wrapping_sub(1) & m }
    }

    pub fn replay(&mut self, d: usize, nack: bool, start: u64, srl: u8, ack: u64) -> Ps {
        let dl = Dlc { nack, srl, ..Default::default() };
        let fl = Flit::replay(self.cat, &dl, start, ack, 0);
        self.put(d, fl)
    }

    /// `n` replay flits (starting sequence number `start`, previous command run length `srl`, receiver count 0).
    pub fn stream(&mut self, d: usize, nack: bool, n: usize, start: u64, srl: u8) {
        let a = self.ack_seq(0);
        for _ in 0..n {
            self.replay(d, nack, start, srl, a);
        }
    }
}

/// Feed an edited log of a real run into a fresh checker.
pub fn feed(cfg: ChkCfg, log: &[(usize, Ps, Beat, bool)]) -> Checker {
    let mut c = Checker::new(cfg);
    for (d, t, b, h) in log {
        c.beat(*d, *t, b, *h);
    }
    c
}

/// A clean training of a link in the given category, with its log.
pub fn trained_log(cat: Cat) -> (Vec<(usize, Ps, Beat, bool)>, ChkCfg) {
    let mut l = Link::new(cat);
    l.keep_log = true;
    l.train(5_000_000);
    let t = l.now();
    l.run_until(t + 40 * SLOT_PS);
    assert!(l.chk.violations().is_empty());
    (l.log.clone(), l.chk.cfg.clone())
}

pub fn rules_of(c: &Checker) -> Vec<Rule> {
    c.rules()
}

pub fn dump(c: &Checker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}
