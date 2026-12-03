// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data_Reset rules (`UPD-D1 .. UPD-D8`): one negative per rule and both sides of every numeric limit at picosecond resolution.
use super::common::*;
use super::ext::{after, is_from};
use super::pd::{next_gc, set};
use std::collections::BTreeSet;
use usbpd::cc::{MS, PinDrive, Ps};
use usbpd::ev::{Event, Side};
use usbpd::msg::ctl;
use usbpd::node::Act;
use usbpd::rules::Rule;

/// The DUT (a Source, the DFP and VCONN Source) starts the Data Reset.
fn dr_dut_init() -> Trace {
    Setup { dut_script: vec![at(100, Act::DataReset)], ..Setup::src(vec![], 1500) }.trace()
}

/// The LP starts it, the DUT (a Source, the DFP and VCONN Source) answers.
fn dr_dut_resp() -> Trace {
    Setup::src(vec![at(100, Act::DataReset)], 1500).trace()
}

/// The DUT (a Sink, the UFP) became the VCONN Source with a VCONN_Swap and the DFP starts the Data Reset.
fn dr_dut_ufp_holder() -> Trace {
    Setup::snk(vec![at(100, Act::VconnSwap), at(800, Act::DataReset)], vec![], 2200).trace()
}

/// The LP (a Sink, the UFP) became the VCONN Source; the DUT (the DFP) starts the Data Reset.
fn dr_dut_dfp_nonholder() -> Trace {
    Setup { dut_script: vec![at(100, Act::VconnSwap), at(800, Act::DataReset)], ..Setup::src(vec![], 2200) }.trace()
}

/// The DUT (a Sink, the UFP) is the partner of the DFP that starts the Data Reset.
fn dr_dut_ufp() -> Trace {
    Setup::snk(vec![at(100, Act::DataReset)], vec![], 1500).trace()
}

fn msg_idx(t: &Trace, side: Side, ty: u8) -> usize {
    (0..t.items.len()).find(|&i| is_from(t, i, side, ty)).unwrap_or_else(|| panic!("no message {ty} of {side:?}"))
}

fn vconn_idx(t: &Trace, side: Side, on: bool, after_t: Ps) -> usize {
    t.find_event(after_t, |e| matches!(e, Event::Vconn { side: s, on: o, .. } if *s == side && *o == on))
}

/// UPD-D1: the DUT answers the LP's Data_Reset `gap` after its GoodCRC.
fn dr_response(gap: Ps) -> BTreeSet<Rule> {
    let mut t = dr_dut_resp();
    let req = msg_idx(&t, Side::Lp, ctl::DATA_RESET);
    let gc = next_gc(&t, req);
    let acc = after(&t, req, Side::Dut, ctl::ACCEPT);
    let cur = t.start(acc) as i64 - t.end(gc) as i64;
    t.shift_from(acc, gap as i64 - cur);
    t.rules()
}

pub fn neg_dr_response() -> BTreeSet<Rule> {
    dr_response(15 * MS + 1)
}

#[test]
fn dr_response_limit() {
    assert!(dr_response(15 * MS).is_empty(), "tReceiverResponse 15 ms");
    assert_eq!(dr_response(15 * MS + 1), set(&[Rule::DataResetResponse]));
}

/// The GoodCRC end of the Accept of the Data_Reset that starts the process (the DUT initiates: the LP's Accept, the DUT's GoodCRC).
fn t0_init(t: &Trace) -> Ps {
    let req = msg_idx(t, Side::Dut, ctl::DATA_RESET);
    let acc = after(t, req, Side::Lp, ctl::ACCEPT);
    t.end(next_gc(t, acc))
}

/// UPD-D2 / D3 / D4 on the DFP that supplies VCONN itself: VCONN off `off` after the Accept, back `back` after the drop.
fn dr_cycle(off: Ps, back: Ps) -> BTreeSet<Rule> {
    let mut t = dr_dut_init();
    let t0 = t0_init(&t);
    let i = vconn_idx(&t, Side::Dut, false, t0);
    t.set_event_time(i, t0 + off);
    let j = vconn_idx(&t, Side::Dut, true, t0 + 1);
    t.set_event_time(j, t0 + off + back);
    t.rules()
}

pub fn neg_dr_zero() -> BTreeSet<Rule> {
    dr_cycle(125 * MS + 1, 15 * MS)
}

pub fn neg_dr_reapplied() -> BTreeSet<Rule> {
    dr_cycle(20 * MS, 10 * MS - 1)
}

pub fn neg_dr_cycle() -> BTreeSet<Rule> {
    dr_cycle(20 * MS, 25 * MS + 1)
}

#[test]
fn dr_vconn_limits() {
    assert!(dr_cycle(125 * MS, 15 * MS).is_empty(), "tVCONNZero 125 ms");
    assert_eq!(dr_cycle(125 * MS + 1, 15 * MS), set(&[Rule::DataResetVconnZero]));
    assert!(dr_cycle(20 * MS, 10 * MS).is_empty(), "tVCONNReapplied 10 ms");
    assert_eq!(dr_cycle(20 * MS, 10 * MS - 1), set(&[Rule::DataResetVconnReapplied]));
    assert!(dr_cycle(20 * MS, 25 * MS).is_empty(), "tVCONNPowerCycle 25 ms");
    assert_eq!(dr_cycle(20 * MS, 25 * MS + 1), set(&[Rule::DataResetVconnCycle]));
}

/// UPD-D3 / D4 of the DFP that does not supply VCONN: it reapplies VCONN `back` after the GoodCRC of the UFP's PS_RDY.
fn dr_cycle_nonholder(back: Ps) -> BTreeSet<Rule> {
    let mut t = dr_dut_dfp_nonholder();
    let dr = msg_idx(&t, Side::Dut, ctl::DATA_RESET);
    let ps = after(&t, dr, Side::Lp, ctl::PS_RDY);
    let gc = next_gc(&t, ps);
    let on = vconn_idx(&t, Side::Dut, true, t.end(ps));
    let e = t.end(gc);
    t.set_event_time(on, e + back);
    t.rules()
}

#[test]
fn dr_cycle_nonholder_limits() {
    assert!(dr_cycle_nonholder(10 * MS).is_empty(), "tVCONNReapplied 10 ms from the GoodCRC of the PS_RDY");
    assert_eq!(dr_cycle_nonholder(10 * MS - 1), set(&[Rule::DataResetVconnReapplied]));
    assert!(dr_cycle_nonholder(25 * MS).is_empty(), "tVCONNPowerCycle 25 ms from the GoodCRC of the PS_RDY");
    assert_eq!(dr_cycle_nonholder(25 * MS + 1), set(&[Rule::DataResetVconnCycle]));
}

/// UPD-D5: the UFP (the DUT, the VCONN Source) turns VCONN off `delta` after the first bit of its PS_RDY.
fn dr_ps_rdy(delta: i64) -> BTreeSet<Rule> {
    let mut t = dr_dut_ufp_holder();
    let dr = msg_idx(&t, Side::Lp, ctl::DATA_RESET);
    let ps = after(&t, dr, Side::Dut, ctl::PS_RDY);
    let off = vconn_idx(&t, Side::Dut, false, t.end(dr));
    let s = t.start(ps) as i64;
    t.set_event_time(off, (s + delta) as Ps);
    t.rules()
}

pub fn neg_dr_ps_rdy() -> BTreeSet<Rule> {
    dr_ps_rdy(1)
}

#[test]
fn dr_ps_rdy_limit() {
    assert!(dr_ps_rdy(0).is_empty(), "VCONN off at the first bit of the PS_RDY");
    assert_eq!(dr_ps_rdy(1), set(&[Rule::DataResetPsRdy]));
}

/// UPD-D6: the DFP (the DUT) sends Data_Reset_Complete `gap` after the GoodCRC of the Accept.
fn dr_complete(gap: Ps) -> BTreeSet<Rule> {
    let mut t = dr_dut_init();
    let t0 = t0_init(&t);
    let c = msg_idx(&t, Side::Dut, ctl::DATA_RESET_COMPLETE);
    let cur = t.start(c) as i64 - t0 as i64;
    t.shift_from(c, gap as i64 - cur);
    t.rules()
}

pub fn neg_dr_complete() -> BTreeSet<Rule> {
    dr_complete(250 * MS + 1)
}

#[test]
fn dr_complete_limits() {
    assert!(dr_complete(200 * MS).is_empty(), "tDataReset min 200 ms");
    assert_eq!(dr_complete(200 * MS - 1), set(&[Rule::DataResetComplete]));
    assert!(dr_complete(250 * MS).is_empty(), "tDataReset max 250 ms");
    assert_eq!(dr_complete(250 * MS + 1), set(&[Rule::DataResetComplete]));
}

/// UPD-D7: the DFP (the DUT) never sends Data_Reset_Complete and removes its terminations `gap` after the Accept (None: never).
fn dr_fail_dfp(gap: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = dr_dut_init();
    let t0 = t0_init(&t);
    let c = msg_idx(&t, Side::Dut, ctl::DATA_RESET_COMPLETE);
    let gc = next_gc(&t, c);
    t.remove(gc);
    t.remove(c);
    match gap {
        Some(g) => {
            for pin in 0..2 {
                t.push_event(Event::Pin { t: t0 + g, side: Side::Dut, pin, d: PinDrive::open() });
            }
            t.t_end = t0 + g + 10 * MS;
        }
        None => t.t_end = t0 + 600 * MS,
    }
    t.rules()
}

pub fn neg_dr_fail_dfp() -> BTreeSet<Rule> {
    dr_fail_dfp(None)
}

#[test]
fn dr_fail_dfp_limits() {
    assert!(dr_fail_dfp(Some(300 * MS)).is_empty(), "tDataResetFail min 300 ms");
    assert_eq!(dr_fail_dfp(Some(300 * MS - 1)), set(&[Rule::DataResetFailDfp]));
    assert!(dr_fail_dfp(Some(415 * MS)).is_empty(), "tDataResetFail max 400 ms + tInitiateErrorRecovery 15 ms");
    assert_eq!(dr_fail_dfp(Some(415 * MS + 1)), set(&[Rule::DataResetFailDfp]));
}

/// UPD-D8: the UFP (the DUT) gets no Data_Reset_Complete and removes its terminations `gap` after the Accept (None: never).
fn dr_fail_ufp(gap: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = dr_dut_ufp();
    let req = msg_idx(&t, Side::Lp, ctl::DATA_RESET);
    let acc = after(&t, req, Side::Dut, ctl::ACCEPT);
    let t0 = t.end(next_gc(&t, acc));
    let c = msg_idx(&t, Side::Lp, ctl::DATA_RESET_COMPLETE);
    let gc = next_gc(&t, c);
    t.remove(gc);
    t.remove(c);
    match gap {
        Some(g) => {
            for pin in 0..2 {
                t.push_event(Event::Pin { t: t0 + g, side: Side::Dut, pin, d: PinDrive::open() });
            }
            t.t_end = t0 + g + 10 * MS;
        }
        None => t.t_end = t0 + 700 * MS,
    }
    t.rules()
}

pub fn neg_dr_fail_ufp() -> BTreeSet<Rule> {
    dr_fail_ufp(None)
}

#[test]
fn dr_fail_ufp_limits() {
    assert!(dr_fail_ufp(Some(450 * MS)).is_empty(), "tDataResetFailUFP min 450 ms");
    assert_eq!(dr_fail_ufp(Some(450 * MS - 1)), set(&[Rule::DataResetFailUfp]));
    assert!(dr_fail_ufp(Some(565 * MS)).is_empty(), "tDataResetFailUFP max 550 ms + tInitiateErrorRecovery 15 ms");
    assert_eq!(dr_fail_ufp(Some(565 * MS + 1)), set(&[Rule::DataResetFailUfp]));
}
