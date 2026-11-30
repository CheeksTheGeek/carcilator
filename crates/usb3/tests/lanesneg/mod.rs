// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Negatives of the dual-lane rules `U3-W1`..`U3-W4` on the lane layer (`usb3::lanes`): a healthy x2 stream and the one defect of each rule.

use usb3::lanes::*;
use usb3::lanes2::*;
use usb3::sym::*;
use usb3::Rule;

/// Pop `n` lane ticks from `tx` into the lane checker; lane 1 arrives `skew` lane ticks (2000 ps each) after lane 0.
pub fn run(tx: &mut LaneTx, n: usize, skew: usize, chk: &mut LaneCheck) {
    let mut l1: Vec<Sym> = vec![Sym::d(0); skew];
    for i in 0..n {
        let [a, b] = tx.pop();
        chk.sym(0, a, i as u64 * 2000);
        l1.push(b);
    }
    for (j, b) in l1.into_iter().enumerate() {
        chk.sym(1, b, j as u64 * 2000);
    }
}

/// A healthy stream: TS1 sets, a SKP, striped idle.
pub fn healthy(tx: &mut LaneTx) {
    tx.ts(false, 0);
    tx.ts(false, 0);
    tx.skp();
    for _ in 0..12 {
        tx.idle();
    }
}

/// Gen 2x2: pop `n` lane ticks from `tx`; lane 1 arrives `skew` lane ticks (825 ps each) after lane 0.
pub fn run2(tx: &mut LaneTx2, n: usize, skew: usize, chk: &mut LaneCheck2) {
    let mut l1: Vec<Sym> = Vec::new();
    for i in 0..n {
        let [a, b] = tx.pop();
        chk.sym(0, a, i as u64);
        l1.push(b);
    }
    for (j, b) in l1.into_iter().enumerate() {
        chk.sym(1, b, (j + skew) as u64);
    }
}

/// A healthy Gen 2x2 stream: SYNC, TS1 sets, a SKP, striped idle.
pub fn healthy2(tx: &mut LaneTx2) {
    tx.sync();
    tx.ts(false, 0);
    tx.ts(false, 0);
    tx.skp();
    for _ in 0..100 {
        tx.idle();
    }
}

/// The Gen 2x2 forms of `U3-W1..W5`: the same defects on the Gen 2 lane layer (`usb3::lanes2`).
pub fn neg_rule2(rule: Rule) -> Vec<&'static str> {
    let mut chk = LaneCheck2::new();
    let mut tx = LaneTx2::new();
    let mut skew = 0;
    match rule {
        // 8 lane ticks = 6600 ps (7 ticks = 5775 ps are legal, `lanes2::tests`)
        Rule::LaneSkew => skew = 8,
        Rule::OsLanes => tx.skp_lane1 = Some(1),
        Rule::LaneSeed => {
            // lane 1 scrambles with the seed of lane 0; the stream is SYNC and idle only (a training set or a SKP block would also differ between the lanes: rule W2)
            tx.set_seed(1, 0x1dbfbc);
            tx.sync();
            for _ in 0..100 {
                tx.idle();
            }
            run2(&mut tx, 120, 0, &mut chk);
            return chk.rule_set();
        }
        Rule::LaneHeader => tx.hdr_lane1 = Some(2),
        Rule::ConfigLane => {
            chk.lfps(0, 1000);
            chk.lfps(1, 11000);
            return chk.rule_set();
        }
        _ => unreachable!(),
    }
    healthy2(&mut tx);
    run2(&mut tx, 200, skew, &mut chk);
    chk.rule_set()
}

pub fn neg_rule(rule: Rule) -> Vec<&'static str> {
    let mut chk = LaneCheck::new();
    match rule {
        Rule::LaneSkew => {
            // 4 lane ticks = 8000 ps (3 ticks = 6000 ps is legal, `tests/lanes.rs`)
            let mut tx = LaneTx::new();
            healthy(&mut tx);
            run(&mut tx, 60, 4, &mut chk);
        }
        Rule::OsLanes => {
            // a TS1 whose lane 1 copy has one identifier symbol of a TS2
            let mut t = SymTx::default();
            t.ts(false, 0);
            let l0: Vec<(Sym, bool)> = t.drain_raw();
            let mut l1 = l0.clone();
            l1[8].0 = Sym::d(D5_2);
            for (i, ((a, _), (b, _))) in l0.iter().zip(&l1).enumerate() {
                chk.sym(0, *a, i as u64 * 2000);
                chk.sym(1, *b, i as u64 * 2000);
            }
        }
        Rule::LaneSeed => {
            // lane 1 scrambles with the seed of lane 0
            let mut tx = LaneTx::new();
            tx.set_seed(1, 0xffff);
            healthy(&mut tx);
            run(&mut tx, 60, 0, &mut chk);
        }
        Rule::ConfigLane => {
            chk.lfps(0, 1000);
            chk.lfps(1, 11000);
        }
        // the block header rule exists in Gen 2x2 only
        Rule::LaneHeader => return neg_rule2(rule),
        _ => unreachable!(),
    }
    chk.rule_set()
}
