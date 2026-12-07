// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Compliance Mode and Polling.LFPS timeout streams for the checker (`U3-T5`, `U3-Q1..Q3`): a writer that plays the upstream port's Polling.LFPS bursts and Gen 1 compliance
//! patterns and the compliance tester's Ping.LFPS, in ticks of 2 ns. The healthy stream is shared by `tests/comp.rs`; the negatives change one thing in it.

use usb3::checker::*;
use usb3::code::*;
use usb3::comp::*;
use usb3::mac::Item;
use usb3::sym::Sym;

/// tPollingLFPSTimeout of these streams: 20,000 ticks (40 us, scaled, defined here).
pub const TO: u64 = 20_000;

pub fn checker(compliance: bool) -> Checker {
    Checker::new(CheckCfg { tseq_sets: 3, poll_timeout: TO, compliance, ..Default::default() })
}

pub struct Gen {
    pub c: Checker,
    pub t: u64,
    enc: Encoder,
    cp0: Cp0,
    /// ps per tick of the rate the stream is at (2000 at 5 GT/s, 825 at 10 GT/s).
    pub tick: u64,
    pub cp9: Cp9,
    pub pg: PatGen,
}

impl Gen {
    pub fn new(compliance: bool) -> Gen {
        Gen { c: checker(compliance), t: 100, enc: Encoder::default(), cp0: Cp0::default(), tick: 2000, cp9: Cp9::default(), pg: PatGen::default() }
    }

    /// A Gen 2 capable port under test (CP0..CP16): the checker infers the line rate from the patterns.
    pub fn new_g2() -> Gen {
        let g1 = CheckCfg { tseq_sets: 3, poll_timeout: TO, compliance: true, comp_max: 16, ..Default::default() };
        let g2 = CheckCfg { tseq_sets: 3, poll_timeout: TO * 2000 / 825, compliance: true, comp_max: 16, ..CheckCfg::gen2() };
        Gen { c: Checker::new(CheckCfg::auto(g1, g2)), t: 100, enc: Encoder::default(), cp0: Cp0::default(), tick: 2000, cp9: Cp9::default(), pg: PatGen::default() }
    }

    /// The port changes its rate (CP8 -> CP9 or CP16 -> CP0): 100 ns of electrical idle, then symbols of the other rate.
    pub fn rate(&mut self, new_tick: u64) {
        let ps = self.t * self.tick + 100_000;
        self.tick = new_tick;
        self.t = ps / new_tick + 1;
        self.enc = if new_tick == 825 { Encoder::new_gen2() } else { Encoder::default() };
    }

    pub fn sym2(&mut self, d: u8, k: bool) {
        self.put(LineItem::Sym2(Sym { d, k }));
    }

    /// `n` symbols of CP9 (the SYNC ordered set first, then scrambled 00h), the generator keeping its place.
    pub fn cp9(&mut self, n: usize) {
        for _ in 0..n {
            let (d, k) = self.cp9.next_sym();
            self.sym2(d, k);
        }
    }

    /// `n` symbol times of the unencoded pattern CP`pat`, its bits generated as the PHY does (8, 8, 8, 9 per symbol time).
    pub fn pat(&mut self, pat: u8, n: usize) {
        for _ in 0..n {
            let (bits, len) = self.pg.next(pat);
            self.put(LineItem::PatBits(pat, bits, len));
        }
    }

    /// As `pat`, with bit `bit` of the symbol time number `at` inverted (a defective transmitter).
    pub fn pat_flip(&mut self, pat: u8, n: usize, at: usize, bit: u8) {
        for i in 0..n {
            let (mut bits, len) = self.pg.next(pat);
            if i == at {
                bits ^= 1 << bit;
            }
            self.put(LineItem::PatBits(pat, bits, len));
        }
    }

    /// Polling.LFPS, CP0 .. CP8, a Ping.LFPS and the rate change to 10 GT/s: ready for CP9.
    pub fn go_cp9(&mut self) {
        self.polling_until(TO + 200);
        self.t = TO + 400;
        for idx in 0..NPAT {
            if idx > 0 {
                self.ping();
            }
            self.pattern(idx, 60);
        }
        self.ping();
        self.rate(825);
        self.cp9 = Cp9::default();
    }

    /// The Gen 2 half of the healthy sequence: CP9 for more than its 65,536 symbol period, then CP10 .. CP16, then back to 5 GT/s and CP0.
    pub fn healthy2(&mut self) {
        self.go_cp9();
        self.cp9(66_000);
        for pat in 10..=16u8 {
            self.ping();
            self.pat(pat, 60);
        }
        self.ping();
        self.rate(2000);
        self.pattern(0, 60);
    }

    fn burst(&mut self, dir: usize, len: u64) {
        self.c.feed_ps(dir, self.t * self.tick, LineItem::Lfps);
        self.c.feed_ps(dir, (self.t + len) * self.tick, LineItem::Idle);
    }

    /// Polling.LFPS bursts of the upstream port (1 us every 10 us) until `self.t` reaches `until`.
    pub fn polling_until(&mut self, until: u64) {
        while self.t < until {
            self.burst(1, 500);
            self.t += 5000;
        }
    }

    fn put(&mut self, it: LineItem) {
        self.c.feed_ps(1, self.t * self.tick, it);
        self.t += 1;
    }

    pub fn sym(&mut self, d: u8, k: bool) {
        let it = self.enc.enc(Item::Sym(Sym { d, k }));
        self.put(it);
    }

    pub fn group(&mut self, g: u16) {
        self.put(LineItem::Code(g));
    }

    /// A Ping.LFPS of the tester (60 ticks = 120 ns), then a pause that lets the previous pattern drain (1 us) before the next pattern starts.
    pub fn ping(&mut self) {
        self.burst(0, 60);
        self.t += 60 + 10;
    }

    /// `n` symbols of pattern `idx` (CP4: two LFPS bursts).
    pub fn pattern(&mut self, idx: usize, n: usize) {
        match idx {
            0 => {
                self.cp0.restart(0xffff);
                for _ in 0..n {
                    let d = self.cp0.next_sym();
                    self.sym(d, false);
                }
            }
            1 => (0..n).for_each(|_| self.sym(D10_2, false)),
            2 => (0..n).for_each(|_| self.sym(D24_3, false)),
            3 => (0..n).for_each(|_| self.sym(COM, true)),
            4 => {
                self.enc.enc(Item::Idle);
                for _ in 0..2 {
                    self.burst(1, 500);
                    self.t += 5000;
                }
            }
            5 | 6 => (0..n).for_each(|_| self.sym(BRST, true)),
            _ => {
                for i in 0..6 {
                    for _ in 0..ONES_RUN {
                        self.group(if i % 2 == 0 { GROUP_ONES } else { GROUP_ZEROS });
                    }
                }
                self.enc.enc(Item::Idle);
            }
        }
    }

    /// Polling.LFPS until the timer has expired, then the nine patterns CP0..CP8 (a Ping.LFPS before each but the first) and a Ping.LFPS back to CP0.
    pub fn healthy(&mut self) {
        self.polling_until(TO + 200);
        self.t = TO + 400;
        for idx in 0..NPAT {
            if idx > 0 {
                self.ping();
            }
            self.pattern(idx, 60);
        }
        self.ping();
        self.pattern(0, 60);
    }

    pub fn end(&mut self) -> Vec<&'static str> {
        self.c.feed_ps(0, self.t * self.tick, LineItem::Idle);
        self.c.feed_ps(1, self.t * self.tick, LineItem::Idle);
        self.c.finish_ps((self.t + 1) * self.tick);
        self.c.rule_set()
    }
}

/// `U3-T5`: Polling.LFPS bursts that go on for 1.5 x the timer and 20 us.
pub fn poll_timeout() -> Vec<&'static str> {
    let mut g = Gen::new(false);
    g.polling_until(TO * 3 / 2 + 10_000 + 6000);
    g.end()
}

/// `U3-Q1`: a SKP ordered set symbol in CP1.
pub fn comp_pattern() -> Vec<&'static str> {
    let mut g = Gen::new(true);
    g.polling_until(TO + 200);
    g.t = TO + 400;
    g.pattern(0, 60);
    g.ping();
    g.pattern(1, 20);
    g.sym(SKP, true);
    g.pattern(1, 20);
    g.end()
}

/// `U3-Q2`: after one Ping.LFPS the port sends K28.5 (CP3) instead of CP1.
pub fn comp_sequence() -> Vec<&'static str> {
    let mut g = Gen::new(true);
    g.polling_until(TO + 200);
    g.t = TO + 400;
    g.pattern(0, 60);
    g.ping();
    g.pattern(3, 60);
    g.end()
}

/// `U3-Q3`: compliance patterns after a quarter of the timer.
pub fn comp_entry() -> Vec<&'static str> {
    let mut g = Gen::new(true);
    g.polling_until(TO / 4);
    g.t = TO / 4 + 100;
    g.pattern(0, 60);
    g.end()
}

/// A TS1 train (with the SKP ordered sets of 6.4.3.1) of `n` ordered sets of the upstream port, optionally followed by a TS2.
fn ts1_train(n: usize, then_ts2: bool) -> Vec<&'static str> {
    use usb3::sym::SymTx;
    let mut c = Checker::new(CheckCfg { tseq_sets: 3, act_timeout: 5000, ..Default::default() });
    let mut tx = SymTx::default();
    let mut enc = Encoder::default();
    let mut t = 100;
    for i in 0..n {
        if i % 20 == 0 {
            tx.skp();
        }
        tx.ts(false, 0);
        while let Some(s) = tx.pop() {
            c.feed(1, t, enc.enc(Item::Sym(s)));
            t += 1;
        }
    }
    if then_ts2 {
        tx.ts(true, 0);
        while let Some(s) = tx.pop() {
            c.feed(1, t, enc.enc(Item::Sym(s)));
            t += 1;
        }
    }
    c.feed(1, t, LineItem::Idle);
    c.finish(t + 1);
    c.rule_set()
}

/// `U3-T6`: TS1 ordered sets for more than 1.5 x the (scaled) timer and 20 us.
pub fn active_timeout() -> Vec<&'static str> {
    ts1_train(1300, false)
}

/// A TS1 train that ends in time with a TS2 reports nothing.
pub fn active_in_time() -> Vec<&'static str> {
    ts1_train(300, true)
}
