// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2x2 Compliance Mode (USB 3.2 6.13.9: "Compliance patterns shall be transmitted independently on each lane", "the same compliance pattern on all supported lanes",
//! "advance for all supported lanes upon receiving a Ping.LFPS", "CP0 and CP9 use the scrambler seeds defined in Section 6.13.5"; the Ping.LFPS of the tester is on the
//! Configuration Lane, lane 0, 6.13.12): per-lane CP9 (seeds 1DBFBCh / 0607BBh), CP10..CP16 on both lanes, the sequence advancing for both lanes together.

use usb3::checker::*;
use usb3::comp::*;
use usb3::sym::Sym;

const TICK: u64 = 825;

struct G {
    c: Checker,
    t: u64,
    lane: [Cp9; 2],
    pg: PatGen,
}

impl G {
    fn new() -> G {
        let cfg = CheckCfg { tseq_sets: 3, compliance: true, comp_max: 16, ..CheckCfg::gen2x2() };
        let mut c = Checker::new(cfg);
        c.comp_attach(9);
        G { c, t: 1000, lane: [Cp9::default(), Cp9::with_seed(usb3::gen2::SEED_LANE1)], pg: PatGen::default() }
    }

    fn put(&mut self, it: LineItem) {
        self.c.feed_ps(1, self.t * TICK, it);
        self.t += 1;
    }

    /// `n` block-stream symbols of CP9 on both lanes; `wrong_lane1` makes lane 1 use the seed of lane 0 (a transmitter that forgot the per-lane seed).
    fn cp9(&mut self, n: usize, wrong_lane1: bool) {
        for _ in 0..n {
            let (d0, k0) = self.lane[0].next_sym();
            let (d1, k1) = if wrong_lane1 { (d0, k0) } else { self.lane[1].next_sym() };
            if wrong_lane1 {
                let _ = self.lane[1].next_sym();
            }
            self.put(LineItem::Sym22(Sym { d: d0, k: k0 }, Sym { d: d1, k: k1 }));
        }
    }

    fn pat(&mut self, n: u8, count: usize) {
        for _ in 0..count {
            let (bits, len) = self.pg.next(n);
            self.put(LineItem::PatBits(n, bits, len));
        }
    }

    /// `count` symbol times of the unencoded pattern, each lane with its own generator and number (`n0` lane 0, `n1` lane 1); `flip1` inverts bit 3 of lane 1's 100th symbol time.
    fn pat2(&mut self, n0: u8, n1: u8, count: usize, flip1: bool) {
        let mut pg1 = PatGen::default();
        for i in 0..count {
            let a = self.pg.next(n0);
            let (mut b1, l1) = pg1.next(n1);
            if flip1 && i == 100 {
                b1 ^= 8;
            }
            self.put(LineItem::PatBits22([(n0, a.0, a.1), (n1, b1, l1)]));
        }
    }

    /// A Ping.LFPS of the tester on the Configuration Lane (lane 0), then 1 us for the previous pattern to drain.
    fn ping(&mut self) {
        self.c.feed_ps(0, self.t * TICK, LineItem::Lfps);
        self.c.feed_ps(0, (self.t + 60) * TICK, LineItem::Idle);
        self.t += 60 + 1300;
        self.lane = [Cp9::default(), Cp9::with_seed(usb3::gen2::SEED_LANE1)];
    }

    fn end(&mut self) -> Vec<&'static str> {
        for d in 0..2 {
            self.c.feed_ps(d, self.t * TICK, LineItem::Idle);
        }
        self.c.finish_ps((self.t + 1) * TICK);
        self.c.rule_set()
    }
}

#[test]
fn per_lane_cp9_and_the_unencoded_patterns_on_both_lanes_are_clean() {
    let mut g = G::new();
    g.cp9(66_000, false);
    for pat in 10..=16u8 {
        g.ping();
        g.pat(pat, 60);
    }
    let seen = g.c.comp_patterns();
    assert_eq!(g.end(), Vec::<&str>::new());
    assert!(seen >= 8, "CP9 and CP10..CP16 seen: {seen}");
}

/// Lane 1 sends CP9 scrambled with the seed of lane 0 (6.13.9 / 6.13.5: each lane has its own seed): `U3-Q1`.
#[test]
fn a_lane_1_that_uses_the_lane_0_seed_is_q1() {
    let mut g = G::new();
    g.cp9(300, true);
    assert_eq!(g.end(), vec!["U3-Q1"]);
}

/// Both lanes must advance with the Ping.LFPS of the Configuration Lane: lane 1 still sends CP9 symbols after the Ping while lane 0 has gone on to CP10: a lane that stays at CP9 while the other advances is representable only in the block stream, so the defect is both lanes staying at CP9 after the Ping (the port ignored the Ping.LFPS): `U3-Q2`.
#[test]
fn lanes_that_ignore_the_ping_lfps_are_q2() {
    let mut g = G::new();
    g.cp9(500, false);
    g.ping();
    g.cp9(60, false);
    assert_eq!(g.end(), vec!["U3-Q2"]);
}

/// A lane 1 of its own (`PatBits22`: 6.13.9, "transmitted independently on each lane"): both lanes right on CP10..CP16 is clean.
#[test]
fn per_lane_pattern_items_with_both_lanes_right_are_clean() {
    let mut g = G::new();
    g.cp9(66_000, false);
    for pat in 10..=16u8 {
        g.ping();
        g.pat2(pat, pat, 400, false);
    }
    assert_eq!(g.end(), Vec::<&str>::new());
}

/// A bit of lane 1's pattern is wrong while lane 0 is right: `U3-Q1` (a `PatBits22` item carries each lane's own bits).
#[test]
fn a_lane_1_only_bit_error_in_cp10_to_cp16_is_q1() {
    let mut g = G::new();
    g.cp9(66_000, false);
    g.ping();
    g.pat2(10, 10, 400, true);
    assert_eq!(g.end(), vec!["U3-Q1"]);
}

/// Lane 1 sends the pattern before the due one while lane 0 is right: `U3-Q2`.
#[test]
fn a_lane_1_that_sends_another_pattern_is_q2() {
    let mut g = G::new();
    g.cp9(66_000, false);
    g.ping();
    g.pat2(10, 10, 400, false);
    g.ping();
    g.pat2(11, 10, 400, false);
    assert_eq!(g.end(), vec!["U3-Q2"]);
}
