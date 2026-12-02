// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Every field of a sideband Transaction and every limit of the sideband rules, one value at a time (the boundary tests the mutation run of the checker asks for).
//! The Transactions go through the checker as waveforms of one nominal UI, sampled every 50 ns.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::sb::*;
use usb4_ll::t::*;

const STEP: u64 = 50 * NS;

struct Wave {
    e: Vec<(u64, bool)>,
}

impl Wave {
    fn new() -> Wave {
        Wave { e: Vec::new() }
    }
    fn level(&self, t: u64) -> bool {
        self.e.iter().rev().find(|x| x.0 <= t).is_none_or(|x| x.1)
    }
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
        if !cur {
            self.e.push((t, true));
        }
        t
    }
    fn txn(&mut self, t0: u64, bytes: &[u8]) -> u64 {
        let mut t = t0;
        for &b in bytes {
            t = self.sym(t, SB_UI_NOM, b, true);
        }
        t
    }
}

fn cfg() -> CheckCfg {
    CheckCfg { tscale: 100, a_is_dfp: true, tol: 0, ..CheckCfg::default() }
}

fn run2(w0: &Wave, w1: &Wave, end: u64) -> BTreeSet<&'static str> {
    let mut chk = Checker::new(cfg());
    let mut t = 0;
    while t < end {
        let a = Pins { lane: [Word::EI; 3], sb: Some(w0.level(t)), ssc: false };
        let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US && w1.level(t)), ssc: false };
        chk.feed(t, &a, &b);
        t += STEP;
    }
    chk.finish(end);
    chk.rule_ids()
}

/// The S12 violations of direction 0 only.
fn s12_dir0(w0: &Wave, w1: &Wave, end: u64) -> bool {
    let mut chk = Checker::new(cfg());
    let mut t = 0;
    while t < end {
        let a = Pins { lane: [Word::EI; 3], sb: Some(w0.level(t)), ssc: false };
        let b = Pins { lane: [Word::EI; 3], sb: Some(t >= 40 * US && w1.level(t)), ssc: false };
        chk.feed(t, &a, &b);
        t += STEP;
    }
    chk.finish(end);
    chk.violations().iter().any(|v| v.rule.id() == "U4L-S12" && v.msg.starts_with("dir 0"))
}

fn one(tx: &Txn) -> BTreeSet<&'static str> {
    let mut w = Wave::new();
    w.txn(100 * US, &tx.encode());
    run2(&w, &Wave::new(), 100 * US + 1_000 * US)
}

fn flags(tx: &Txn, id: &str) -> bool {
    one(tx).contains(id)
}

#[test]
fn s7_at_stx_every_value() {
    // Table 4-7: ReturnBounce 0, Recipient 1, Bounce 0, Responder 0, StartAT 00b; CmdNotResp is free and bit 5 is reserved (not checked)
    for stx in 0..0x40u8 {
        let want = stx & 0xDE != 0x04;
        assert_eq!(flags(&Txn::At { stx, data: vec![12, 3] }, "U4L-S7"), want, "AT STX {stx:02x}");
    }
}

#[test]
fn s7_broadcast_and_addressed_rt_stx() {
    for stx in 0x40..0x80u8 {
        let broadcast = stx & 0x20 != 0;
        let data = if broadcast { vec![0x01, 0x42] } else { vec![0, 3] };
        let want = broadcast && stx != STX_RT_BROADCAST;
        assert_eq!(flags(&Txn::Rt { stx, data }, "U4L-S7"), want, "RT STX {stx:02x}");
    }
}

#[test]
fn s7_broadcast_rt_data_length() {
    // a Broadcast RT is at most 5 Symbols: STX, two Data Symbols and the CRC; a longer one is discarded by the receive state machine (S6), never judged
    for n in 1..=4usize {
        let data: Vec<u8> = [0x01, 0x42, 0x00, 0x00].iter().copied().take(n).collect();
        let s = one(&Txn::Rt { stx: STX_RT_BROADCAST, data });
        assert_eq!(s.contains("U4L-S7"), n == 1, "{n} Data Symbols: {s:?}");
        assert_eq!(s.contains("U4L-S6"), n > 2, "{n} Data Symbols: {s:?}");
    }
}

#[test]
fn s9_broadcast_parameters_every_field() {
    // valid base: USB4 1, Gen 3 (SelectedGen 2h)
    let ok = |b2: u8, b3: u8| !flags(&Txn::rt_broadcast(b2, b3), "U4L-S9");
    for g in 0..16u8 {
        let b2 = if g == 4 { 0x01 } else { 0x09 };
        assert_eq!(ok(b2, g << 4 | 0x03), matches!(g, 1 | 2 | 4), "SelectedGen {g}");
    }
    // reserved / TBT3 / SSCAlwaysOn bits of byte 2, one at a time, at Gen 3 and at Gen 4
    for bit in 0..8u8 {
        let m = 1u8 << bit;
        for (g, base) in [(2u8, 0x09u8), (4, 0x01)] {
            let b2 = base ^ m;
            let valid = b2 & 0xE2 == 0 && b2 & 0x10 == 0 && b2 & 1 != 0 && (g != 4 || b2 & 8 == 0);
            assert_eq!(ok(b2, g << 4 | 0x03), valid, "byte 2 {b2:02x} at Gen {g}");
        }
    }
    // the Gen 2 / Gen 3 value of bit 3 (SSCAlwaysOn) may be 1, at Gen 4 it shall be 0
    assert!(ok(0x09, 0x13) && ok(0x01, 0x13) && ok(0x09, 0x23) && !ok(0x09, 0x43) && ok(0x01, 0x43));
}

#[test]
fn s8_lt_every_lse() {
    for lse in 0x80..0xC0u8 {
        if lse & 0x08 != 0 {
            continue;
        }
        let kind = LtKind::from_bits(lse & 7);
        let lane = (lse >> 5) & 1;
        let want = kind.is_none() || lse & 0x10 != 0 || (kind == Some(LtKind::LrOff) && lane != 0) || (matches!(kind, Some(LtKind::SwitchRx2Tx) | Some(LtKind::SwitchAck)) && lane != 1);
        assert_eq!(flags(&Txn::Lt { lse }, "U4L-S8"), want, "LSE {lse:02x}");
    }
}

#[test]
fn s8_elt_every_else() {
    for els in 0x88..0xC0u8 {
        if els & 0x08 == 0 {
            continue;
        }
        let k = (els >> 4) & 3;
        let want = els & 7 != 0 || (k != 0 && k != 2);
        assert_eq!(flags(&Txn::Elt { els }, "U4L-S8"), want, "ELSE {els:02x}");
    }
}

#[test]
fn s13_command_length_fields() {
    let cmd = |data: Vec<u8>| flags(&Txn::At { stx: stx_at(true), data }, "U4L-S13");
    assert!(!cmd(vec![12]), "one Data Symbol is no Command with a length");
    assert!(!cmd(vec![12, 64]) && cmd(vec![12, 65]), "read LEN at the limit");
    assert!(cmd(vec![12, 3, 0]) && cmd(vec![12, 3, 0, 0]), "a read carries no data");
    let mut w64 = vec![12, 0x80 | 64];
    w64.extend(vec![0u8; 64]);
    assert!(!cmd(w64), "write of 64 bytes");
    assert!(!cmd(vec![12, 0x80 | 3, 1, 2, 3]));
    assert!(cmd(vec![12, 0x80 | 3, 1, 2]) && cmd(vec![12, 0x80 | 3, 1, 2, 3, 4]), "write with too few / too many bytes");
    assert!(cmd(vec![12, 0x80 | 1]), "write LEN 1 without data");
}

#[test]
fn s6_data_symbol_limit() {
    let mk = |n: usize| flags(&Txn::At { stx: stx_at(true), data: (0..n).map(|i| (i % 0x40) as u8).collect() }, "U4L-S6");
    assert!(!mk(66) && mk(67));
}

#[test]
fn s12_command_while_a_response_is_awaited() {
    let c = Txn::at_read(12, 3);
    let t_to = cfg().scaled(T_AT_TIMEOUT_MIN);
    let dur = c.encode().len() as u64 * 10 * SB_UI_NOM;
    // tATTimeout is measured from the end of the first Command to the end of the repetition
    for (after, bad) in [(t_to - STEP, true), (t_to, false), (t_to + STEP, false)] {
        let mut w = Wave::new();
        let t = w.txn(100 * US, &c.encode());
        w.txn(t + after - dur, &c.encode());
        let s = run2(&w, &Wave::new(), t + after + 900 * US);
        assert_eq!(s.contains("U4L-S12"), bad, "repeated {after} ps after the first: {s:?}");
    }
    // two Commands of the other direction in between allow a repetition before tATTimeout
    for peers in [1usize, 2, 3] {
        let mut w0 = Wave::new();
        let t = w0.txn(100 * US, &c.encode());
        w0.txn(t + 400 * US, &c.encode());
        let mut w1 = Wave::new();
        let mut tp = 200 * US;
        for k in 0..peers {
            tp = w1.txn(tp + 20 * US, &Txn::At { stx: stx_at(true), data: vec![13, 4 + k as u8 * 0] }.encode());
        }
        assert_eq!(s12_dir0(&w0, &w1, 2_000 * US), peers < 2, "{peers} peer Commands");
    }
    // a different Command is never allowed
    let mut w = Wave::new();
    let t = w.txn(100 * US, &c.encode());
    w.txn(t + t_to + 10 * US, &Txn::at_read(0, 4).encode());
    assert!(run2(&w, &Wave::new(), t + t_to + 900 * US).contains("U4L-S12"));
}

#[test]
fn s1_low_longer_than_a_symbol_is_a_disconnect_not_a_framing_error() {
    // a Symbol 00h whose stop bit is 0: ten UI low, then high again
    for (low_ui, bad) in [(9u64, false), (10, true), (11, false), (12, false)] {
        let mut w = Wave::new();
        w.e.push((100 * US, false));
        w.e.push((100 * US + low_ui * SB_UI_NOM, true));
        let s = run2(&w, &Wave::new(), 200 * US);
        assert_eq!(s.contains("U4L-S1"), bad, "{low_ui} UI low: {s:?}");
    }
    // a long low (SBTX low for tDisconnectTx) is none
    let mut w = Wave::new();
    w.e.push((100 * US, false));
    w.e.push((300 * US, true));
    assert!(!run2(&w, &Wave::new(), 400 * US).contains("U4L-S1"));
}
