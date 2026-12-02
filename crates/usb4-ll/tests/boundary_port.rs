// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Pins on the Port's timer and state code (`port/train.rs`, `asym.rs`, `rxc.rs`, `rec.rs`, `clx4.rs`) that no rule test reaches by itself: the conditions that gate a flow
//! (a flow does not start when the Link is in the wrong state), the magnitude of every injected defect (a fault run is caught by its rule for any magnitude beyond the limit, so
//! the magnitude is pinned here), and the exact instants of the Port's own timers. They were written for the survivors of `tools/usb4-ll/mutate_port.py`
//! (docs/ref/usb4-ll/mutation-report.md).
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::skew::SkewLine;
use usb4_ll::t::*;

fn g4_cfgs(tscale: u64) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(tscale);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.cable_gen3 = true;
        c.cable_asym = true;
        c.asym3tx = true;
        c.asym3rx = true;
        c.lanes = 2;
    }
    (a, b)
}

fn g3_cfgs(tscale: u64) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(tscale);
    for c in [&mut a, &mut b] {
        c.lanes = 2;
        c.rsfec3 = true;
        c.rsfec2 = true;
    }
    a.ll.lane_bonding = true;
    (a, b)
}

fn up(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    n > 0 && (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

// ---- asymmetric transitions start only on a Gen 4 Link that is in CL0 and not in a recovery ------------------------------------------------------------------

#[test]
fn a_gen_3_link_never_starts_an_asymmetric_transition() {
    let (mut a, b) = g3_cfgs(20);
    a.asym3tx = true;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.a.cfg.ll.target_asym = 2;
    p.a.cfg.ll.start_asym_flow = true;
    p.run_until(|_| false, 200 * US);
    assert_eq!(p.a.asym_st, usb4_ll::port::AsymSt::None);
    assert_eq!(p.a.asym_done, 0);
    assert!(p.a.cfg.ll.start_asym_flow, "the request stays pending");
}

#[test]
fn a_gen_4_link_does_not_start_an_asymmetric_transition_during_a_link_recovery() {
    let (a, b) = g4_cfgs(5);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    p.a.initiate_recovery();
    assert!(p.a.rec.is_some());
    p.a.cfg.ll.target_asym = 2;
    p.a.cfg.ll.start_asym_flow = true;
    p.run_until(|_| false, 3 * US);
    assert_eq!(p.a.asym_st, usb4_ll::port::AsymSt::None, "no transition while the recovery runs");
}

// ---- Link Recovery: the conditions of `initiate_recovery` ---------------------------------------------------------------------------------------------------

#[test]
fn a_recovery_is_not_started_at_gen_3_and_not_twice() {
    let (a, b) = g3_cfgs(20);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 50 * US);
    p.a.initiate_recovery();
    p.run_until(|_| false, 100 * US);
    assert!(p.a.rec.is_none(), "Link Recovery is a Gen 4 flow");
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "no ELT_Recovery at Gen 3 (U4L-R3)\n{}", p.violations());
    // Gen 4: a second request while the recovery runs sends no second ELT_Recovery
    let (a, b) = g4_cfgs(5);
    let mut q = Pair::new(a, b);
    assert!(q.run_until(up, 100 * MS), "{}", q.dump());
    q.run_until(|_| false, 100 * US);
    let sent = q.a.sb.sent;
    q.a.initiate_recovery();
    q.a.initiate_recovery();
    q.run_until(|_| false, 60 * US);
    assert_eq!(q.a.sb.sent - sent, 1, "one ELT_Recovery");
}

// ---- Gen 4 has no tTrainingAbort of its own (the timers of 4.2.1.3.3 run at Gen 2 / Gen 3, defined here) ---------------------------------------------------------

#[test]
fn a_gen_4_port_whose_partner_never_sends_lanes_does_not_disconnect_at_ttrainingabort() {
    let (a, b) = g4_cfgs(20);
    let mut p = Pair::new(a, b);
    // the partner's lanes stay in electrical idle: Port A waits in Training
    p.tap = Some(Box::new(|_, d, pins| {
        if d == 1 {
            for l in 0..3 {
                pins.lane[l] = Word::EI;
            }
        }
    }));
    // tTrainingAbort1 (1 s) is 50 ms at time scale 20
    p.run_until(|_| false, 70 * MS);
    assert_eq!(p.a.disconnects, 0, "{}", p.dump());
    assert_eq!(p.a.lane[0].st, AdapterState::Training);
}

// ---- the magnitude of the injected transmit skew and the small de-skew buffer ------------------------------------------------------------------------------

#[test]
fn the_transmit_skew_fault_delays_lanes_1_and_2_by_33_ns_rounded_up_to_the_line_unit() {
    for (g4, tick) in [(true, 1094u64), (false, 6600)] {
        let (mut a, mut b) = if g4 { g4_cfgs(20) } else { g3_cfgs(20) };
        a.fault = fault::TX_SKEW;
        b.fault = 0;
        let mut p = Pair::new(a, b);
        assert!(p.run_until(up, 100 * MS), "g4 {g4}\n{}", p.dump());
        p.run_until(|_| false, 100 * US);
        assert_eq!(p.b.max_skew_ps, (33 * NS).div_ceil(tick) * tick, "g4 {g4}");
    }
}

#[test]
fn the_small_deskew_buffer_fault_is_20_ns() {
    // Gen 4 line unit 1094 ps: 18 units are 19.7 ns (inside 20 ns), 19 units are 20.8 ns (beyond it)
    for (units, dbe) in [(18usize, false), (19, true)] {
        let (a, mut b) = g4_cfgs(5);
        b.fault = fault::DESKEW_SMALL;
        let mut p = Pair::new(a, b);
        p.skew[0] = SkewLine::new([0, units, units]);
        p.run_until(|p| p.b.dbe_count > 0 || up(p), 20 * MS);
        p.run_until(|_| false, 200 * US);
        assert_eq!(p.b.dbe_count > 0, dbe, "{units} units of skew\n{}", p.dump());
    }
}

// ---- Link Recovery timers: the injected error delay and the response / transmitter-off times -------------------------------------------------------------------

fn log_time(p: &usb4_ll::port::Port, what: &str) -> Option<u64> {
    p.log.iter().find(|(_, m)| m.contains(what)).map(|(t, _)| *t)
}

#[test]
fn a_slow_error_reaction_starts_the_recovery_200_us_after_the_error() {
    let (mut a, b) = g4_cfgs(5);
    a.fault = fault::REC_ERR_SLOW;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    let t0 = p.t;
    p.a.rx_inject = true;
    p.run_until(|p| p.a.rec.is_some(), 2 * MS);
    let t1 = log_time(&p.a, "Link Recovery initiated").expect("recovery started");
    let dt = t1 - t0;
    assert!(dt >= 200 * US && dt < 200 * US + 600 * NS, "{dt} ps");
}

#[test]
fn the_recovery_responder_answers_after_10_us_and_turns_off_20_us_after_the_partners_elt() {
    let (a, b) = g4_cfgs(5);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    p.a.initiate_recovery();
    p.run_until(|p| log_time(&p.b, "transmitters off").is_some() && log_time(&p.a, "transmitters off").is_some(), 2 * MS);
    let rx = log_time(&p.b, "ELT_Recovery rx").expect("B received the ELT_Recovery");
    let off_b = log_time(&p.b, "transmitters off").unwrap();
    assert!(off_b - rx >= 20 * US && off_b - rx < 20 * US + 2 * NS, "tRecoveryTxOff of the responder: {} ps", off_b - rx);
    let off_a = log_time(&p.a, "transmitters off").unwrap();
    // A's transmitters go off 20 us after B's ELT_Recovery arrived; B sent it 10 us after it received A's
    let elt = off_a - 20 * US - rx - 10 * US;
    assert!(elt > 0 && elt < 200 * US, "{elt}");
    assert!(off_a > off_b, "A (the initiator) turns off after B");
}

// ---- asymmetric transitions: when they start, and the TxFFE register mapping they leave behind ---------------------------------------------------------------

fn asym_pair() -> Pair {
    let (a, b) = g4_cfgs(20);
    Pair::new(a, b)
}

#[test]
fn an_asymmetric_transition_needs_the_request_and_all_lanes_up() {
    // no request: a target alone starts nothing
    let mut p = asym_pair();
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.a.cfg.ll.target_asym = 2;
    p.b.cfg.ll.target_asym = 1;
    p.run_until(|_| false, 300 * US);
    assert_eq!(p.a.asym_st, usb4_ll::port::AsymSt::None);
    assert_eq!(p.a.asym_done, 0);
    // a request while the lanes are still in Training waits
    let mut q = asym_pair();
    assert!(q.run_until(|q| q.a.phase == usb4_ll::port::Phase::Lanes && q.a.lane[0].st == AdapterState::Training, 100 * MS), "{}", q.dump());
    q.a.cfg.ll.target_asym = 2;
    q.b.cfg.ll.target_asym = 1;
    q.a.cfg.ll.start_asym_flow = true;
    q.run_until(|_| false, 2 * US);
    assert_eq!(q.a.asym_st, usb4_ll::port::AsymSt::None, "the lanes are not up yet");
    assert!(q.a.cfg.ll.start_asym_flow, "the request stays pending");
}

#[test]
fn the_txffe_register_mapping_follows_the_asymmetric_state() {
    use usb4_ll::sb::Map14;
    let mut p = asym_pair();
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    let go = |p: &mut Pair, a_initiates: bool, to: u8| {
        let (i, r) = if a_initiates { (&mut p.a, &mut p.b) } else { (&mut p.b, &mut p.a) };
        i.cfg.ll.target_asym = to;
        r.cfg.ll.target_asym = if to == 2 { 1 } else { 0 };
        i.cfg.ll.start_asym_flow = true;
        let (da, db) = (p.a.asym_done, p.b.asym_done);
        assert!(p.run_until(|p| p.a.asym_done > da && p.b.asym_done > db, 12 * MS), "no transition to {to}\n{}", p.dump());
        p.run_until(|_| false, 20 * US);
    };
    assert_eq!((p.a.regs.map14, p.b.regs.map14), (Map14::Symmetric, Map14::Symmetric));
    go(&mut p, true, 2);
    assert_eq!((p.a.regs.map14, p.b.regs.map14), (Map14::ThreeRx, Map14::ThreeTx));
    go(&mut p, false, 0);
    assert_eq!((p.a.regs.map14, p.b.regs.map14), (Map14::Symmetric, Map14::Symmetric));
    go(&mut p, false, 2);
    assert_eq!((p.a.regs.map14, p.b.regs.map14), (Map14::ThreeTx, Map14::ThreeRx));
}

// ---- a CLx exit is no Link Recovery -----------------------------------------------------------------------------------------------------------------

#[test]
fn a_gen_4_clx_exit_is_not_counted_as_a_link_recovery() {
    let (mut a, mut b) = g4_cfgs(20);
    for c in [&mut a, &mut b] {
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = true;
        c.ll.cl0s_enable = true;
    }
    a.clx_delay = Some(20 * US);
    b.clx_delay = Some(25 * US);
    a.clx_exit_delay = Some(80 * US);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && up(p), 20 * MS), "{}", p.dump());
    assert_eq!((p.a.recoveries, p.b.recoveries), (0, 0));
}

// ---- Gen 4 CLx timers at their exact instants (delays that are whole line units, so `>=` and `>` differ) -------------------------------------------------------

const U: u64 = 1094;

#[test]
fn the_gen_4_cl0s_exit_starts_exactly_when_its_delay_elapsed() {
    // CL0s (TX) at A, exit delay of 27422 units (30.0 us): the LFPS of the exit comes in the very unit the delay ends
    let d1 = 18_282 * U;
    let d2 = 27_422 * U;
    let mut p = common::gen4_lp(Some(d1), Some(d2), None, 0, 0);
    assert!(p.run_until(|p| log_time(&p.a, "CL0s exit: LFPS").is_some(), 14 * MS), "{}", p.dump());
    let since = log_time(&p.a, "CL0s (TX) entered").unwrap();
    let t_cl0 = p.a.log.iter().find(|(_, m)| m.contains("gen4 lane 0 CL0")).unwrap().0;
    let entry = p.a.log.iter().find(|(_, m)| m.contains("entry: CL_OFF sent")).unwrap().0;
    assert_eq!(entry - t_cl0, d1, "the entry starts exactly one entry delay after CL0");
    assert_eq!(log_time(&p.a, "CL0s exit: LFPS").unwrap() - since, d2, "the exit starts exactly one exit delay after the transmitters went off");
}

#[test]
fn the_cl0s_rx_port_enters_cl1_exactly_one_delay_after_cl0s_and_exits_exactly_one_delay_after_cl1() {
    let d1 = 4_570 * U; // 5.0 us
    let d3 = 18_282 * U; // 20.0 us
    let d2 = 73_126 * U; // 80.0 us
    let mut p = common::gen4_lp(Some(d1), Some(d2), Some(d3), 0, 0);
    assert!(p.run_until(|p| log_time(&p.a, "CLx exit (internal)").is_some(), 14 * MS), "{}", p.dump());
    let rx_in = log_time(&p.b, "CL0s (RX) entered").unwrap();
    let b_entry = p.b.log.iter().find(|(_, m)| m.contains("entry: CL_OFF sent")).unwrap().0;
    assert_eq!(b_entry - rx_in, d3, "CL0s (RX) to CL1 / CL2 after one entry delay");
    let low = p.a.log.iter().find(|(_, m)| m.contains(" entered") && (m.contains("CL1") || m.contains("CL2")) && !m.contains("CL0s")).unwrap().0;
    assert_eq!(log_time(&p.a, "CLx exit (internal)").unwrap() - low, d2, "the exit from CL1 / CL2 one exit delay after it was entered");
}

#[test]
fn the_early_lfps_defect_starts_the_cl0s_exit_100_ns_after_the_transmitters_went_off() {
    let mut p = common::gen4_lp(Some(20 * US), Some(0), None, fault::CL0S_LFPS_EARLY, 0);
    assert!(p.run_until(|p| log_time(&p.a, "CL0s exit: LFPS").is_some(), 14 * MS), "{}", p.dump());
    let since = log_time(&p.a, "CL0s (TX) entered").unwrap();
    let dt = log_time(&p.a, "CL0s exit: LFPS").unwrap() - since;
    // 100 ns is 92 units of 1094 ps (100.6 ns): the first unit that is at least 100 ns after
    assert_eq!(dt, 92 * U, "{dt} ps");
}

// ---- the CLx state a Link ends in: the lower of the two willingnesses, and the Adapter state that goes with it ------------------------------------------------------

fn clx_pair(a_cl2: bool, b_cl2: bool) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.lanes = 2;
        c.ll.cl1_enable = true;
        c.ll.cl0s_enable = true;
    }
    a.ll.cl2_enable = a_cl2;
    b.ll.cl2_enable = b_cl2;
    a.clx_delay = Some(20 * US);
    b.clx_delay = Some(25 * US);
    Pair::new(a, b)
}

#[test]
fn the_link_enters_the_lower_clx_state_of_the_two_and_the_adapters_follow() {
    for (a2, b2, kind) in [(true, false, 1u8), (false, true, 1), (true, true, 2), (false, false, 1)] {
        let mut p = clx_pair(a2, b2);
        assert!(p.run_until(|p| matches!(p.a.c4, usb4_ll::port::C4St::Low { .. }) && matches!(p.b.c4, usb4_ll::port::C4St::Low { .. }), 14 * MS), "{a2} {b2}\n{}", p.dump());
        let st = if kind == 2 { AdapterState::Cl2 } else { AdapterState::Cl1 };
        for (n, port) in [("A", &p.a), ("B", &p.b)] {
            assert!(matches!(port.c4, usb4_ll::port::C4St::Low { kind: k, .. } if k == kind), "{n} {a2} {b2}: {:?}", port.c4);
            assert_eq!((port.lane[0].st, port.lane[1].st), (st, st), "{n} {a2} {b2}");
        }
    }
}

// ---- the LFPS of a CL0s exit: whole cycles, and the injected delay of the defect X0S_LFPS_LATE -----------------------------------------------------------------

/// The length in line units of the LFPS burst of Port A's lane 0 in a CL0s exit (the second burst of the run: the first is the handshake of Lane Initialization).
fn lfps_burst(fault_a: u32) -> u64 {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen: Rc<RefCell<(u64, Vec<u64>)>> = Rc::new(RefCell::new((0, Vec::new())));
    let s2 = seen.clone();
    let mut p = common::gen4_lp(Some(20 * US), Some(0), None, fault_a, 0);
    p.tap = Some(Box::new(move |_, d, pins| {
        if d == 0 {
            let mut s = s2.borrow_mut();
            if pins.lane[0].kind == Kind::Lfps {
                s.0 += 1;
            } else if s.0 > 0 {
                let n = s.0;
                s.1.push(n);
                s.0 = 0;
            }
        }
    }));
    assert!(p.run_until(|_| seen.borrow().1.len() >= 2, 14 * MS), "{}", p.dump());
    let n = seen.borrow().1[1];
    n
}

#[test]
fn the_cl0s_exit_lfps_is_whole_cycles_and_the_late_defect_adds_5_us() {
    let clean = lfps_burst(0);
    let late = lfps_burst(fault::X0S_LFPS_LATE);
    assert_eq!(clean % 36, 0, "whole LFPS cycles of 36 units: {clean}");
    assert_eq!(late % 36, 0, "whole LFPS cycles of 36 units: {late}");
    let extra = (late - clean) * U;
    assert!(extra >= 5 * US - 40 * NS && extra <= 5 * US + 80 * NS, "{extra} ps");
}
