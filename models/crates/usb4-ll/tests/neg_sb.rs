// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Sideband rules of the checker driven by synthetic waveforms with a 1 ns grid, so that limits are tested exactly at the limit and one step beyond it.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::sb::*;
use usb4_ll::t::*;

const STEP: u64 = NS;

struct Wave {
    /// (time, level) changes, sorted; the line is high before the first.
    e: Vec<(u64, bool)>,
}

impl Wave {
    fn new() -> Wave {
        Wave { e: Vec::new() }
    }
    fn level(&self, t: u64) -> bool {
        self.e.iter().rev().find(|x| x.0 <= t).is_none_or(|x| x.1)
    }
    /// One Symbol: start bit, 8 data bits (bit 0 first), stop bit; returns the end time. `ui` in ps; `stop` the level of the stop bit.
    fn sym(&mut self, t0: u64, ui: u64, b: u8, stop: bool) -> u64 {
        let mut cur = true;
        let mut t = t0;
        let bits: Vec<bool> = std::iter::once(false).chain((0..8).map(|i| (b >> i) & 1 == 1)).chain(std::iter::once(stop)).collect();
        for bit in bits {
            if bit != cur {
                self.e.push((t, bit));
                cur = bit;
            }
            t += ui;
        }
        // a stop bit of 0 leaves the line low until the idle high returns
        if !cur {
            self.e.push((t, true));
        }
        t
    }
    /// A whole Transaction back to back.
    fn txn(&mut self, t0: u64, ui: u64, bytes: &[u8]) -> u64 {
        let mut t = t0;
        for &b in bytes {
            t = self.sym(t, ui, b, true);
        }
        t
    }
}

fn cfg() -> CheckCfg {
    CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() }
}

fn run(w: &Wave, end: u64, c: CheckCfg) -> BTreeSet<&'static str> {
    let mut chk = Checker::new(c);
    let mut t = 0;
    while t < end {
        let a = Pins { lane: [Word::EI; 3], sb: Some(w.level(t)), ssc: false };
        // the Device Router (dir 1) drives high after 40 us
        let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US), ssc: false };
        chk.feed(t, &a, &b);
        t += STEP;
    }
    chk.finish(end);
    chk.rule_ids()
}

fn start() -> u64 {
    100 * US
}

fn expect(set: &BTreeSet<&'static str>, id: &str) {
    assert!(set.contains(id), "expected {id}, got {set:?}");
}

fn quiet(set: &BTreeSet<&'static str>) {
    assert!(set.is_empty(), "expected no violation, got {set:?}");
}

#[test]
fn clean_transaction_is_quiet() {
    let mut w = Wave::new();
    let t = w.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    w.txn(t + 20 * US, SB_UI_NOM, &Txn::lt(LtKind::Resume, 0).encode());
    quiet(&run(&w, 400 * US, cfg()));
}

#[test]
fn s1_stop_bit_is_one() {
    let mut w = Wave::new();
    w.sym(start(), SB_UI_NOM, 0xFE, false);
    expect(&run(&w, 200 * US, cfg()), "U4L-S1");
}

#[test]
fn s2_bit_time_at_the_limits() {
    for (ui, bad) in [(SB_UI_MIN, false), (SB_UI_MAX, false), (SB_UI_MIN - STEP, true), (SB_UI_MAX + STEP, true)] {
        let mut w = Wave::new();
        // alternating bits make every pulse one UI long
        w.txn(start(), ui, &[0xFE, 0x55, 0xAA]);
        let s = run(&w, 300 * US, cfg());
        assert_eq!(s.contains("U4L-S2"), bad, "ui {ui}: {s:?}");
    }
}

#[test]
fn s3_symbol_gap_at_the_limit() {
    for (gap, bad) in [(T_SB_INTER_SYMBOL_GAP_MAX, false), (T_SB_INTER_SYMBOL_GAP_MAX + STEP, true)] {
        let mut w = Wave::new();
        let t = w.txn(start(), SB_UI_NOM, &[0xFE, 0x05]);
        w.txn(t + gap, SB_UI_NOM, &[0x0A, 0x01]);
        let s = run(&w, start() + 1200 * US + gap, cfg());
        assert_eq!(s.contains("U4L-S3"), bad, "gap {gap}: {s:?}");
    }
}

#[test]
fn s4_s5_s6_transaction_format() {
    // S4: the complement symbol is not the complement
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &[0xFE, 0x82, 0x7C]);
    expect(&run(&w, 200 * US, cfg()), "U4L-S4");
    // S5: CRC
    let mut w = Wave::new();
    let mut v = Txn::at_read(12, 3).encode();
    v[3] ^= 0x01;
    w.txn(start(), SB_UI_NOM, &v);
    expect(&run(&w, 300 * US, cfg()), "U4L-S5");
    // S6: 67 data symbols (a Transaction is at most 66 Data Symbols)
    let mut w = Wave::new();
    let big = Txn::At { stx: stx_at(true), data: (0..67u8).map(|i| i % 0x40).collect() };
    w.txn(start(), SB_UI_NOM, &big.encode());
    expect(&run(&w, 1_200 * US, cfg()), "U4L-S6");
}

#[test]
fn s7_s8_s9_fields() {
    // S7: AT with ReturnBounce 1
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::At { stx: 0x07, data: vec![12, 3] }.encode());
    expect(&run(&w, 300 * US, cfg()), "U4L-S7");
    // S8: LT with the ELT bit set and an undefined LSE
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::Lt { lse: 0x80 | 0x01 }.encode());
    expect(&run(&w, 200 * US, cfg()), "U4L-S8");
    // S8: LT_LRoff with LSELane 1
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::lt(LtKind::LrOff, 1).encode());
    expect(&run(&w, 200 * US, cfg()), "U4L-S8");
    // S9: Broadcast RT with SelectedGen 0 and USB4 bit 0
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::rt_broadcast(0x00, 0x03).encode());
    expect(&run(&w, 300 * US, cfg()), "U4L-S9");
    // I2: a Broadcast RT before the Link Configuration register was read
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::rt_broadcast(0x05, 0x23).encode());
    expect(&run(&w, 300 * US, cfg()), "U4L-I2");
}

fn cmd_resp(resp_delay: u64, resp: &Txn) -> (Wave, u64) {
    let mut w = Wave::new();
    // the command comes from direction 0 and the response from direction 0 as well in this synthetic setup, so use two waves: see `run2`
    let t = w.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    let _ = (resp_delay, resp);
    (w, t)
}

#[test]
fn s10_response_time_at_the_limit() {
    // the command is on dir 0, the response on dir 1: build both lines
    for (delay, bad) in [(cfg().scaled(T_CMD_RESPONSE_MAX), false), (cfg().scaled(T_CMD_RESPONSE_MAX) + STEP, true)] {
        let (w0, t_cmd_end) = cmd_resp(0, &Txn::at_read(0, 0));
        let mut w1 = Wave::new();
        let resp = Txn::At { stx: stx_at(false), data: vec![12, 3, 1, 2, 3] };
        w1.txn(t_cmd_end + delay, SB_UI_NOM, &resp.encode());
        let mut chk = Checker::new(cfg());
        let end = t_cmd_end + delay + 400 * US;
        let mut t = 0;
        while t < end {
            let a = Pins { lane: [Word::EI; 3], sb: Some(w0.level(t)), ssc: false };
            let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US && w1.level(t)), ssc: false };
            chk.feed(t, &a, &b);
            t += STEP;
        }
        let s = chk.rule_ids();
        // the response is measured from the end of the Command to the end of the Response, which lasts 9 Symbols: the limit allows that duration on top
        assert_eq!(s.contains("U4L-S10"), bad, "delay {delay}: {s:?}");
    }
}

#[test]
fn s11_s12_s13_command_rules() {
    // S13: a read command with LEN 65
    let mut w = Wave::new();
    w.txn(start(), SB_UI_NOM, &Txn::At { stx: stx_at(true), data: vec![12, 65] }.encode());
    expect(&run(&w, 300 * US, cfg()), "U4L-S13");
    // S12: a second, different command while the first is unanswered
    let mut w = Wave::new();
    let t = w.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    w.txn(t + 10 * US, SB_UI_NOM, &Txn::at_read(0, 4).encode());
    expect(&run(&w, 500 * US, cfg()), "U4L-S12");
    // S12: the same command repeated before tATTimeout (100 us at the scale of 1000)
    let mut w = Wave::new();
    let t = w.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    w.txn(t + 10 * US, SB_UI_NOM, &Txn::at_read(12, 3).encode());
    expect(&run(&w, 500 * US, cfg()), "U4L-S12");
    // ... and after it: quiet
    let mut w = Wave::new();
    let t = w.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    w.txn(t + cfg().scaled(T_AT_TIMEOUT_MIN), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    let s = run(&w, 700 * US, cfg());
    assert!(!s.contains("U4L-S12"), "{s:?}");
}

#[test]
fn s11_response_fields() {
    // a read of register 12 answered with the data of register 13 (the REG echo is wrong)
    let mut w0 = Wave::new();
    let t_cmd_end = w0.txn(start(), SB_UI_NOM, &Txn::at_read(12, 3).encode());
    let mut w1 = Wave::new();
    let resp = Txn::At { stx: stx_at(false), data: vec![13, 3, 1, 2, 3] };
    w1.txn(t_cmd_end + 10 * US, SB_UI_NOM, &resp.encode());
    let mut chk = Checker::new(cfg());
    let end = t_cmd_end + 400 * US;
    let mut t = 0;
    while t < end {
        let a = Pins { lane: [Word::EI; 3], sb: Some(w0.level(t)), ssc: false };
        let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US && w1.level(t)), ssc: false };
        chk.feed(t, &a, &b);
        t += STEP;
    }
    expect(&chk.rule_ids(), "U4L-S11");
}
