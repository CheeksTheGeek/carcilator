// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negatives and limit tests of the rules added in the second lane: power role swap timers (`UPD-E28 .. E31`), Fast Role Swap (`UPD-F*`), Data_Reset (`UPD-D*`), PPS / EPR keep alive
//! and AVS (`UPD-K*`), Charge-Through VPD and the USB Type-C Bridge (`UPD-X*`), Alternate Mode (`UPD-A*`). Each negative changes one thing of a clean trace and has to be reported
//! by exactly its rule; each numeric limit is tested at picosecond resolution on both sides.
use super::common::*;
use super::pd::{lp, next_gc, set};
use std::collections::BTreeSet;
use usbpd::cc::{MS, PinDrive, Ps};
use usbpd::ev::{Event, Side};
use usbpd::msg::{Msg, ctl};
use usbpd::rules::Rule;

pub fn is_from(t: &Trace, i: usize, side: Side, ty: u8) -> bool {
    matches!(&t.items[i], Item::F(f) if f.side == side && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ty))
}

pub fn after(t: &Trace, from: usize, side: Side, ty: u8) -> usize {
    (from..t.items.len()).find(|&i| is_from(t, i, side, ty)).expect("no such frame")
}

// ---- E28 PrSwapStandby ----------------------------------------------------------------------------------------------------------------------------

/// The old Source (the DUT) sends its PS_RDY `ps_gap` after the GoodCRC of the Accept and has VBUS at vSafe0V `off_gap` after it.
fn prs_standby(off_gap: Ps, ps_gap: Ps) -> BTreeSet<Rule> {
    let mut t = prs(true);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let acc = after(&t, pr, Side::Dut, ctl::ACCEPT);
    let gc = next_gc(&t, acc);
    let ps = after(&t, acc, Side::Dut, ctl::PS_RDY);
    let off = t.find_event(t.end(gc), |e| matches!(e, Event::Vbus { side: Side::Dut, mv: 0, .. }));
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    t.shift_from(off, ps_gap as i64 - cur);
    let e = t.end(gc);
    t.set_event_time(off, e + off_gap);
    t.rules()
}

pub fn neg_prs_standby() -> BTreeSet<Rule> {
    prs_standby(675 * MS + 1, 690 * MS)
}

#[test]
fn prs_standby_limit() {
    assert!(prs_standby(675 * MS, 690 * MS).is_empty(), "tSrcTransition 25 ms + tSrcSwapStdby 650 ms");
    assert_eq!(prs_standby(675 * MS + 1, 690 * MS), set(&[Rule::PrSwapStandby]));
}

// ---- E29 PrSwapRpToRd -----------------------------------------------------------------------------------------------------------------------------

fn prs_rd_at(delta: i64) -> BTreeSet<Rule> {
    let mut t = prs(true);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let acc = after(&t, pr, Side::Dut, ctl::ACCEPT);
    let ps = after(&t, acc, Side::Dut, ctl::PS_RDY);
    let rd = t.find_event(t.end(acc), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rd));
    let s = t.start(ps) as i64;
    t.set_event_time(rd, (s + delta) as Ps);
    t.rules()
}

pub fn neg_prs_rp_to_rd() -> BTreeSet<Rule> {
    prs_rd_at(1)
}

#[test]
fn prs_rp_to_rd_limit() {
    assert!(prs_rd_at(0).is_empty(), "Rd at the first bit of the PS_RDY");
    assert!(prs_rd_at(-1_000_000).is_empty());
    assert_eq!(prs_rd_at(1), set(&[Rule::PrSwapRpToRd]));
}

// ---- E30 / E31 error recovery of the PSSourceOff / PSSourceOn timers ---------------------------------------------------------------------------------

/// Cut the trace after item `gc_i` and let the DUT remove its terminations `gap` after it (None: it never does; the trace then runs 1.1 s).
fn er_trace(mut t: Trace, gc_i: usize, gap: Option<Ps>) -> BTreeSet<Rule> {
    let t0 = t.end(gc_i);
    t.items.truncate(gc_i + 1);
    match gap {
        Some(g) => {
            for pin in 0..2 {
                t.push_event(Event::Pin { t: t0 + g, side: Side::Dut, pin, d: PinDrive::open() });
            }
            t.t_end = t0 + g + 10 * MS;
        }
        None => t.t_end = t0 + 1100 * MS,
    }
    t.rules()
}

fn off_er(gap: Option<Ps>) -> BTreeSet<Rule> {
    let t = prs(false);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let acc = after(&t, pr, Side::Dut, ctl::ACCEPT);
    let gc = next_gc(&t, acc);
    er_trace(t, gc, gap)
}

fn on_er(gap: Option<Ps>) -> BTreeSet<Rule> {
    let t = prs(true);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let acc = after(&t, pr, Side::Dut, ctl::ACCEPT);
    let ps = after(&t, acc, Side::Dut, ctl::PS_RDY);
    let gc = next_gc(&t, ps);
    er_trace(t, gc, gap)
}

pub fn neg_ps_source_off() -> BTreeSet<Rule> {
    off_er(None)
}

pub fn neg_ps_source_on() -> BTreeSet<Rule> {
    on_er(None)
}

#[test]
fn ps_source_off_limits() {
    assert!(off_er(Some(750 * MS)).is_empty(), "tPSSourceOff min 750 ms");
    assert_eq!(off_er(Some(750 * MS - 1)), set(&[Rule::PsSourceOffTimeout]));
    assert!(off_er(Some(935 * MS)).is_empty(), "tPSSourceOff max 920 ms + tInitiateErrorRecovery 15 ms");
    assert_eq!(off_er(Some(935 * MS + 1)), set(&[Rule::PsSourceOffTimeout]));
}

#[test]
fn ps_source_on_limits() {
    assert!(on_er(Some(390 * MS)).is_empty(), "tPSSourceOn min 390 ms");
    assert_eq!(on_er(Some(390 * MS - 1)), set(&[Rule::PsSourceOnTimeout]));
    assert!(on_er(Some(495 * MS)).is_empty(), "tPSSourceOn max 480 ms + tInitiateErrorRecovery 15 ms");
    assert_eq!(on_er(Some(495 * MS + 1)), set(&[Rule::PsSourceOnTimeout]));
}
