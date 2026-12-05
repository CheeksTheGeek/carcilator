// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A 20-seed sweep: each seed picks a package, a board (straight / reversed), a clock mode, a start skew between the two modules (up to 3 ms of the scaled timers) and bit errors
//! on the line in both directions; the link must train, move 200 payload flits each way with no data lost and no violation of any rule.

mod common;
use common::*;
use ucie::link::Link;
use ucie::pins::Geometry;
use ucie::seq_table::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn one(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let g = [Geometry::STD16, Geometry::STD8, Geometry::ADV32, Geometry::ADV64][r.below(4) as usize];
    let rev = r.below(2) == 1;
    let cont = r.below(2) == 1;
    let (mut a, mut b) = cfgs(g);
    a.cont = cont;
    b.cont = cont;
    let skew = r.below(3 * MS);
    let mut l = Link::new(a, b, rev);
    l.b.set_start(false);
    l.ada = Some(ucie::d2d::Adapter::new(200));
    l.adb = Some(ucie::d2d::Adapter::new(200));
    let mut chk = ucie::chk::Checker::new(g, MS);
    let mut flips_set = false;
    let mut done = false;
    for _ in 0..3_000_000u64 {
        if l.t == 4 * MS + skew {
            l.b.set_start(true);
        }
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !flips_set && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 20) {
            flips_set = true;
            let t0 = l.t;
            let lane = |r: &mut Rng| r.below(g.n as u64 / 2) as usize;
            l.a_to_b.flips = (0..4).map(|_| (t0 + 50 + r.below(8000), lane(&mut r))).collect();
            l.b_to_a.flips = (0..4).map(|_| (t0 + 50 + r.below(8000), lane(&mut r))).collect();
        }
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            done = true;
            break;
        }
    }
    let (ca, cb) = (l.ada.as_ref().unwrap().cnt.clone(), l.adb.as_ref().unwrap().cnt.clone());
    let ctx = format!("seed {seed}: {g:?} rev {rev} cont {cont} skew {skew} states {:02x}/{:02x}", l.a.st, l.b.st);
    if !done {
        return format!("{ctx}: not done {ca:?} {cb:?}");
    }
    if !chk.v.is_empty() {
        return format!("{ctx}: violations {:?} {:?}", chk.rule_ids(), chk.v.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    }
    if ca.payload_bad + cb.payload_bad != 0 || l.a.cfg.g != g || l.a.st != S_ACTIVE {
        return format!("{ctx}: wrong payload");
    }
    String::new()
}

#[test]
fn twenty_seeds_train_and_move_flits_without_a_violation() {
    let mut bad = Vec::new();
    for seed in 1..=20u64 {
        let r = one(seed);
        if !r.is_empty() {
            bad.push(r);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
