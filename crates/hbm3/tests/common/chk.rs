// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Helpers of the CHK-HBM3 tests (negative one lattice step inside the limit, positive at the limit).
// Shared by several test crates: each uses a different subset of the helpers.
#![allow(dead_code)]

use super::*;

pub fn rdy() -> Bench {
    Bench::new(cfg_default()).ready()
}

pub fn rdy_with(f: impl FnOnce(&mut Config)) -> Bench {
    let mut c = cfg_default();
    f(&mut c);
    Bench::new(c).ready()
}

pub fn lim(b: &Bench, r: Rule) -> u64 {
    b.ch.limit_hc(r).unwrap_or_else(|| panic!("no limit for {}", r.name()))
}

/// A gap of the right parity next to the limit: bad = the largest value below `limit`, otherwise the smallest value >= `limit`.
/// `par` = required parity of the gap (0 or 1), 2 = any.
pub fn pick(limit: u64, bad: bool, par: u64) -> u64 {
    let ok = |g: u64| par == 2 || g % 2 == par;
    if bad {
        let g = limit - 1;
        if ok(g) { g } else { g - 1 }
    } else if ok(limit) {
        limit
    } else {
        limit + 1
    }
}

/// Run the scheduled program until `h` half cycles and settle every pending event.
pub fn fin(b: &mut Bench, h: u64) {
    b.run_to(h);
    b.flush();
    b.run_to(h + 40);
    b.flush();
}

pub fn rd_full(b: &mut Bench, h: u64, k: BankAddr, col: u8, ap: bool) {
    b.rd(h, k, col, ap);
    b.read_strobe(k.pc as usize, h, 0, false);
}

pub fn wr_full(b: &mut Bench, h: u64, k: BankAddr, col: u8, ap: bool) {
    b.wr(h, k, col, ap);
    let w = WData::pattern(h as u32);
    b.write_data(k.pc as usize, h, &w);
}

/// Power-down / self-refresh hold: R[3:0] pattern for tCPDED, then R0 LOW, until `e`, where R0 goes HIGH.
pub fn pd_hold(b: &mut Bench, p: u64, e: u64) {
    for hc in p + 2..e {
        b.row_beat(hc, if hc - p < 24 { 0b1010 } else { 0b1110 });
    }
    b.row_beat(e, 0b1111);
}

/// Verdict of one case: `bad` runs must report `rule`; at-limit runs must not report it and may only report `companions`.
pub fn verdict(rule: Rule, companions: &[Rule], bad: bool, b: &Bench) {
    let all = || b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    if bad {
        assert!(b.has(rule), "{} not reported; got {:#?}", rule.name(), all());
    } else {
        assert!(!b.has(rule), "{} reported at the limit: {:#?}", rule.name(), all());
        for v in &b.viol {
            assert!(companions.contains(&v.rule), "unexpected {} at the limit: {}", v.rule.name(), v);
        }
    }
}
