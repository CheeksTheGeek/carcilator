// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 V2.0 compliance mode (V2.0 supplement 3.7.5, 3.8.5, 3.8.6, 3.9.3, 3.9.4): a negative per rule (`V2Rule` is matched exhaustively), the
//! generators of the test patterns against independent implementations, exact limits in bit times, the bench against the Rust twin and its
//! defects.

use std::collections::HashMap;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::eusb2::scramble;
use usb::eusb2_v2::*;
use usb::eusb2_v2_bench::V2_TICK_PS;

fn ids(c: &V2Checker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &V2Checker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

/// One burst of test pattern `tp` from bit time `t0`: SYNC, the body (bit `flip` inverted), EOP; returns the time after the EOP.
fn burst(c: &mut V2Checker, t0: u64, tp: u8, flip: Option<u64>) -> u64 {
    let mut t = t0;
    for _ in 0..SYNC_BITS {
        c.bit(t, Phase::Sync);
        t += 1;
    }
    let (_, len) = tp_plan(tp).unwrap();
    let mut g = Gen::new(tp);
    for i in 0..len {
        let b = g.bit() ^ (flip == Some(i));
        c.bit(t, Phase::Body(b));
        t += 1;
    }
    for _ in 0..EOP_BITS {
        c.bit(t, Phase::Eop);
        t += 1;
    }
    c.bit(t, Phase::Idle);
    t
}

fn trigger_run(start: u64) -> V2Checker {
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (5 << 3) | 1 });
    for t in 1..start {
        c.bit(t, Phase::Idle);
    }
    let end = burst(&mut c, start, 5, None);
    c.ev(&V2Ev::OpRead { t: end + 10, val: 0x29 });
    c.finish();
    c
}

fn count_run(read: u8) -> V2Checker {
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 1 });
    c.ev(&V2Ev::RxErrors { t: 10, n: 200 });
    c.ev(&V2Ev::RxErrors { t: 20, n: 100 });
    c.ev(&V2Ev::CountRead { t: 30, val: read });
    c
}

fn scenario(rule: V2Rule) -> (V2Checker, V2Checker) {
    use V2Rule::*;
    match rule {
        TpTrigger => (trigger_run(32), trigger_run(31)),
        ErrorCount => (count_run(255), count_run(44)),
        TpPattern => {
            let mk = |flip: Option<u64>| {
                let mut c = V2Checker::new();
                c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (5 << 3) | 1 });
                burst(&mut c, 40, 5, flip);
                c.finish();
                c
            };
            (mk(None), mk(Some(10)))
        }
        TpGap => {
            let mk = |gap: u64| {
                let mut c = V2Checker::new();
                c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (4 << 3) | 1 });
                let mut t = 40;
                for _ in 0..3 {
                    t = burst(&mut c, t, 4, None) + gap;
                }
                c
            };
            (mk(32), mk(31))
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in V2Rule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in V2Rule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}: {}", r.id(), fmt(&bad));
    }
}

#[test]
fn the_trigger_the_error_count_and_the_lengths_are_exact() {
    // THSXIPDSD: 32 bit times after the write
    assert!(trigger_run(32).violations().is_empty());
    assert_eq!(ids(&trigger_run(31)), vec!["EUSB-50"]);
    // d7 is 1 until the pattern is complete (within 4 bit times of the update), 0 after
    let mk = |t_read: u64, val: u8| {
        let mut c = V2Checker::new();
        c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (5 << 3) | 1 });
        for t in 1..32 {
            c.bit(t, Phase::Idle);
        }
        let end = burst(&mut c, 32, 5, None);
        c.ev(&V2Ev::OpRead { t: t_read.min(end + 100), val });
        c
    };
    let end = 32 + SYNC_BITS + 128_000 + EOP_BITS;
    assert!(mk(end + 5, 0x29 & 0x7F).violations().is_empty());
    assert_eq!(ids(&mk(end + 5, 0xA9)), vec!["EUSB-50"]);
    // saturation and the clear
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 2 });
    c.ev(&V2Ev::RxErrors { t: 1, n: 254 });
    c.ev(&V2Ev::CountRead { t: 2, val: 254 });
    c.ev(&V2Ev::RxErrors { t: 3, n: 1 });
    c.ev(&V2Ev::CountRead { t: 4, val: 255 });
    c.ev(&V2Ev::RxErrors { t: 5, n: 1 });
    c.ev(&V2Ev::CountRead { t: 6, val: 255 });
    c.ev(&V2Ev::CountWrite { t: 7, val: 0 });
    c.ev(&V2Ev::CountRead { t: 8, val: 0 });
    c.ev(&V2Ev::RxErrors { t: 9, n: 7 });
    c.ev(&V2Ev::OpWrite { t: 10, val: 1 });
    c.ev(&V2Ev::CountRead { t: 11, val: 0 });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // Functional Mode (mode 0) does not reset the count; mode 3 is reserved and does not either
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 1 });
    c.ev(&V2Ev::RxErrors { t: 1, n: 9 });
    c.ev(&V2Ev::OpWrite { t: 2, val: 0 });
    c.ev(&V2Ev::CountRead { t: 3, val: 9 });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // a burst of the wrong length, a SYNC of 39 bits, an EOP of 7
    let bad = |sync: u64, eop: u64, body: u64| {
        let mut c = V2Checker::new();
        c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (4 << 3) | 1 });
        let mut t = 40;
        for _ in 0..sync {
            c.bit(t, Phase::Sync);
            t += 1;
        }
        let mut g = Gen::new(4);
        for _ in 0..body {
            c.bit(t, Phase::Body(g.bit()));
            t += 1;
        }
        for _ in 0..eop {
            c.bit(t, Phase::Eop);
            t += 1;
        }
        c.bit(t, Phase::Idle);
        c
    };
    assert!(bad(40, 8, 8).violations().is_empty());
    assert_eq!(ids(&bad(39, 8, 8)), vec!["EUSB-52"]);
    assert_eq!(ids(&bad(40, 7, 8)), vec!["EUSB-52"]);
    assert_eq!(ids(&bad(40, 8, 9)), vec!["EUSB-52"]);
}

#[test]
fn the_register_update_latency_is_four_bit_times_exactly() {
    let mk = |t_read: u64, val: u8, done: bool| {
        let mut c = V2Checker::new();
        c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (5 << 3) | 1 });
        let end = if done { burst(&mut c, 32, 5, None) } else { 0 };
        c.ev(&V2Ev::OpRead { t: if done { end + t_read } else { t_read }, val });
        c
    };
    // before the pattern: d7 = 0 is wrong after 4 bit times, fine at 4
    assert!(mk(4, 0x29, false).violations().is_empty());
    assert_eq!(ids(&mk(5, 0x29, false)), vec!["EUSB-50"]);
    // after the pattern: d7 = 1 is wrong after 4 bit times, fine at 4
    assert!(mk(4, 0xA9, true).violations().is_empty());
    assert_eq!(ids(&mk(5, 0xA9, true)), vec!["EUSB-50"]);
}

#[test]
fn a_pattern_without_a_row_has_no_body_length() {
    // TP(6) has no table row: a body of one bit is not a body of the length 0 of "no row"
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (6 << 3) | 1 });
    for t in 1..32 {
        c.bit(t, Phase::Idle);
    }
    let mut t = 32;
    for _ in 0..SYNC_BITS {
        c.bit(t, Phase::Sync);
        t += 1;
    }
    c.bit(t, Phase::Body(true));
    t += 1;
    for _ in 0..EOP_BITS {
        c.bit(t, Phase::Eop);
        t += 1;
    }
    c.bit(t, Phase::Idle);
    assert!(fmt(&c).contains("burst of 1 body bits, TP(6) has 0"), "{}", fmt(&c));
}

#[test]
fn a_pattern_has_the_number_of_bursts_of_its_table_row() {
    // TP(5) is one burst: two are one too many
    let mut c = V2Checker::new();
    c.ev(&V2Ev::OpWrite { t: 0, val: 0x80 | (5 << 3) | 1 });
    let t = burst(&mut c, 40, 5, None);
    burst(&mut c, t + 40, 5, None);
    c.finish();
    assert_eq!(ids(&c), vec!["EUSB-52"], "{}", fmt(&c));
}

#[test]
fn the_generators_match_independent_implementations() {
    // PRBS16: G(X) = X16 + X5 + X4 + X3 + 1, seed FFFF, input zero: the scrambler of the supplement applied to zeros (the eUSB2 code of HSx),
    // with a stuffed zero after six ones
    let z = scramble(&vec![0u8; 2_000]);
    let mut want: Vec<bool> = Vec::new();
    let mut ones = 0;
    'o: for b in z {
        for q in 0..8 {
            let bit = (b >> q) & 1 == 1;
            want.push(bit);
            if bit {
                ones += 1;
                if ones == 6 {
                    want.push(false);
                    ones = 0;
                }
            } else {
                ones = 0;
            }
            if want.len() > 3_000 {
                break 'o;
            }
        }
    }
    let mut g = Gen::new(1);
    for (i, w) in want.iter().take(3_000).enumerate() {
        assert_eq!(g.bit(), *w, "PRBS16 bit {i}");
    }
    // TP(5): 64 zeros, 64 ones; TP(0): 0 1 0 1
    let mut g = Gen::new(5);
    for i in 0..1_000u64 {
        assert_eq!(g.bit(), (i % 128) >= 64, "TP(5) bit {i}");
    }
    let mut g = Gen::new(0);
    for i in 0..100u64 {
        assert_eq!(g.bit(), i % 2 == 1);
    }
    // PRBS7 has the period of a maximal 7 bit sequence: 127
    let mut g = Gen::new(3);
    let seq: Vec<bool> = (0..254).map(|_| g.bit()).collect();
    assert_eq!(seq[..127], seq[127..], "PRBS7 period");
    assert!(seq[..127].iter().filter(|b| **b).count() == 64);
    // every table row
    assert_eq!(tp_plan(0), Some((1, 3_000_000)));
    assert_eq!(tp_plan(2), Some((1_000, 8_192)));
    assert_eq!(tp_plan(3), Some((10_000, 1_000)));
    assert_eq!(tp_plan(4), Some((100_000, 8)));
    assert_eq!(tp_plan(5), Some((1, 128_000)));
    assert_eq!(tp_plan(6), None);
}

// ------------------------------------------------------------------------------------------------------------------------------
// the bench against the twin
// ------------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect());
    let mut b: Box<dyn TickBench + Send> = make(13, V2_TICK_PS, &a).unwrap();
    let mut dev = twin(13, V2_TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, V2_TICK_PS, 13_000_000);
    if std::env::var_os("V2_DEBUG").is_some() {
        for x in v.iter().take(10) {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn every_test_pattern_against_the_twin_is_clean() {
    for tp in 0..=5 {
        let (ids, out) = bench_run(&format!("+V2_TP={tp}"));
        assert!(ids.is_empty(), "TP({tp}): {ids:?} {out:?}");
        out.unwrap_or_else(|e| panic!("TP({tp}): {e}"));
    }
}

#[test]
fn the_device_faults_are_caught_by_their_rule() {
    for (f, tp, want) in [(1, 5, "EUSB-50"), (2, 5, "EUSB-50"), (3, 5, "EUSB-51"), (4, 5, "EUSB-51"), (5, 5, "EUSB-52"), (6, 2, "EUSB-53"), (7, 5, "EUSB-50")] {
        let (ids, out) = bench_run(&format!("+V2_TP={tp} +FAULT={f}"));
        assert_eq!(ids, vec![want], "fault {f}: {out:?}");
    }
}
