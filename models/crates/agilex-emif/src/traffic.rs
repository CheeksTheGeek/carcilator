// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A legal random script generator for the benches.

use crate::Family;
use crate::bench::{Op, RdSpec, Rng, Strb, WrSpec};

/// A legal random script for `f`: first the region (`beats` 32-byte beats from `base`) is written whole, then random bursts. Writes are sequential (every write is
/// answered before the next op); the reads of one `Rd` op overlap each other. Four AXI IDs are used.
pub fn script(f: Family, seed: u64, ops: usize, base: u64, beats: u64, with_excl: bool) -> Vec<Op> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut v = vec![];
    let mut s = seed as u32 * 1000 + 1;
    let mut a = 0;
    while a < beats {
        let n = (beats - a).min(16);
        v.push(Op::Wr(WrSpec::new((a / 16 % 4) as u32, base + a * 32, (n - 1) as u8, s)));
        s += 1;
        a += n;
    }
    let pick = |r: &mut Rng, n: u64| r.step() % n;
    for _ in 0..ops {
        let k = pick(&mut r, 12);
        let id = pick(&mut r, 4) as u32;
        match k {
            0..=4 => {
                let mut w = WrSpec::new(id, 0, 0, s);
                s += 1;
                w.strb = [Strb::Full, Strb::Hole, Strb::Half][pick(&mut r, 3) as usize];
                let (len, burst) = match pick(&mut r, 6) {
                    0 if f == Family::Agx5 => (pick(&mut r, 8) as u8, 0),
                    1 | 2 => ([1u8, 3, 7, 15][pick(&mut r, 4) as usize], 2),
                    _ => (pick(&mut r, 16) as u8, 1),
                };
                w.len = len;
                w.burst = burst;
                let span = len as u64 + 1;
                let start = pick(&mut r, beats - span);
                w.addr = base + start * 32;
                if burst == 2 {
                    let total = span * 32;
                    let lo = (base + start * 32) / total * total;
                    w.addr = if lo >= base && lo + total <= base + beats * 32 { lo + pick(&mut r, span) * 32 } else { base + pick(&mut r, span) * 32 };
                }
                w.w_skew = pick(&mut r, 5) as i32 - 2;
                v.push(Op::Wr(w));
            }
            5..=9 => {
                let n = 1 + pick(&mut r, 3) as usize;
                let mut rs = vec![];
                for q in 0..n {
                    let mut x = RdSpec::new(if r.step().is_multiple_of(2) { id } else { (id + q as u32) % 4 }, 0, 0);
                    let (len, burst) = match pick(&mut r, 6) {
                        0 if f == Family::Agx5 => (pick(&mut r, 8) as u8, 0),
                        1 | 2 => ([1u8, 3, 7, 15][pick(&mut r, 4) as usize], 2),
                        _ => (pick(&mut r, 16) as u8, 1),
                    };
                    x.len = len;
                    x.burst = burst;
                    let span = len as u64 + 1;
                    let start = pick(&mut r, beats - span);
                    x.addr = base + start * 32;
                    if burst == 2 {
                        let total = span * 32;
                        let lo = (base + start * 32) / total * total;
                        x.addr = if lo >= base && lo + total <= base + beats * 32 { lo + pick(&mut r, span) * 32 } else { base + pick(&mut r, span) * 32 };
                    }
                    if f == Family::Agx5 && burst == 1 && pick(&mut r, 4) == 0 {
                        // a narrow read (8 or 16 byte transfers) at a 32n address
                        x.size = 3 + pick(&mut r, 2) as u8;
                        x.len = (len % 4) * 2 + 1;
                        x.addr = base + pick(&mut r, beats - 4) * 32;
                    }
                    rs.push(x);
                }
                v.push(Op::Rd(rs));
            }
            10 if with_excl && f == Family::Agx7M => {
                let addr = base + pick(&mut r, beats - 4) * 32;
                let mut x = RdSpec::new(id, addr, 1);
                x.lock = 1;
                v.push(Op::Rd(vec![x]));
                if r.step().is_multiple_of(2) {
                    v.push(Op::Wr(WrSpec::new((id + 1) % 4, addr + 32, 0, s)));
                    s += 1;
                }
                let mut w = WrSpec::new(id, addr, 1, s);
                s += 1;
                w.lock = 1;
                v.push(Op::Wr(w));
                v.push(Op::Rd(vec![RdSpec::new(id, addr, 1)]));
            }
            _ => v.push(Op::Idle(pick(&mut r, 6) as u32)),
        }
    }
    let mut a = 0;
    while a < beats {
        let n = (beats - a).min(16);
        v.push(Op::Rd(vec![RdSpec::new(((a / 16) % 4) as u32, base + a * 32, (n - 1) as u8)]));
        a += n;
    }
    v
}
