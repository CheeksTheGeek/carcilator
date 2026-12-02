// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PPS Mode and EPR Mode keep alive rules (`UPD-K1 .. UPD-K5`): one negative per rule and both sides of every numeric limit at picosecond resolution.
use super::common::*;
use super::pd::{next_gc, set};
use std::collections::BTreeSet;
use usbpd::bmc::Sop;
use usbpd::cc::{MS, Ps};
use usbpd::ev::Side;
use usbpd::msg::{Msg, ctl, dat, ext};
use usbpd::rules::Rule;

fn parse(t: &Trace, i: usize) -> Option<Msg> {
    match &t.items[i] {
        Item::F(f) if f.defects.is_empty() && !f.carrier && !f.frs => f.sop.and_then(|s| Msg::parse(s, &f.payload)),
        _ => None,
    }
}

fn nth(t: &Trace, side: Side, n: usize, p: impl Fn(&Msg) -> bool) -> usize {
    t.find(side, n, p)
}

/// The end of the last GoodCRC (either side) before item `i`.
fn gc_before(t: &Trace, i: usize) -> Ps {
    (0..i).rev().find(|&k| parse(t, k).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC)).map(|k| t.end(k)).expect("no GoodCRC before")
}

fn is_ka(ty: u8) -> impl Fn(&Msg) -> bool {
    move |m| m.hdr.ext && m.hdr.mtype == ext::EXTENDED_CONTROL && m.bytes.first() == Some(&ty)
}

/// Move item `i` (and everything after it) so that it starts `gap` after `from`.
fn place(t: &mut Trace, i: usize, from: Ps, gap: Ps) {
    let cur = t.start(i) as i64 - from as i64;
    t.shift_from(i, gap as i64 - cur);
}

// ---- K1: the Sink's PPS keep alive Request ------------------------------------------------------------------------------------------------------------

fn pps_request(gap: Ps) -> BTreeSet<Rule> {
    let mut t = pps_snk();
    let r = nth(&t, Side::Dut, 1, |m| m.hdr.is_data() && m.hdr.mtype == dat::REQUEST);
    let from = gc_before(&t, r);
    place(&mut t, r, from, gap);
    t.rules()
}

pub fn neg_pps_keep_alive() -> BTreeSet<Rule> {
    pps_request(10_000 * MS + 1)
}

#[test]
fn pps_keep_alive_limit() {
    assert!(pps_request(10_000 * MS).is_empty(), "tPPSRequest 10 s");
    assert_eq!(pps_request(10_000 * MS + 1), set(&[Rule::PpsKeepAlive]));
}

// ---- K2: the Source's PPS timeout -------------------------------------------------------------------------------------------------------------------------

fn pps_hard_reset(gap: Ps) -> BTreeSet<Rule> {
    let mut t = pps_src();
    let h = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop == Some(Sop::HardReset))).expect("no Hard Reset");
    let from = gc_before(&t, h);
    place(&mut t, h, from, gap);
    t.rules()
}

pub fn neg_pps_timeout() -> BTreeSet<Rule> {
    pps_hard_reset(15_015 * MS + 1)
}

#[test]
fn pps_timeout_limit() {
    assert!(pps_hard_reset(15_015 * MS).is_empty(), "tPPSTimeout 15 s + tSendHardReset 15 ms");
    assert_eq!(pps_hard_reset(15_015 * MS + 1), set(&[Rule::PpsTimeout]));
    assert!(pps_hard_reset(12_000 * MS).is_empty(), "the timer may expire at tPPSTimeout min 12 s");
}

// ---- K3: the Sink's EPR keep alive ------------------------------------------------------------------------------------------------------------------------

fn epr_ka_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = snk_epr();
    let k = nth(&t, Side::Dut, 0, is_ka(3));
    let from = gc_before(&t, k);
    place(&mut t, k, from, gap);
    t.rules()
}

pub fn neg_epr_keep_alive() -> BTreeSet<Rule> {
    epr_ka_gap(500 * MS + 1)
}

#[test]
fn epr_keep_alive_limits() {
    assert!(epr_ka_gap(250 * MS).is_empty(), "tSinkEPRKeepAlive min 250 ms");
    assert_eq!(epr_ka_gap(250 * MS - 1), set(&[Rule::EprKeepAlive]));
    assert!(epr_ka_gap(500 * MS).is_empty(), "tSinkEPRKeepAlive max 500 ms");
    assert_eq!(epr_ka_gap(500 * MS + 1), set(&[Rule::EprKeepAlive]));
}

// ---- K4: the Source's EPR_KeepAlive_Ack -------------------------------------------------------------------------------------------------------------------

fn epr_ack(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_epr();
    let k = nth(&t, Side::Lp, 0, is_ka(3));
    let gc = next_gc(&t, k);
    let a = nth(&t, Side::Dut, 0, is_ka(4));
    let e = t.end(gc);
    place(&mut t, a, e, gap);
    t.rules()
}

pub fn neg_epr_ack() -> BTreeSet<Rule> {
    epr_ack(15 * MS + 1)
}

#[test]
fn epr_ack_limit() {
    assert!(epr_ack(15 * MS).is_empty(), "tReceiverResponse 15 ms");
    assert_eq!(epr_ack(15 * MS + 1), set(&[Rule::EprKeepAliveAck]));
}

// ---- K5: the Source's EPR timeout -------------------------------------------------------------------------------------------------------------------------

fn epr_hard_reset(gap: Ps) -> BTreeSet<Rule> {
    let mut t = epr_src_timeout();
    let h = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop == Some(Sop::HardReset))).expect("no Hard Reset");
    let from = gc_before(&t, h);
    place(&mut t, h, from, gap);
    t.rules()
}

pub fn neg_epr_timeout() -> BTreeSet<Rule> {
    epr_hard_reset(1015 * MS + 1)
}

#[test]
fn epr_timeout_limit() {
    assert!(epr_hard_reset(1015 * MS).is_empty(), "tSourceEPRKeepAlive 1000 ms + tSendHardReset 15 ms");
    assert_eq!(epr_hard_reset(1015 * MS + 1), set(&[Rule::EprSourceTimeout]));
    assert!(epr_hard_reset(750 * MS).is_empty(), "the timer may expire at tSourceEPRKeepAlive min 750 ms");
}
