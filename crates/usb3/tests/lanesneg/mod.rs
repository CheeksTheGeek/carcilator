// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Negatives of the dual-lane rules `U3-W1`..`U3-W4` on the lane layer (`usb3::lanes`): a healthy x2 stream and the one defect of each rule.

use usb3::lanes::*;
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
        _ => unreachable!(),
    }
    chk.rule_set()
}
