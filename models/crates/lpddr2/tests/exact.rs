// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Exact-clock boundary suite. A limit `nCK = RU(ps / tCK)` can only be told from `RU((ps - 1) / tCK)` on a clock period at which `ps`
//! sits one picosecond above a whole number of clocks (JESD209-2F 12.2.1 allows any tCK(avg) between the bin's minimum and 100 ns).
//! Each row of `RUNS` runs the CHK cases of the rules whose limit is that ps value on such a clock (`TCK_FLOOR` raises the bench's
//! clock of every bin that is faster): the positive scenario sits at exactly RU(ps / tCK) clocks and the negative one clock inside,
//! so a checker limit of RU((ps - 1) / tCK) or one clock more is caught. The clocks are listed here, not searched: a mutated checker
//! cannot pick a clock at which it happens to pass.

mod chk_cases;
mod common;

use lpddr2::Rule::*;
use std::sync::atomic::Ordering;

/// (clock floor in ps, rules whose ps limit is `k x floor + 1`).
const RUNS: &[(u32, &[lpddr2::Rule])] = &[
    // 9999 = 3 x 3333: tRRD 10 ns, tWTR 10 ns
    (3333, &[tRRD, tWTR]),
    // 14999, 17999, 20999, 41999, 49999, 7499: primes / products; the clock is the whole value itself (one clock)
    (14999, &[tWR]),
    (17999, &[tRCD, tRPpb, tRPab]),
    (12857, &[tZQCS]),
    (15873, &[tZQINIT]),
    (20999, &[tRPab]),
    (41999, &[tRAS]),
];

#[test]
fn exact_clock_boundaries() {
    for &(floor, rules) in RUNS {
        set_floor(floor);
        let (n, p, q) = chk_cases::run_rules(rules);
        eprintln!("exact clock {floor} ps: {n} rules, {p} positive + {q} negative scenarios");
    }
    set_floor(0);
}

fn set_floor(v: u32) {
    common::TCK_FLOOR.store(v, Ordering::Relaxed);
}
