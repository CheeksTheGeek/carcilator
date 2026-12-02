// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Gen 2 / Gen 3 lane rules at every count and field value: synthetic streams of one lane built with the codecs (no Port), checked at the limit and one step beyond.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::lane::LaneTx23;
use usb4_ll::line::*;
use usb4_ll::scr23;
use usb4_ll::t::*;

struct Stream {
    tx: LaneTx23,
    lane: u8,
}

impl Stream {
    fn new(g: Gen, lane: u8) -> Stream {
        Stream { tx: LaneTx23::new(g), lane }
    }
    fn slos(&mut self, two: bool, n: usize) -> &mut Self {
        for _ in 0..n {
            self.tx.slos(two);
        }
        self
    }
    fn ts(&mut self, two: bool, n: usize, lbt: u8) -> &mut Self {
        for _ in 0..n {
            self.tx.ts(Ts::new(two, lbt, self.lane));
        }
        self
    }
    fn os(&mut self, o: Os, n: usize) -> &mut Self {
        for _ in 0..n {
            self.tx.os(o);
        }
        self
    }
    fn idle(&mut self, n: usize) -> &mut Self {
        let sym = self.tx.data_bytes();
        for _ in 0..n {
            let b: Vec<u8> = (0..sym).map(|i| IDLE_PACKET[i % 4]).collect();
            self.tx.data_sym(&b);
        }
        self
    }
    fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.tx.data_sym(b);
        self
    }
    fn words(&mut self) -> Vec<Word> {
        self.tx.q.drain(..).collect()
    }
}

fn check(words: &[Word], lane: usize) -> BTreeSet<&'static str> {
    let cfg = CheckCfg { tscale: 1000, a_is_dfp: true, tl_idle_only: true, ..CheckCfg::default() };
    let mut chk = Checker::new(cfg);
    let mut t = 0u64;
    let idle = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    for _ in 0..4 {
        chk.feed(t, &idle, &idle);
        t += TICK_G23_PS;
    }
    for w in words {
        let mut a = idle;
        a.lane[lane] = *w;
        chk.feed(t, &a, &idle);
        t += TICK_G23_PS;
    }
    for _ in 0..4 {
        chk.feed(t, &idle, &idle);
        t += TICK_G23_PS;
    }
    // finish() judges the sideband (LT_Resume of a transmitting lane), which a lane-only stream does not carry
    chk.rule_ids()
}

fn limits(g: Gen) -> (usize, usize) {
    if g == Gen::G2 { (32, 16) } else { (16, 8) }
}

fn clean(g: Gen) -> Vec<Word> {
    let (n1, n2) = limits(g);
    let mut s = Stream::new(g, 0);
    s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).idle(6);
    s.words()
}

#[test]
fn a_clean_stream_is_quiet() {
    for g in [Gen::G2, Gen::G3] {
        let s = check(&clean(g), 0);
        assert!(s.is_empty(), "{g:?}: {s:?}");
    }
}

#[test]
fn t1_two_complete_slos1_before_slos2() {
    for g in [Gen::G2, Gen::G3] {
        for k in 1..=3usize {
            let (n1, n2) = limits(g);
            let mut s = Stream::new(g, 0);
            s.slos(false, k).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).idle(6);
            assert_eq!(check(&s.words(), 0).contains("U4L-T1"), k < 2, "{g:?}: {k} SLOS1");
        }
    }
}

#[test]
fn t2_two_complete_slos2_before_ts1() {
    for g in [Gen::G2, Gen::G3] {
        for k in 1..=3usize {
            let (n1, n2) = limits(g);
            let mut s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, k).ts(false, n1, 0).ts(true, n2, 0).idle(6);
            assert_eq!(check(&s.words(), 0).contains("U4L-T2"), k < 2, "{g:?}: {k} SLOS2");
        }
    }
}

#[test]
fn t3_ts1_count_before_ts2() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        for c in [n1 - 1, n1, n1 + 1] {
            let mut s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, 2).ts(false, c, 0).ts(true, n2, 0).idle(6);
            assert_eq!(check(&s.words(), 0).contains("U4L-T3"), c < n1, "{g:?}: {c} TS1");
        }
    }
}

#[test]
fn t4_ts2_count_before_data() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        for c in [n2 - 1, n2, n2 + 1] {
            let mut s = Stream::new(g, 0);
            // exactly one item follows the TS2 run: the count is judged at the first item after it
            s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, c, 0).idle(1);
            assert_eq!(check(&s.words(), 0).contains("U4L-T4"), c < n2, "{g:?}: {c} TS2");
        }
    }
}

#[test]
fn t5_order_of_the_training_sub_states() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        // Training that starts with SLOS2
        let mut s = Stream::new(g, 0);
        s.slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).idle(6);
        assert!(check(&s.words(), 0).contains("U4L-T5"), "{g:?}: starts with SLOS2");
        // TS2 right after SLOS2
        let mut s = Stream::new(g, 0);
        s.slos(false, 2).slos(true, 2).ts(true, n2, 0).idle(6);
        assert!(check(&s.words(), 0).contains("U4L-T5"), "{g:?}: TS2 after SLOS2");
        // TS1 after TS2 is not a transition of Figure 4-11
        let mut s = Stream::new(g, 0);
        s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, 2, 0).ts(false, n1, 0).ts(true, n2, 0).idle(6);
        assert!(check(&s.words(), 0).contains("U4L-T5"), "{g:?}: TS1 after TS2");
    }
}

#[test]
fn c9_skip_inside_slos() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        for (two, bad) in [(false, true), (true, true)] {
            let mut s = Stream::new(g, 0);
            s.slos(false, 2);
            if two {
                s.slos(true, 1).os(Os::Skip, 1).slos(true, 1);
            } else {
                s.os(Os::Skip, 1).slos(true, 2);
            }
            s.ts(false, n1, 0).ts(true, n2, 0).idle(6);
            assert_eq!(check(&s.words(), 0).contains("U4L-C9"), bad, "{g:?} two {two}");
        }
        // a SKIP between data symbols is fine
        let mut s = Stream::new(g, 0);
        s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).idle(3).os(Os::Skip, 1).idle(3);
        assert!(!check(&s.words(), 0).contains("U4L-C9"), "{g:?}");
    }
}

#[test]
fn c1_sync_bits() {
    for g in [Gen::G2, Gen::G3] {
        // without a Broadcast RT the generation is taken from the first unit of the lane: 1 / 2 or 5 / 10 each read as a legal block of one generation
        let good: Vec<u8> = vec![1, 2, 5, 10];
        for s in 0..16u8 {
            let mut st = Stream::new(g, 0);
            let mut w = clean(g);
            let _ = &mut st;
            // the data Symbol at the end carries the sync bits under test
            let last = w.len() - 1;
            w[last].s = s;
            let r = check(&w, 0);
            assert_eq!(r.contains("U4L-C1"), !good.contains(&s), "{g:?}: sync {s:b}: {r:?}");
        }
    }
}

#[test]
fn c3_ts_fields() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        let build = |ts: Ts, raw_or: u64| {
            let mut s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, 2);
            s.tx.os64((ts.wire().swap_bytes() | raw_or).swap_bytes());
            s.ts(false, n1 - 1, 0).ts(true, n2, 0).idle(6);
            check(&s.words(), 0).contains("U4L-C3")
        };
        let ok = Ts::new(false, 0, 0);
        assert!(!build(ok, 0));
        assert!(build(Ts::new(false, 0, 1), 0), "wrong Lane Number");
        assert!(build(Ts { lbt2: 1, ..ok }, 0), "Lane Bonding Target 2 differs");
        assert!(build(Ts { lbt: 1, ..ok }, 0), "Lane Bonding Target differs");
        for bit in 29..32 {
            assert!(build(ok, 1u64 << bit), "reserved bit {bit}");
        }
        // bits that the receiver does not check
        for bit in [16u64, 20, 25, 32, 40, 47, 59, 63] {
            assert!(!build(ok, 1u64 << bit), "free bit {bit}");
        }
    }
}

#[test]
fn c4_undefined_ordered_set() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        let mut s = Stream::new(g, 0);
        s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0);
        s.tx.os64(0x1234_5678_9ABC_DEF0);
        s.idle(4);
        assert!(check(&s.words(), 0).contains("U4L-C4"), "{g:?}");
    }
}

#[test]
fn c10_de_skew_ordered_sets_on_a_symmetric_link() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        let need = if g == Gen::G3 { 2 } else { 1 };
        for k in 0..=need + 1 {
            let mut s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, 2).ts(false, n1, 1).ts(true, n2, 1).os(Os::Deskew, k.min(need));
            // the lane seed takes over after the number of de-skew Ordered Sets the receiver expects; an extra one is scrambled with it
            s.tx.load_seed(scr23::SEED_LANE0);
            s.os(Os::Deskew, k.saturating_sub(need));
            s.idle(6);
            let r = check(&s.words(), 0);
            assert_eq!(r.contains("U4L-C10"), k != need, "{g:?}: {k} de-skew OS: {r:?}");
        }
    }
}

#[test]
fn c11_first_data_is_an_idle_packet() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        let sym = Stream::new(g, 0).tx.data_bytes();
        let mut s = Stream::new(g, 0);
        s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0);
        let mut b: Vec<u8> = (0..sym).map(|i| IDLE_PACKET[i % 4]).collect();
        assert!(!check(&{ let mut c = Stream::new(g, 0); c.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).bytes(&b); c.words() }, 0).contains("U4L-C11"));
        for pos in [0, sym - 1] {
            b[pos] ^= 0x01;
            s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, 2).ts(false, n1, 0).ts(true, n2, 0).bytes(&b);
            assert!(check(&s.words(), 0).contains("U4L-C11"), "{g:?}: byte {pos}");
            b[pos] ^= 0x01;
        }
    }
}

#[test]
fn c7_start_rs_fec_only_after_a_complete_slos2() {
    let g = Gen::G3;
    let (n1, _) = limits(g);
    // right after two SLOS2
    let mut s = Stream::new(g, 0);
    s.slos(false, 2).slos(true, 2);
    s.tx.start_fec();
    s.ts(false, n1 + 2, 0);
    let r = check(&s.words(), 0);
    assert!(!r.contains("U4L-C7"), "{r:?}");
    // after SLOS1 only
    let mut s = Stream::new(g, 0);
    s.slos(false, 2);
    s.tx.start_fec();
    s.ts(false, n1, 0);
    assert!(check(&s.words(), 0).contains("U4L-C7"));
    // after a partial SLOS2
    let mut s = Stream::new(g, 0);
    s.slos(false, 2).slos(true, 1);
    let mut w = s.words();
    w.truncate(w.len() - 3);
    let mut s2 = Stream::new(g, 0);
    s2.tx.start_fec();
    w.extend(s2.words());
    assert!(check(&w, 0).contains("U4L-C7"));
    // after the TS1 have started
    let mut s = Stream::new(g, 0);
    s.slos(false, 2).slos(true, 2).ts(false, 3, 0);
    s.tx.start_fec();
    assert!(check(&s.words(), 0).contains("U4L-C7"));
    // a Raw unit that is not START_RS_FEC
    let mut s = Stream::new(g, 0);
    s.slos(false, 2).slos(true, 2);
    let mut w = s.words();
    w.push(Word { kind: Kind::Raw, s: 0, d: 0x0F0F_0F0E, first: false, unk: false });
    assert!(check(&w, 0).contains("U4L-E2"));
}
