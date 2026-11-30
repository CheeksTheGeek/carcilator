// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rounding-exact boundaries (3.11.5.8 s6.6: nCK = RU(ps / tCK)). The limits below are written out here from docs/ref/gddr4/timing.toml
//! (defined here, kind `defined`) independently of the model's `Timings`; for every speed bin and for clock periods that do not divide them
//! the legal variant separates the two commands by exactly RU(limit / tCK) clocks (clean) and the bad variant by one clock fewer, which is
//! under the limit in ps by 1 .. tCK ps (exactly that rule is reported). A clock period that divides the limit would hide a floor in place
//! of the ceiling, so the periods include ones that leave a remainder.
mod common;
use common::*;
use gddr4::Rule;

const BINS: [(&str, u32); 4] = [
    ("GDDR4-2000", 1000),
    ("GDDR4-2400", 833),
    ("GDDR4-2800", 714),
    ("GDDR4-3200", 625),
];

/// (rule, limit in ps)
const TRCDRD: u64 = 12_000;
const TRCDWR: u64 = 9_000;
const TRP: u64 = 12_000;
const TRAS: u64 = 28_000;
const TRC: u64 = 42_000;
const TRRD: u64 = 7_000;
const TFAW: u64 = 32_000;
const TRFC: u64 = 70_000;

fn nck(ps: u64, tck: u32) -> u64 {
    // RU(ps / tCK) written as a loop, not as div_ceil, so it is not the model's formula
    let mut n = 0;
    while n * (tck as u64) < ps {
        n += 1;
    }
    n
}

/// The clock periods tried for a bin: its minimum and two periods above it that leave remainders.
fn clocks(tmin: u32) -> [u32; 3] {
    [tmin, tmin + 37, tmin + 211]
}

fn for_all(rule: Rule, ps: u64, f: impl Fn(u32, u64, i64) -> Option<Bench>) {
    let mut cases = 0;
    let mut skipped = 0;
    let mut remainder = 0;
    for (bin, tmin) in BINS {
        for tck in clocks(tmin) {
            let n = nck(ps, tck);
            if !ps.is_multiple_of(tck as u64) {
                remainder += 1;
            }
            let Some(b) = f(tck, n, 0) else {
                skipped += 1;
                continue;
            };
            assert!(
                b.viol.is_empty(),
                "{rule:?} {bin} tCK {tck}: {n} clocks (limit {ps} ps) at the limit: {}",
                b.report()
            );
            let b = f(tck, n, -1).expect("the same case");
            assert!(
                b.only(rule),
                "{rule:?} {bin} tCK {tck}: {} clocks under the {ps} ps limit: {}",
                n - 1,
                if b.viol.is_empty() {
                    "nothing reported".to_string()
                } else {
                    b.report()
                }
            );
            cases += 1;
        }
    }
    assert!(remainder >= 4, "{rule:?}: the clocks must leave remainders");
    assert!(cases >= 8, "{rule:?}: only {cases} cases ({skipped} skipped)");
    println!("{rule:?}: {cases} (bin, tCK) cases ({skipped} not isolatable), {remainder} with a remainder");
}

fn bench(bin: &str, tck: u32) -> (Bench, u64) {
    ready_bin(bin, tck)
}

fn bin_of(tck: u32) -> &'static str {
    // the fastest bin whose minimum period fits
    BINS.iter()
        .rev()
        .find(|(_, m)| tck >= *m)
        .map(|(b, _)| *b)
        .unwrap()
}

#[test]
fn exact_trcdrd() {
    for_all(Rule::tRCDRD, TRCDRD, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        b.act(c, 0, 5);
        b.rd(cy(c + n, d), 0, 8, false);
        b.run_cycles(c + n + 40);
        Some(b)
    });
}

#[test]
fn exact_trcdwr() {
    for_all(Rule::tRCDWR, TRCDWR, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        b.act(c, 0, 5);
        b.write(cy(c + n, d), 0, 8, false, &DATA);
        b.run_cycles(c + n + 20);
        Some(b)
    });
}

#[test]
fn exact_trp() {
    for_all(Rule::tRP, TRP, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        let ras = nck(TRAS, tck);
        // the PRECHARGE late enough that even the bad variant (n - 1 clocks later) is past tRC, so only tRP differs
        let pre_at = ras.max((nck(TRC, tck) + 1).saturating_sub(n));
        b.act(c, 0, 1);
        b.pre(c + pre_at, 0);
        let at = c + pre_at + n;
        b.act(cy(at, d), 0, 2);
        b.run_cycles(at + 6);
        Some(b)
    });
}

#[test]
fn exact_tras() {
    for_all(Rule::tRAS, TRAS, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        b.act(c, 0, 1);
        b.pre(cy(c + n, d), 0);
        b.run_cycles(c + n + 6);
        Some(b)
    });
}

#[test]
fn exact_trc() {
    for_all(Rule::tRC, TRC, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        let ras = nck(TRAS, tck);
        let rp = nck(TRP, tck);
        // the PRECHARGE as late as keeps tRP satisfied for the bad variant (n - 1 clocks), never before tRAS: when that is impossible at
        // this clock tRP and tRC cannot be told apart and the case is skipped
        let pre_at = ras.max(n.saturating_sub(rp + 1));
        if pre_at + rp > n - 1 {
            return None;
        }
        b.act(c, 0, 1);
        b.pre(c + pre_at, 0);
        b.act(cy(c + n, d), 0, 2);
        b.run_cycles(c + n + 6);
        Some(b)
    });
}

#[test]
fn exact_trrd() {
    for_all(Rule::tRRD, TRRD, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        b.act(c, 0, 1);
        b.act(cy(c + n, d), 1, 1);
        b.run_cycles(c + n + 6);
        Some(b)
    });
}

#[test]
fn exact_tfaw() {
    for_all(Rule::tFAW, TFAW, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        let rrd = nck(TRRD, tck);
        for i in 0..4u64 {
            b.act(c + i * rrd, i as u8, 1);
        }
        b.act(cy(c + n, d), 4, 1);
        b.run_cycles(c + n + 6);
        Some(b)
    });
}

#[test]
fn exact_trfc() {
    for_all(Rule::tRFC, TRFC, |tck, n, d| {
        let (mut b, c) = bench(bin_of(tck), tck);
        b.aref(c);
        b.act(cy(c + n, d), 0, 1);
        b.run_cycles(c + n + 6);
        Some(b)
    });
}

#[test]
fn exact_twr() {
    // MR(WR): the programmed write recovery must be >= RU(tWR / tCK) (s4.1.4); the smallest legal code is clean, the code below it is reported
    for (bin, tmin) in BINS {
        for tck in clocks(tmin) {
            let need = nck(10_000, tck) as u32;
            let codes = gddr4::mr::WR_CODES;
            let ok = codes.iter().copied().filter(|w| *w >= need).min().unwrap();
            let lo = codes.iter().copied().filter(|w| *w < need).max();
            let run = |wr: u32| {
                let (mut b, c) = bench(bin, tck);
                let op = gddr4::mr::mr_opcode(b.cl, b.wl, wr, false);
                b.mrs(c, 0, op);
                b.run_cycles(c + 20);
                b
            };
            let b = run(ok);
            assert!(b.viol.is_empty(), "{bin} {tck}: WR {ok}: {}", b.report());
            if let Some(lo) = lo {
                let b = run(lo);
                assert!(b.only(Rule::MR_wr), "{bin} {tck}: WR {lo} < RU(tWR) {need}: {}", b.report());
            }
        }
    }
}
