// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Random but DRAM-legal DFI traffic for the differential tests.

use crate::dfi::{Cmd, Data};
use crate::params::DramParams;
use crate::tb::{Op, Script};

/// A tiny deterministic generator (xorshift64*).
pub struct Rng(pub u64);

impl Rng {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Rounds that open one or two banks (different bank groups, so bursts can go back to back at tCCD_S), issue a few reads and
/// writes (random byte masks) at the earliest legal clocks plus random slack, precharge, and refresh now and then. `lanes` byte
/// lanes carry data. Returns the clock after the last operation settles.
pub fn random_traffic(s: &mut Script, p: &DramParams, lanes: usize, start: u64, seed: u64, rounds: usize) -> u64 {
    let mut rng = Rng(seed | 1);
    let mut t = start;
    let (wl, rl) = (p.wl() as u64, p.rl() as u64);
    for round in 0..rounds {
        let two = rng.below(2) == 0 && p.bank_groups > 1;
        let bg0 = rng.below(p.bank_groups as u64) as u8;
        let bg1 = (bg0 + 1) % p.bank_groups as u8;
        let ba = rng.below(4) as u8;
        let banks: Vec<(u8, u8)> = if two { vec![(bg0, ba), (bg1, ba)] } else { vec![(bg0, ba)] };
        let mut acts = Vec::new();
        for &(bg, ba) in &banks {
            let row = rng.below(1 << p.row_bits.min(6)) as u32;
            s.ops.insert(t, Op::Cmd(Cmd::act(bg, ba, row)));
            acts.push(t);
            t += p.trrd_l as u64 + 1 + rng.below(3);
        }
        let mut cas = acts.iter().map(|a| a + p.trcd as u64 + 1).max().unwrap().max(t);
        let mut last: Option<(bool, u8, u64)> = None;
        let mut last_wr = 0u64;
        let mut last_rd = 0u64;
        let ncas = 2 + rng.below(6);
        for _ in 0..ncas {
            let (bg, ba) = banks[rng.below(banks.len() as u64) as usize];
            let is_wr = rng.below(2) == 0;
            let col = (rng.below(1 << (p.col_bits - 3)) as u32) << 3;
            let mut e = cas;
            if let Some((lw, lbg, lc)) = last {
                let same = lbg == bg;
                let gap = match (lw, is_wr) {
                    (false, false) | (true, true) => {
                        if same {
                            p.tccd_l as u64
                        } else {
                            p.tccd_s as u64
                        }
                    }
                    (true, false) => wl + 4 + if same { p.twtr_l as u64 } else { p.twtr_s as u64 } + 2,
                    (false, true) => (rl + 4 + 3).saturating_sub(wl),
                };
                e = e.max(lc + gap);
            }
            e += rng.below(3);
            if is_wr {
                let data: Vec<(Data, u32)> = (0..4)
                    .map(|_| {
                        let mut d = Data::default();
                        let mut m = 0u32;
                        for b in 0..2 {
                            for l in 0..lanes {
                                d.v[Data::idx(b, l)] = rng.next() as u8;
                                if rng.below(8) == 0 {
                                    m |= 1 << Data::idx(b, l);
                                }
                            }
                        }
                        (d, m)
                    })
                    .collect();
                s.ops.insert(e, Op::Wr(Cmd::wr(bg, ba, col, false), data));
                last_wr = e;
            } else {
                s.ops.insert(e, Op::Rd(Cmd::rd(bg, ba, col, false)));
                last_rd = e;
            }
            last = Some((is_wr, bg, e));
            cas = e + 1;
        }
        let mut pre = *acts.iter().max().unwrap() + p.tras as u64 + 1;
        if last_wr > 0 {
            pre = pre.max(last_wr + wl + 4 + p.wr as u64 + 2);
        }
        if last_rd > 0 {
            pre = pre.max(last_rd + p.rtp as u64 + 2);
        }
        pre = pre.max(cas + 1);
        for &(bg, ba) in &banks {
            s.ops.insert(pre, Op::Cmd(Cmd::pre(bg, ba)));
            pre += 1;
        }
        t = pre + p.trp as u64 + 2;
        if round % 5 == 4 {
            s.ops.insert(t, Op::Cmd(Cmd::refresh()));
            t += p.trfc as u64 + 2;
        }
        t += rng.below(4);
    }
    t + wl + rl + 64
}
