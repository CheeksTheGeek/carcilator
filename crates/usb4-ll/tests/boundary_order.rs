// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 2 / Gen 3 lane rules, second part: the order of the Training sub-states against every previous state, TS field encodings, START_RS_FEC after an LFPS burst, the first
//! bytes of a Symmetric Link. Synthetic streams of one lane, built with the codecs.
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
    fn lfps(&mut self) -> &mut Self {
        for k in 0..8 {
            self.tx.lfps(k % 2 == 0);
        }
        self
    }
    fn words(&mut self) -> Vec<Word> {
        self.tx.q.drain(..).collect()
    }
    /// A prefix that leaves the lane in state `prev` (0 idle, 1 SLOS1, 2 SLOS2, 3 TS1, 4 TS2, 5 data, 6 other Ordered Set).
    fn prefix(&mut self, g: Gen, prev: u8, after_lfps: bool) -> &mut Self {
        let (n1, n2) = limits(g);
        if after_lfps {
            self.lfps();
        }
        if prev >= 1 {
            self.slos(false, 2);
        }
        if prev >= 2 {
            self.slos(true, 2);
        }
        if prev >= 3 {
            self.ts(false, n1, 0);
        }
        if prev >= 4 {
            self.ts(true, n2, 0);
        }
        if prev == 5 {
            self.idle(2);
        }
        if prev == 6 {
            self.os(Os::Tsnos, 1);
        }
        self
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
    chk.rule_ids()
}

fn limits(g: Gen) -> (usize, usize) {
    if g == Gen::G2 { (32, 16) } else { (16, 8) }
}

#[test]
fn t5_every_previous_state_against_ts1_and_ts2() {
    for g in [Gen::G2, Gen::G3] {
        for after_lfps in [false, true] {
            for prev in 0..=6u8 {
                for (two, lbt) in [(false, 0u8), (false, 1), (true, 0), (true, 1)] {
                    let mut s = Stream::new(g, 0);
                    s.prefix(g, prev, after_lfps);
                    s.ts(two, 1, lbt);
                    s.idle(1);
                    let r = check(&s.words(), 0);
                    let order_bad = if two {
                        // TS2 follows TS1 (or TS2); from SLOS1 only after an LFPS burst (CL0s exit); never from idle or SLOS2
                        matches!(prev, 0 | 2) || (prev == 1 && !after_lfps)
                    } else {
                        // TS1 follows SLOS2 (or TS1); from CL0 only as the start of Lane Bonding
                        matches!(prev, 0 | 1) || (matches!(prev, 4..=6) && lbt == 0)
                    };
                    assert_eq!(r.contains("U4L-T5"), order_bad, "{g:?} lfps {after_lfps} prev {prev} two {two} lbt {lbt}: {r:?}");
                }
            }
        }
    }
}

#[test]
fn c3_a_ts_with_a_reserved_field_value_is_a_ts_error_not_an_undefined_ordered_set() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, _) = limits(g);
        let one = |lbt: u8, tsid_flip: u64, two: bool| {
            let mut s = Stream::new(g, 0);
            s.slos(false, 2).slos(true, 2);
            let ts = Ts { two, lbt, lane: 0, lbt2: lbt };
            s.tx.os64((ts.wire().swap_bytes() ^ (tsid_flip << 10)).swap_bytes());
            s.ts(false, n1 - 1, 0).idle(2);
            check(&s.words(), 0)
        };
        for two in [false, true] {
            // Lane Bonding Target 5 is reserved: the unit is a TS with an invalid field
            let r = one(5, 0, two);
            assert!(r.contains("U4L-C3") && !r.contains("U4L-C4"), "{g:?} two {two}: {r:?}");
            // one bit of the TSID wrong: no TS1 / TS2 at all
            for bit in 0..6 {
                let r = one(0, 1 << bit, two);
                assert!(r.contains("U4L-C4") && !r.contains("U4L-C3"), "{g:?} two {two} TSID bit {bit}: {r:?}");
            }
        }
    }
}

#[test]
fn c7_start_rs_fec_after_slos1_following_an_lfps_burst() {
    // CL0s exit (4.2.1.6.5.1.1): LFPS, SLOS1, START_RS_FEC, TS2
    for (slos1, after_lfps, ok) in [(1usize, true, true), (0, true, false), (1, false, false), (2, true, true)] {
        let mut s = Stream::new(Gen::G3, 0);
        if after_lfps {
            s.lfps();
        }
        s.slos(false, slos1);
        s.tx.start_fec();
        s.ts(true, 4, 0);
        let r = check(&s.words(), 0);
        assert_eq!(!r.contains("U4L-C7"), ok, "{slos1} SLOS1, lfps {after_lfps}: {r:?}");
    }
}

#[test]
fn c11_the_first_bytes_of_a_symmetric_link_are_interleaved_idle_packet_bytes() {
    for g in [Gen::G2, Gen::G3] {
        let (n1, n2) = limits(g);
        for lane in 0..2u8 {
            let sym = Stream::new(g, lane).tx.data_bytes();
            for (swap, ok) in [(0usize, true), (1, false)] {
                let mut s = Stream::new(g, lane);
                s.slos(false, 2).slos(true, 2).ts(false, n1, 1).ts(true, n2, 1).os(Os::Deskew, if g == Gen::G3 { 2 } else { 1 });
                s.tx.load_seed(if lane == 0 { scr23::SEED_LANE0 } else { scr23::SEED_LANE1 });
                let b: Vec<u8> = (0..sym).map(|i| IDLE_PACKET[(2 * i + lane as usize + swap) % 4]).collect();
                s.bytes(&b);
                let r = check(&s.words(), lane as usize);
                assert_eq!(!r.contains("U4L-C11"), ok, "{g:?} lane {lane} swap {swap}: {r:?}");
            }
        }
    }
}

#[test]
fn c7_start_rs_fec_after_exactly_one_complete_slos2() {
    // the Port sends two SLOS2 before START_RS_FEC; the rule asks for the last SLOS2 to be complete, whatever number of them came before
    let mut s = Stream::new(Gen::G3, 0);
    s.slos(false, 2).slos(true, 1);
    s.tx.start_fec();
    s.ts(false, 4, 0);
    let r = check(&s.words(), 0);
    assert!(!r.contains("U4L-C7"), "{r:?}");
}
