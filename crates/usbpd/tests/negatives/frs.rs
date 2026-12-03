// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fast Role Swap rules (`UPD-F1 .. UPD-F9`, and FR_Swap in `UPD-E14`, `UPD-E30`): one negative per rule and both sides of every numeric limit at picosecond resolution.
use super::common::*;
use super::ext::{after, is_from};
use super::pd::{next_gc, set};
use std::collections::BTreeSet;
use usbpd::cc::{MS, PinDrive, Ps, US};
use usbpd::ev::{Event, Side};
use usbpd::msg::ctl;
use usbpd::rules::Rule;

fn frs_frame(t: &Trace) -> usize {
    (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.frs)).expect("no FRS signal")
}

fn msg_idx(t: &Trace, side: Side, ty: u8) -> usize {
    (0..t.items.len()).find(|&i| is_from(t, i, side, ty)).unwrap_or_else(|| panic!("no message {ty} of {side:?}"))
}

/// Set the duration of the FRS signal of the DUT (the frames after it stay where they are).
fn frs_width(d: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_sink();
    let i = frs_frame(&t);
    let f = t.frame(i);
    f.end = f.start + d;
    f.release = f.start + d;
    f.last_edge = f.release;
    t.rules()
}

pub fn neg_frs_signal() -> BTreeSet<Rule> {
    frs_width(120 * US + 1)
}

#[test]
fn frs_signal_limits() {
    assert!(frs_width(120 * US).is_empty(), "tFRSwapTx max 120 us");
    assert!(frs_width(60 * US).is_empty(), "tFRSwapTx min 60 us");
    assert_eq!(frs_width(120 * US + 1), set(&[Rule::FrsSignal]));
    assert_eq!(frs_width(60 * US - 1), set(&[Rule::FrsSignal]));
}

/// The DUT (the New Source) ends its FR_Swap `gap` after the detection time (the leading edge of the signal + tFRSwapRx).
fn frs_init(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_source();
    let s = frs_frame(&t);
    let sw = msg_idx(&t, Side::Dut, ctl::FR_SWAP);
    let det = t.start(s) + 50 * US;
    let cur = t.end(sw) as i64 - det as i64;
    t.shift_from(sw, gap as i64 - cur);
    t.rules()
}

pub fn neg_frs_init() -> BTreeSet<Rule> {
    frs_init(15 * MS + 1)
}

#[test]
fn frs_init_limit() {
    assert!(frs_init(15 * MS).is_empty(), "tFRSwapInit 15 ms");
    assert_eq!(frs_init(15 * MS + 1), set(&[Rule::FrsInit]));
}

fn frs_vbus(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_source();
    let s = frs_frame(&t);
    let on = t.find_event(t.start(s), |e| matches!(e, Event::Vbus { side: Side::Dut, mv, .. } if *mv >= 4750));
    let st = t.start(s);
    t.set_event_time(on, st + gap);
    t.rules()
}

pub fn neg_frs_vbus() -> BTreeSet<Rule> {
    frs_vbus(150 * US + 1)
}

#[test]
fn frs_vbus_limit() {
    assert!(frs_vbus(150 * US).is_empty(), "tSrcFRSwap 150 us");
    assert_eq!(frs_vbus(150 * US + 1), set(&[Rule::FrsVbus]));
}

fn frs_5v(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_sink();
    let sw = msg_idx(&t, Side::Lp, ctl::FR_SWAP);
    let acc = after(&t, sw, Side::Dut, ctl::ACCEPT);
    let gc = next_gc(&t, acc);
    let ps = after(&t, acc, Side::Dut, ctl::PS_RDY);
    let rd = t.find_event(t.end(gc), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rd));
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    t.shift_from(rd.min(ps), gap as i64 - cur);
    t.rules()
}

pub fn neg_frs_5v() -> BTreeSet<Rule> {
    frs_5v(15 * MS + 1)
}

#[test]
fn frs_5v_limit() {
    assert!(frs_5v(15 * MS).is_empty(), "tFRSwap5V 15 ms");
    assert_eq!(frs_5v(15 * MS + 1), set(&[Rule::Frs5V]));
}

fn frs_rd_at(delta: i64) -> BTreeSet<Rule> {
    let mut t = frs_new_sink();
    let ps = after(&t, frs_frame(&t), Side::Dut, ctl::PS_RDY);
    let rd = t.find_event(t.start(frs_frame(&t)), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rd));
    let s = t.start(ps) as i64;
    t.set_event_time(rd, (s + delta) as Ps);
    t.rules()
}

pub fn neg_frs_rd() -> BTreeSet<Rule> {
    frs_rd_at(1)
}

#[test]
fn frs_rd_limit() {
    assert!(frs_rd_at(0).is_empty());
    assert_eq!(frs_rd_at(1), set(&[Rule::FrsRd]));
}

fn frs_complete(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_source();
    let lps = after(&t, frs_frame(&t), Side::Lp, ctl::PS_RDY);
    let gc = next_gc(&t, lps);
    let ps = after(&t, gc, Side::Dut, ctl::PS_RDY);
    let rp = t.find_event(t.end(lps), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rp != 0));
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    let _ = rp;
    t.shift_from(gc + 1, gap as i64 - cur);
    t.rules()
}

pub fn neg_frs_complete() -> BTreeSet<Rule> {
    frs_complete(15 * MS + 1)
}

#[test]
fn frs_complete_limit() {
    assert!(frs_complete(15 * MS).is_empty(), "tFRSwapComplete 15 ms");
    assert_eq!(frs_complete(15 * MS + 1), set(&[Rule::FrsComplete]));
}

fn frs_rp_at(delta: i64) -> BTreeSet<Rule> {
    let mut t = frs_new_source();
    let lps = after(&t, frs_frame(&t), Side::Lp, ctl::PS_RDY);
    let ps = after(&t, lps, Side::Dut, ctl::PS_RDY);
    let rp = t.find_event(t.end(lps), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rp != 0));
    let s = t.start(ps) as i64;
    t.set_event_time(rp, (s + delta) as Ps);
    t.rules()
}

pub fn neg_frs_rp() -> BTreeSet<Rule> {
    frs_rp_at(1)
}

#[test]
fn frs_rp_limit() {
    assert!(frs_rp_at(0).is_empty());
    assert_eq!(frs_rp_at(1), set(&[Rule::FrsRp]));
}

/// The Initial Source (the DUT) signalled and gets no FR_Swap: it removes its terminations `gap` after the leading edge (None: never).
fn frs_resp(gap: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = frs_new_sink();
    let s = frs_frame(&t);
    let t0 = t.start(s);
    t.items.truncate(s + 1);
    match gap {
        Some(g) => {
            for pin in 0..2 {
                t.push_event(Event::Pin { t: t0 + g, side: Side::Dut, pin, d: PinDrive::open() });
            }
            t.t_end = t0 + g + 10 * MS;
        }
        None => t.t_end = t0 + 200 * MS,
    }
    t.rules()
}

pub fn neg_frs_response() -> BTreeSet<Rule> {
    frs_resp(None)
}

#[test]
fn frs_response_limits() {
    assert!(frs_resp(Some(50 * MS)).is_empty(), "tFRSResponse 50 ms");
    assert_eq!(frs_resp(Some(50 * MS - 1)), set(&[Rule::FrsResponse]));
    assert!(frs_resp(Some(65 * MS)).is_empty(), "tFRSResponse 50 ms + tInitiateErrorRecovery 15 ms");
    assert_eq!(frs_resp(Some(65 * MS + 1)), set(&[Rule::FrsResponse]));
}

pub fn neg_frs_unsolicited() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let at = t.t_end - 200 * MS;
    let f = t.dut_ctl(ctl::FR_SWAP, at);
    t.push_frame(f);
    t.rules()
}

/// UPD-E14 for FR_Swap: the DUT (the New Sink) answers the LP's FR_Swap `gap` after its GoodCRC.
fn frs_swap_response(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_sink();
    let sw = msg_idx(&t, Side::Lp, ctl::FR_SWAP);
    let gc = next_gc(&t, sw);
    let acc = after(&t, sw, Side::Dut, ctl::ACCEPT);
    let rd = t.find_event(t.end(gc), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rd));
    let cur = t.start(acc) as i64 - t.end(gc) as i64;
    t.shift_from(acc.min(rd), gap as i64 - cur);
    t.rules()
}

#[test]
fn fr_swap_response_limit() {
    assert!(frs_swap_response(15 * MS).is_empty(), "tReceiverResponse 15 ms");
    assert_eq!(frs_swap_response(15 * MS + 1), set(&[Rule::SwapResponse]));
}

/// UPD-E30 for the New Source of a Fast Role Swap: ErrorRecovery `gap` after the GoodCRC of the Accept.
fn frs_off_er(gap: Ps) -> BTreeSet<Rule> {
    let mut t = frs_new_source();
    let sw = msg_idx(&t, Side::Dut, ctl::FR_SWAP);
    let acc = after(&t, sw, Side::Lp, ctl::ACCEPT);
    let gc = next_gc(&t, acc);
    let t0 = t.end(gc);
    t.items.truncate(gc + 1);
    for pin in 0..2 {
        t.push_event(Event::Pin { t: t0 + gap, side: Side::Dut, pin, d: PinDrive::open() });
    }
    t.t_end = t0 + gap + 10 * MS;
    t.rules()
}

#[test]
fn frs_source_off_limits() {
    assert_eq!(frs_off_er(750 * MS), BTreeSet::new());
    assert_eq!(frs_off_er(750 * MS - 1), set(&[Rule::PsSourceOffTimeout]));
    assert!(frs_off_er(935 * MS).is_empty());
    assert_eq!(frs_off_er(935 * MS + 1), set(&[Rule::PsSourceOffTimeout]));
}
