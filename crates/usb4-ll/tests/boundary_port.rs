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
    seen.borrow().1[1]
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

// ---- the Port's own warm-up, response and watchdog times at Gen 4 -----------------------------------------------------------------------------------------------

#[test]
fn a_cl1_cl2_exit_is_answered_after_the_port_defined_warm_up_10_us_and_100_us() {
    use std::cell::RefCell;
    use std::rc::Rc;
    for (cl2, w) in [(false, 10 * US), (true, 100 * US)] {
        let mut p = clx_pair(cl2, cl2);
        p.a.cfg.clx_exit_delay = Some(80 * US);
        let starts: Rc<RefCell<(bool, Vec<u64>)>> = Rc::new(RefCell::new((false, Vec::new())));
        let s2 = starts.clone();
        p.tap = Some(Box::new(move |t, d, pins| {
            if d == 1 {
                let mut s = s2.borrow_mut();
                let on = pins.lane[0].kind == Kind::Lfps;
                if on && !s.0 {
                    s.1.push(t);
                }
                s.0 = on;
            }
        }));
        assert!(p.run_until(|p| log_time(&p.b, "CLx exit (LFPS)").is_some() && starts.borrow().1.iter().any(|&t| t > log_time(&p.b, "CLx exit (LFPS)").unwrap()), 20 * MS), "{}", p.dump());
        let tx = log_time(&p.b, "CLx exit (LFPS)").unwrap();
        let first = *starts.borrow().1.iter().find(|&&t| t > tx).unwrap();
        assert!(first - tx >= w && first - tx <= w + 2 * U, "CL2 {cl2}: {} ps", first - tx);
    }
}

#[test]
fn a_slow_cl0s_responder_answers_20_us_late() {
    let burst = |fb: u32| {
        let mut p = common::gen4_lp(Some(20 * US), Some(0), None, 0, fb);
        assert!(p.run_until(|p| log_time(&p.a, "CL0s exit: TS1").is_some(), 14 * MS), "{}", p.dump());
        log_time(&p.a, "CL0s exit: TS1").unwrap() - log_time(&p.a, "CL0s exit: LFPS").unwrap()
    };
    let clean = burst(0);
    let slow = burst(fault::X0S_RESP_SLOW);
    let extra = slow - clean;
    // the Phase 00t that the clean responder sends within 0.5 us of the LFPS comes 20 us after the LFPS instead
    assert!(extra >= 19 * US && extra <= 19_900 * NS, "{extra} ps");
}

#[test]
fn the_gen_4_exit_watchdog_runs_the_recovery_after_the_training_error_time_or_disconnects_after_tabort2() {
    // A exits CL1 / CL2 by itself; B's fault `fb` stalls its side of the exit, so A's watchdog is the one that runs
    let stalled = |recovery: bool, fa: u32, fb: u32, run: u64| {
        let (mut a, mut b) = g4_cfgs(20);
        for c in [&mut a, &mut b] {
            c.ll.cl1_enable = true;
            c.ll.cl2_enable = true;
            c.ll.enable_gen4_recovery = recovery;
        }
        a.clx_delay = Some(20 * US);
        b.clx_delay = Some(25 * US);
        a.clx_exit_delay = Some(80 * US);
        a.fault = fa;
        b.fault = fb;
        let mut p = Pair::new(a, b);
        p.run_until(|p| p.a.disconnects > 0 || log_time(&p.a, "Link Recovery initiated (exit timeout)").is_some(), run);
        p
    };
    // an exit that works is never cut by either watchdog
    let ok = stalled(false, 0, 0, 14 * MS);
    assert_eq!(ok.a.disconnects + ok.b.disconnects, 0, "{}", ok.dump());
    // recovery enabled: A starts the Link Recovery tTrainingError after the exit began (490 us; the defect TE_EARLY: 300 us)
    for (fa, want) in [(0u32, 490 * US), (fault::TE_EARLY, 300 * US)] {
        let p = stalled(true, fa, fault::EXIT_STALL, 14 * MS);
        let t_exit = log_time(&p.a, "CLx exit (internal)").unwrap();
        let t_rec = log_time(&p.a, "Link Recovery initiated (exit timeout)").unwrap_or_else(|| panic!("{}", p.dump()));
        assert!(t_rec - t_exit >= want && t_rec - t_exit <= want + 2 * U, "fault {fa}: {} ps", t_rec - t_exit);
    }
    // recovery disabled: tTrainingAbort2 (100 ms, 5 ms at time scale 20) ends in a Disconnect; the defect NO_ABORT never disconnects
    let d = stalled(false, 0, fault::EXIT_STALL, 14 * MS);
    assert!(d.a.disconnects > 0, "{}", d.dump());
    let t_exit = log_time(&d.a, "CLx exit (internal)").unwrap();
    let t_abort = log_time(&d.a, "tTrainingAbort2 expired").unwrap();
    assert!(t_abort - t_exit >= 5 * MS && t_abort - t_exit <= 5 * MS + 2 * U, "{} ps", t_abort - t_exit);
    let n = stalled(false, fault::NO_ABORT, fault::EXIT_STALL, 14 * MS);
    assert_eq!(n.a.disconnects, 0);
}

// ---- SET_RX_COMPLIANCE: the LFPS bypass and the Receiver State, one input at a time ---------------------------------------------------------------------------

fn rxc_meta(tx: u8) -> u32 {
    usb4_ll::port::rxc::RxcMeta { port: 0, adapter: 0, tx_state: tx, clock_switch: false }.to_dw()
}

fn g4_in_lanes() -> Pair {
    let (a, b) = g4_cfgs(20);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Training, 8 * MS), "{}", p.dump());
    p
}

#[test]
fn the_rx_compliance_operation_skips_the_lfps_handshake_only_at_gen_4_in_lane_initialization() {
    let mut p = g4_in_lanes();
    for (before, tb, after, ta) in [(0u8, 77u64, 2u8, 0u64), (1, 77, 2, 0), (2, 77, 2, 77), (3, 77, 3, 77)] {
        p.a.test_set_g4_lfps(before, tb);
        assert!(p.a.set_rx_compliance(rxc_meta(0)).is_some());
        assert_eq!(p.a.test_g4_lfps(), (after, ta), "state {before}");
    }
    // the defect: the Port runs the handshake instead
    let (mut a, b) = g4_cfgs(20);
    a.fault = fault::RXC_LFPS;
    let mut q = Pair::new(a, b);
    assert!(q.run_until(|q| q.a.lane[0].st == AdapterState::Training, 8 * MS));
    q.a.test_set_g4_lfps(0, 77);
    assert!(q.a.set_rx_compliance(rxc_meta(0)).is_some());
    assert_eq!(q.a.test_g4_lfps(), (0, 77));
    // Gen 3 (the speed is known, but there is no Gen 4 LFPS handshake) and before Lane Initialization (the speed is not known)
    let (a, b) = Pair::default_cfgs(20);
    let mut r = Pair::new(a, b);
    assert!(r.run_until(|r| r.a.lane[0].st == AdapterState::Training, 8 * MS));
    r.a.test_set_g4_lfps(0, 77);
    assert!(r.a.set_rx_compliance(rxc_meta(0)).is_some());
    assert_eq!(r.a.test_g4_lfps(), (0, 77));
    let (a, b) = g4_cfgs(20);
    let mut s = Pair::new(a, b);
    s.run_until(|_| false, 1 * MS);
    assert_ne!(s.a.phase, usb4_ll::port::Phase::Lanes);
    s.a.test_set_g4_lfps(0, 77);
    assert!(s.a.set_rx_compliance(rxc_meta(0)).is_some());
    assert_eq!(s.a.test_g4_lfps(), (0, 77));
}

#[test]
fn the_receiver_state_needs_every_pam2_input_and_the_transmitter_state_of_the_operation() {
    use AdapterState::*;
    let set = |p: &mut Pair, s0: (u8, AdapterState), s1: (u8, AdapterState), lfps: u8, tx_on: bool| {
        p.a.lane[0].sub = s0.0;
        p.a.lane[0].st = s0.1;
        p.a.lane[1].sub = s1.0;
        p.a.lane[1].st = s1.1;
        p.a.test_set_g4_lfps(lfps, 0);
        p.a.lane[0].tx_on = tx_on;
    };
    let mut p = g4_in_lanes();
    assert!(p.a.set_rx_compliance(rxc_meta(0)).is_some());
    let state = |p: &Pair| p.a.rx_compliance_completion().unwrap();
    set(&mut p, (1, Training), (1, Training), 3, true);
    assert_eq!(state(&p), 1, "PAM2 negotiation is done on both lanes");
    set(&mut p, (0, Training), (1, Training), 3, true);
    assert_eq!(state(&p), 0, "lane 0 is still in TS1");
    set(&mut p, (1, Training), (0, Training), 3, true);
    assert_eq!(state(&p), 0, "lane 1 is still in TS1");
    set(&mut p, (0, Bonding), (0, Bonding), 3, true);
    assert_eq!(state(&p), 1, "a lane past Training counts as done");
    set(&mut p, (1, Training), (1, Training), 2, true);
    assert_eq!(state(&p), 0, "the LFPS handshake is not complete");
    set(&mut p, (1, Training), (1, Training), 3, false);
    assert_eq!(state(&p), 0, "the transmitter is off");
    set(&mut p, (1, Training), (0, Training), 3, false);
    assert_eq!(state(&p), 0);
    // the Transmitter State of the operation: 010b or 011b alone is enough for 'ready for SSC activation'
    for tx in [2u8, 3] {
        let mut q = g4_in_lanes();
        assert!(q.a.set_rx_compliance(rxc_meta(tx)).is_some());
        set(&mut q, (1, Training), (1, Training), 3, true);
        assert_eq!(q.a.rx_compliance_completion().unwrap(), 2, "state {tx}");
    }
}

#[test]
fn the_end_of_rx_compliance_mode_is_noted_only_when_the_mode_was_on() {
    let ended = |p: &Pair| p.a.log.iter().any(|(_, m)| m.contains("RX Compliance mode ends"));
    let mut p = g4_in_lanes();
    assert!(p.a.set_rx_compliance(rxc_meta(0)).is_some());
    p.b.disconnect();
    p.run_until(|_| false, 2 * MS);
    assert!(!p.a.rx_comp && ended(&p));
    let mut q = g4_in_lanes();
    q.b.disconnect();
    q.run_until(|_| false, 2 * MS);
    assert!(!ended(&q));
}

// ---- Gen 4 Link Recovery: which Port starts it when, and the Port's own response times --------------------------------------------------------------------------

fn g4_up(fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = g4_cfgs(20);
    a.fault = fa;
    b.fault = fb;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    p
}

fn started(p: &Pair) -> usize {
    p.a.log.iter().filter(|(_, m)| m.contains("Link Recovery initiated")).count()
}

#[test]
fn a_link_recovery_starts_only_from_cl0_once_and_pauses_the_transport_layer_at_once() {
    let mut p = g4_up(0, 0);
    assert!(p.a.rec.is_none());
    let t = p.a.t_now;
    p.a.initiate_recovery();
    assert!(p.a.rec.is_some());
    assert_eq!(started(&p), 1);
    assert_eq!(p.a.test_tl_pause_at(), t.max(1), "the Router stops the Transport Layer Packets in the very step the recovery starts");
    // a second request while the recovery runs starts nothing (the Port keeps its state: the same ELT_Recovery, the same pause time)
    let sent = p.a.rec.unwrap().sent_q;
    p.run_until(|_| false, 1 * US);
    p.a.initiate_recovery();
    assert_eq!(started(&p), 1);
    assert_eq!(p.a.rec.unwrap().sent_q, sent);
    // not from any other Adapter state than CL0
    let mut q = g4_up(0, 0);
    q.a.lane[0].st = AdapterState::Training;
    q.a.initiate_recovery();
    assert!(q.a.rec.is_none() && started(&q) == 0);
    // the defect keeps the packets going for 100 us
    let mut r = g4_up(fault::REC_TL_KEEPS, 0);
    let t = r.a.t_now;
    r.a.initiate_recovery();
    assert_eq!(r.a.test_tl_pause_at(), t.max(1) + 100 * US);
}

#[test]
fn the_responder_answers_the_elt_recovery_after_10_us_and_turns_its_transmitters_off_after_20_us() {
    let mut p = g4_up(0, 0);
    p.a.initiate_recovery();
    assert!(p.run_until(|p| p.b.rec.is_some(), 1 * MS), "{}", p.dump());
    let r = p.b.rec.unwrap();
    let got = r.got.unwrap();
    assert_eq!(r.resp_at, Some(got + 10 * US));
    assert_eq!(r.tx_off_at, Some(got + 20 * US));
}

#[test]
fn an_elt_recovery_is_ignored_unless_the_link_runs_at_gen_4_in_the_lanes_phase() {
    // Gen 3 Link in CL0: the ELT_Recovery of the partner (a Port that breaks U4L-R3) does not start a recovery
    let (a, b) = g3_cfgs(20);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    p.a.send_elt_recovery_unchecked();
    p.run_until(|_| false, 200 * US);
    assert!(p.b.rec.is_none());
    assert!(!p.b.log.iter().any(|(_, m)| m.contains("ELT_Recovery rx")));
    // a Gen 4 Port that is in Phase 4 (the recovery restart) does not take it either
    let mut q = g4_up(0, 0);
    q.b.phase = usb4_ll::port::Phase::P4;
    q.a.send_elt_recovery_unchecked();
    q.run_until(|_| false, 200 * US);
    assert!(q.b.rec.is_none());
    assert!(!q.b.log.iter().any(|(_, m)| m.contains("ELT_Recovery rx")));
}

// ---- Training timers and the De-skew Buffer at their exact thresholds -------------------------------------------------------------------------------------------

fn g3_training() -> Pair {
    let (a, b) = g3_cfgs(20);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Training && p.a.phase == usb4_ll::port::Phase::Lanes, 8 * MS), "{}", p.dump());
    p.a.t_now = p.a.t_now.max(10 * SEC);
    p
}

fn aborted(p: &Pair) -> bool {
    p.a.log.iter().any(|(_, m)| m.contains("tTrainingAbort expired"))
}

#[test]
fn the_training_abort_timers_run_only_in_training_with_the_timer_started_and_no_cl0s_exit() {
    // (lane 0 state, entered Training at, CL0s exit running) -> does tTrainingAbort fire
    let cases = [
        (AdapterState::Training, 1u64, 0u8, true),
        (AdapterState::Training, 0, 0, false), // the timer is not running
        (AdapterState::Training, 1, 1, false), // a CL0s exit is running
        (AdapterState::Cl1, 1, 0, false),      // lane 0 is not in Training
    ];
    for (st, enter, x0s, fires) in cases {
        let mut p = g3_training();
        p.a.lane[0].st = st;
        p.a.clx.x0s = x0s;
        p.a.test_train_timers(enter, 0, true);
        assert_eq!(aborted(&p), fires, "{st:?} enter {enter} x0s {x0s}");
        assert_eq!(p.a.disconnects > 0, fires);
    }
}

#[test]
fn the_training_abort_timers_expire_at_exactly_their_time() {
    for (from_cld, t) in [(true, T_TRAINING_ABORT1_MIN), (false, T_TRAINING_ABORT2_MIN)] {
        let mut p = g3_training();
        let lim = p.a.cfg.scaled(t);
        let now = p.a.t_now;
        p.a.test_train_timers(now - lim + 1, 0, from_cld);
        assert!(!aborted(&p), "from_cld {from_cld}: one ps early");
        p.a.test_train_timers(now - lim, 0, from_cld);
        assert!(aborted(&p), "from_cld {from_cld}: at the time");
        // the defects: the abort is never sent, or a quarter of the time too early
        let mut q = g3_training();
        let now = q.a.t_now;
        q.a.cfg.fault = fault::NO_ABORT;
        q.a.test_train_timers(now - 10 * lim, 0, from_cld);
        assert!(!aborted(&q));
        let mut r = g3_training();
        let now = r.a.t_now;
        r.a.cfg.fault = fault::ABORT_EARLY;
        r.a.test_train_timers(now - lim / 4, 0, from_cld);
        assert!(aborted(&r));
        let mut s = g3_training();
        let now = s.a.t_now;
        s.a.cfg.fault = fault::ABORT_EARLY;
        s.a.test_train_timers(now - lim / 4 + 1, 0, from_cld);
        assert!(!aborted(&s));
    }
}

#[test]
fn the_training_error_timer_expires_at_exactly_its_time_and_not_from_cld() {
    let mut p = g3_training();
    let te = p.a.cfg.t_training_error;
    let now = p.a.t_now;
    p.a.test_train_timers(now, now - te + 1, false);
    assert_eq!(p.a.te_count, 0, "one ps early");
    p.a.test_train_timers(now, now - te, false);
    assert_eq!(p.a.te_count, 1, "at the time");
    // from CLd there is no Timeout Error (tTrainingAbort1 is the only timer)
    let mut q = g3_training();
    let now = q.a.t_now;
    q.a.test_train_timers(now, now - 10 * te, true);
    assert_eq!(q.a.te_count, 0);
}

#[test]
fn the_deskew_buffer_error_needs_a_skew_larger_than_the_buffer() {
    let skew = |fa: u32, ps: u64| {
        let (mut a, b) = g3_cfgs(20);
        a.fault = fa;
        let mut p = Pair::new(a, b);
        assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Training, 8 * MS));
        let t = p.a.t_now.max(1 * SEC);
        p.a.t_now = t;
        p.a.test_deskew_note(0, 2);
        p.a.t_now = t + ps;
        p.a.test_deskew_note(1, 2);
        p.a.dbe_count
    };
    let buf = g3_cfgs(20).0.deskew_buf_ps;
    assert_eq!(skew(0, buf), 0, "a skew equal to the buffer is absorbed");
    assert_eq!(skew(0, buf + 1), 1);
    // the defect DESKEW_SMALL: a buffer of 20 ns
    assert_eq!(skew(fault::DESKEW_SMALL, 20 * NS), 0);
    assert_eq!(skew(fault::DESKEW_SMALL, 20 * NS + 1), 1);
    assert_eq!(skew(fault::DESKEW_SMALL, 19 * NS + 500), 0);
    assert_eq!(skew(fault::DESKEW_SMALL, 20 * NS + 500), 1);
}

#[test]
fn the_gen_2_3_training_timers_do_not_run_at_gen_4_or_in_tx_compliance() {
    let mut p = g3_training();
    p.a.gn = Gen::G4;
    p.a.test_train_timers(1, 0, true);
    assert!(!aborted(&p), "Gen 4 has its own timers");
    let mut q = g3_training();
    q.a.cfg.comp = Some(9);
    q.a.test_train_timers(1, 0, true);
    assert!(!aborted(&q), "a Port in TX Compliance mode does not train");
    let mut r = g3_training();
    r.a.test_train_timers(1, 0, true);
    assert!(aborted(&r), "the same Port without either does");
}

// ---- the asymmetric flow's entry conditions and its timers at the exact instant -------------------------------------------------------------------------------

use usb4_ll::port::AsymSt;

fn no_pins() -> Pins {
    Pins::IDLE
}

#[test]
fn the_responder_sends_the_switch_ack_and_starts_the_new_transmitter_at_exactly_their_times() {
    let mut p = g4_up(0, 0);
    let now = p.a.t_now;
    p.a.test_set_asym(AsymSt::RAck { until: now + 1 }, 1, 2, 2);
    p.a.test_asym_tick(&no_pins());
    assert!(matches!(p.a.asym_st, AsymSt::RAck { .. }), "one ps early");
    p.a.test_set_asym(AsymSt::RAck { until: now }, 1, 2, 2);
    p.a.test_asym_tick(&no_pins());
    assert_eq!(p.a.asym_st, AsymSt::RAckSent, "at the time");
    let mut q = g4_up(0, 0);
    let now = q.a.t_now;
    q.a.test_set_asym(AsymSt::RNew { until: now + 1 }, 1, 2, 2);
    q.a.test_asym_tick(&no_pins());
    assert!(matches!(q.a.asym_st, AsymSt::RNew { .. }), "one ps early");
    q.a.test_set_asym(AsymSt::RNew { until: now }, 1, 2, 2);
    q.a.test_asym_tick(&no_pins());
    assert_eq!(q.a.asym_st, AsymSt::RTrain, "at the time");
}

#[test]
fn the_responder_prepares_for_the_unbond_only_from_cl0_with_all_lanes_up_and_no_flow_running() {
    let mut p = g4_up(0, 0);
    p.a.cfg.ll.target_asym = 1;
    p.a.test_asym_on_unbond(0);
    assert_eq!(p.a.asym_st, AsymSt::RUnbond, "the clean case");
    // a flow is running already
    let mut q = g4_up(0, 0);
    q.a.cfg.ll.target_asym = 1;
    q.a.test_set_asym(AsymSt::ITrain, 1, 2, 2);
    q.a.test_asym_on_unbond(0);
    assert_eq!(q.a.asym_st, AsymSt::ITrain);
    // a lane is not up
    let mut r = g4_up(0, 0);
    r.a.cfg.ll.target_asym = 1;
    r.a.lane[1].st = AdapterState::Training;
    r.a.test_asym_on_unbond(0);
    assert_eq!(r.a.asym_st, AsymSt::None);
    // a CLx transition is running (the flow is not possible)
    let mut s = g4_up(0, 0);
    s.a.cfg.ll.target_asym = 1;
    s.a.c4 = usb4_ll::port::C4St::Exiting;
    s.a.test_asym_on_unbond(0);
    assert_eq!(s.a.asym_st, AsymSt::None);
}

#[test]
fn the_responder_takes_one_lane_less_only_while_it_waits_for_the_unbond_block() {
    let mut p = g4_up(0, 0);
    let n = p.a.nrx_v();
    p.a.test_set_asym(AsymSt::RUnbond, 1, 2, 1);
    p.a.test_asym_unbond_done();
    assert_eq!(p.a.nrx_v(), n - 1);
    let mut q = g4_up(0, 0);
    q.a.test_set_asym(AsymSt::None, 1, 2, 1);
    q.a.test_asym_unbond_done();
    assert_eq!(q.a.nrx_v(), n);
    q.a.test_set_asym(AsymSt::RWaitSwitch, 1, 2, 1);
    q.a.test_asym_unbond_done();
    assert_eq!(q.a.nrx_v(), n);
}

#[test]
fn the_initiator_uses_the_new_receiver_only_when_it_trains_it_and_the_ts4_of_the_new_lane_arrived() {
    // DESKEW.0 at the start of a block: the block is distributed over one lane more only in ITrain with the TS4 (Counter Fh) seen
    let spb = |st: AsymSt, seen: u8| {
        let mut p = g4_up(0, 0);
        let before = p.a.lane[0].rx4.sets_per_block;
        p.a.test_set_asym(st, 2, 1, 2);
        p.a.x0s.ts_seen[0] = seen;
        p.a.test_asym_on_deskew_first(0);
        (before, p.a.lane[0].rx4.sets_per_block)
    };
    let (b, a) = spb(AsymSt::ITrain, 1);
    assert_ne!(a, b, "the block is spread over one lane more");
    for (st, seen) in [(AsymSt::ITrain, 0u8), (AsymSt::None, 1), (AsymSt::ILfps, 0)] {
        let (b, a) = spb(st, seen);
        assert_eq!(a, b, "{st:?} seen {seen}");
    }
    // a merged block with DESKEW Sets completes the flow in the same two states only
    let done = |st: AsymSt, seen: u8| {
        let mut p = g4_up(0, 0);
        p.a.test_set_asym(st, 2, 1, 2);
        p.a.x0s.ts_seen[0] = seen;
        p.a.test_asym_deskew_done();
        p.a.asym_done
    };
    assert_eq!(done(AsymSt::ITrain, 1), 1);
    assert_eq!(done(AsymSt::ITrain, 0), 0);
    assert_eq!(done(AsymSt::None, 1), 0);
    assert_eq!(done(AsymSt::ILfps, 1), 0);
}

#[test]
fn the_new_width_is_in_force_the_initiator_enables_its_receiver_and_only_a_dfp_reports_the_asymmetric_link() {
    let fin = |initiator: bool, dfp: bool| {
        let mut p = g4_up(0, 0);
        p.a.cfg.dfp = dfp;
        p.a.test_set_asym(AsymSt::ITrain, 2, 1, 2);
        p.a.lane[2].rx_on = false;
        p.a.events.clear();
        p.a.test_finish_asym(initiator);
        (p.a.lane[2].rx_on, p.a.events.iter().any(|e| matches!(e, LlEvent::AsymLink)), p.a.asym_done, p.a.asym)
    };
    assert_eq!(fin(true, true), (true, true, 1, 2));
    assert_eq!(fin(false, true), (false, true, 1, 2));
    assert_eq!(fin(true, false), (true, false, 1, 2));
}

// ---- the Gen 4 CLx exit machines, one input at a time -------------------------------------------------------------------------------------------------------

use usb4_ll::gen4::TsKind;
use usb4_ll::port::C4St;

#[test]
fn the_clx_flows_are_possible_only_at_gen_4_in_the_lanes_phase_without_recovery_or_asymmetric_flow() {
    let mut p = g4_up(0, 0);
    assert!(p.a.test_clx4_possible());
    p.a.gn = Gen::G3;
    assert!(!p.a.test_clx4_possible(), "Gen 3");
    p.a.gn = Gen::G4;
    p.a.phase = usb4_ll::port::Phase::P4;
    assert!(!p.a.test_clx4_possible(), "not in the Lanes phase");
    p.a.phase = usb4_ll::port::Phase::Lanes;
    p.a.test_set_asym(AsymSt::RUnbond, 1, 2, 1);
    assert!(!p.a.test_clx4_possible(), "an asymmetric flow is running");
    p.a.test_set_asym(AsymSt::None, 1, 2, 1);
    assert!(p.a.test_clx4_possible());
    p.a.initiate_recovery();
    assert!(!p.a.test_clx4_possible(), "a Link Recovery is running");
}

#[test]
fn the_lane_the_exit_watches_is_the_lowest_lane_of_its_mask() {
    let mut p = g4_up(0, 0);
    p.a.x0s.rmask = 0;
    p.a.x0s.mask = 0;
    assert_eq!((p.a.x0s.rlane(), p.a.x0s.lfps_lane()), (0, 0));
    p.a.x0s.rmask = 0b100;
    p.a.x0s.mask = 0b110;
    assert_eq!((p.a.x0s.rlane(), p.a.x0s.lfps_lane()), (2, 1));
}

#[test]
fn a_cl0s_exit_phase_is_taken_only_by_the_initiator_in_its_exit_and_restarts_the_lane_with_ts4() {
    let mut p = g4_up(0, 0);
    // not in an exit: nothing is recorded; a phase beyond 10t is refused in an exit
    p.a.test_x0s_on_phase(1);
    assert!(!p.a.x0s.phase_seen[1]);
    p.a.c4 = C4St::X0sInit;
    p.a.test_x0s_on_phase(7);
    assert_eq!(p.a.x0s.phase_seen, [false; 4]);
    // the stages follow 01t, 02t, 10t in order
    p.a.x0s.mask = 0b01;
    p.a.x0s.st = 3;
    for (phase, from, to) in [(2u8, 3u8, 3u8), (1, 3, 4), (3, 4, 4), (2, 4, 5), (3, 5, 6)] {
        p.a.x0s.st = from;
        p.a.test_x0s_on_phase(phase);
        assert_eq!(p.a.x0s.st, to, "phase {phase} in stage {from}");
    }
    // entering TS4 restarts the lanes of the mask from the Training state with TS4 Counter 0
    let arm = |p: &mut Pair, st: u8, asym: AsymSt| {
        p.a.c4 = C4St::X0sInit;
        p.a.x0s.mask = 0b01;
        p.a.x0s.st = st;
        p.a.lane[0].sent = 77;
        p.a.lane[0].sub = 0;
        p.a.test_set_asym(asym, 1, 2, 1);
        p.a.test_x0s_on_phase(3);
        (p.a.lane[0].sent, p.a.lane[0].sub)
    };
    assert_eq!(arm(&mut p, 5, AsymSt::None), (0, 3), "TS3 to TS4");
    assert_eq!(arm(&mut p, 6, AsymSt::None), (77, 0), "already in TS4");
    assert_eq!(arm(&mut p, 4, AsymSt::None), (77, 0), "10t before 02t");
    assert_eq!(arm(&mut p, 5, AsymSt::RUnbond), (77, 0), "an asymmetric flow restarts its own lane");
}

#[test]
fn the_initiator_leaves_the_lfps_at_the_first_cycle_end_where_both_conditions_hold() {
    let mut p = g4_up(0, 0);
    p.a.c4 = C4St::X0sInit;
    p.a.x0s = Default::default();
    p.a.x0s.mask = 0b01;
    p.a.x0s.st = 1;
    p.a.x0s.phase_seen[0] = true;
    p.a.lane[0].lfps_ticks = 0;
    p.a.lane[0].lfps_tx_cycles = usb4_ll::t::LFPS_MIN_CYCLES_INIT;
    p.a.test_x0s_init_tx(0);
    assert_eq!(p.a.x0s.st, 2, "both conditions hold at a cycle end: the LFPS stops in this very unit");
    // one condition missing: the LFPS goes on
    for (cycles, seen) in [(usb4_ll::t::LFPS_MIN_CYCLES_INIT - 1, true), (usb4_ll::t::LFPS_MIN_CYCLES_INIT, false)] {
        p.a.x0s = Default::default();
        p.a.x0s.mask = 0b01;
        p.a.x0s.st = 1;
        p.a.x0s.phase_seen[0] = seen;
        p.a.lane[0].lfps_ticks = 0;
        p.a.lane[0].lfps_tx_cycles = cycles;
        p.a.test_x0s_init_tx(0);
        assert_eq!(p.a.x0s.st, 1, "cycles {cycles} seen {seen}");
    }
}

#[test]
fn the_initiator_waits_tpredata_in_electrical_idle_then_starts_the_ts1_and_the_defects_stretch_or_shorten_it() {
    for (f, wait) in [(0u32, 100 * NS), (fault::G4_PREDATA, 300 * NS)] {
        let mut p = g4_up(f, 0);
        p.a.cfg.fault = f;
        let t0 = p.a.t_now;
        for (dt, st) in [(wait - 1, 2u8), (wait, 3)] {
            p.a.c4 = C4St::X0sInit;
            p.a.x0s = Default::default();
            p.a.x0s.mask = 0b01;
            p.a.x0s.st = 2;
            p.a.x0s.t0 = t0;
            p.a.t_now = t0 + dt;
            p.a.test_x0s_init_tx(0);
            assert_eq!(p.a.x0s.st, st, "fault {f}: {dt} ps after the LFPS");
        }
    }
    // the Training Sequence starts without SSC, unless an asymmetric flow runs on a Link that keeps its SSC
    for (asym, ssc) in [(AsymSt::None, false), (AsymSt::RTrain, true)] {
        let mut p = g4_up(0, 0);
        p.a.c4 = C4St::X0sInit;
        p.a.x0s = Default::default();
        p.a.x0s.mask = 0b01;
        p.a.x0s.st = 2;
        p.a.x0s.t0 = 1;
        p.a.test_set_asym(asym, 1, 2, 2);
        p.a.test_set_ssc(true);
        p.a.test_x0s_init_tx(0);
        assert_eq!(p.a.x0s.st, 3);
        assert_eq!(p.a.test_ssc(), ssc, "{asym:?}");
    }
}

#[test]
fn the_early_ts2_defect_sends_it_100_ns_after_the_ts1_started() {
    let mut p = g4_up(fault::X0S_TS_EARLY, 0);
    p.a.cfg.fault = fault::X0S_TS_EARLY;
    let t1 = p.a.t_now;
    for (dt, st) in [(100 * NS - 1, 3u8), (100 * NS, 4)] {
        p.a.c4 = C4St::X0sInit;
        p.a.x0s = Default::default();
        p.a.x0s.mask = 0b01;
        p.a.x0s.st = 3;
        p.a.x0s.ts1_t = t1;
        p.a.lane[0].tx_on = true;
        p.a.t_now = t1 + dt;
        p.a.test_x0s_init_tx(0);
        assert_eq!(p.a.x0s.st, st, "{dt} ps after the TS1");
    }
}

#[test]
fn the_responder_of_a_cl0s_exit_starts_its_clock_only_when_every_lane_answers_and_the_slow_defect_waits_20_us() {
    let mut p = g4_up(0, 0);
    let now = p.a.t_now;
    p.a.test_x0s_resp_start(0b11);
    assert_eq!(p.a.test_x0s_vars().3, now.max(1), "all lanes: the exit clock runs");
    p.a.test_x0s_resp_start(0b01);
    assert_eq!(p.a.test_x0s_vars().3, 0, "one lane of two: the asymmetric flow has its own");
    assert_eq!(p.a.test_x0s_vars().2, 0);
    let mut q = g4_up(fault::X0S_RESP_SLOW, 0);
    q.a.cfg.fault = fault::X0S_RESP_SLOW;
    let now = q.a.t_now;
    q.a.test_x0s_resp_start(0b11);
    assert_eq!(q.a.test_x0s_vars().2, now + 20 * US);
}

#[test]
fn the_responder_enables_its_receivers_130_ns_plus_the_defined_margin_after_the_lfps_ended() {
    let tick = usb4_ll::t::TICK_G4_PS;
    let mut p = g4_up(0, 0);
    p.a.c4 = C4St::X0sResp;
    p.a.x0s = Default::default();
    p.a.x0s.st = 11;
    p.a.x0s.rmask = 0b11;
    let t = p.a.t_now;
    p.a.x0s.lfps_last_t = t;
    p.a.t_now = t + 4 * tick;
    p.a.test_x0s_resp_lfps(&Word::EI);
    assert_eq!(p.a.x0s.st, 11, "four line units of silence are still a gap inside the burst");
    p.a.t_now = t + 4 * tick + 1;
    p.a.test_set_pending_share();
    p.a.test_x0s_resp_lfps(&Word::EI);
    assert_eq!(p.a.x0s.st, 12);
    assert_eq!(p.a.test_x0s_vars().0, Some(t + 4 * tick + 1 + T_CLX_IDLE_RX_MIN + 20 * NS));
    assert!(!p.a.test_x0s_vars().1, "the pending Sharing states are dropped");
    // with an asymmetric flow running the Link keeps them
    let mut q = g4_up(0, 0);
    q.a.c4 = C4St::X0sResp;
    q.a.x0s = Default::default();
    q.a.x0s.st = 11;
    q.a.x0s.rmask = 0b01;
    q.a.x0s.lfps_last_t = 1;
    q.a.t_now = 1 + 4 * tick + 1;
    q.a.test_set_asym(AsymSt::RTrain, 1, 2, 2);
    q.a.test_set_pending_share();
    q.a.test_x0s_resp_lfps(&Word::EI);
    assert!(q.a.test_x0s_vars().1);
}

#[test]
fn the_responder_answers_each_stage_when_every_lane_saw_it_and_finishes_on_ts4_with_counter_fh() {
    let mut p = g4_up(fault::X0S_SKIP_PHASE, 0);
    p.a.cfg.fault = fault::X0S_SKIP_PHASE;
    p.a.c4 = C4St::X0sResp;
    p.a.x0s = Default::default();
    p.a.x0s.st = 12;
    p.a.x0s.rmask = 0b11;
    p.a.x0s.phase_seen[0] = true;
    let before = p.a.test_x0s_vars().4;
    p.a.test_x0s_resp_ts(0, TsKind::Ts1, 2);
    p.a.test_x0s_resp_ts(1, TsKind::Ts1, 2);
    assert!(p.a.x0s.phase_seen[1]);
    assert_eq!(p.a.test_x0s_vars().4, before, "the defect never answers the TS1 with the 01t");
    p.a.test_x0s_resp_ts(0, TsKind::Ts2, 4);
    p.a.test_x0s_resp_ts(1, TsKind::Ts2, 4);
    assert_eq!(p.a.test_x0s_vars().4, Some(2), "the other stages are answered");
    // a clean Port answers the first stage too
    let mut q = g4_up(0, 0);
    q.a.c4 = C4St::X0sResp;
    q.a.x0s = Default::default();
    q.a.x0s.st = 12;
    q.a.x0s.rmask = 0b11;
    q.a.x0s.phase_seen[0] = true;
    q.a.test_x0s_resp_ts(0, TsKind::Ts1, 2);
    assert_eq!(q.a.test_x0s_vars().4, None, "one lane is not every lane");
    assert!(!q.a.x0s.phase_seen[1]);
    q.a.test_x0s_resp_ts(1, TsKind::Ts1, 2);
    assert_eq!(q.a.test_x0s_vars().4, Some(1));
    // the exit is complete when the TS4 with Counter Fh arrived on every lane, not before
    let out = q.a.c4_cl0s_out;
    q.a.test_x0s_resp_ts(0, TsKind::Ts4, 15);
    assert_eq!(q.a.c4_cl0s_out, out);
    q.a.test_x0s_resp_ts(1, TsKind::Ts4, 15);
    assert_eq!(q.a.c4_cl0s_out, out + 1);
}

#[test]
fn the_exit_watchdog_acts_at_exactly_tTrainingError_or_tTrainingAbort2_and_only_while_an_exit_runs() {
    let note = |p: &Pair, m: &str| p.a.log.iter().any(|(_, x)| x.contains(m));
    let te = g4_cfgs(20).0.t_training_error;
    // Link Recovery enabled: tTrainingError, and 300 us with the defect
    for (f, lim) in [(0u32, te), (fault::TE_EARLY, 300 * US)] {
        let mut p = g4_up(f, 0);
        p.a.cfg.fault = f;
        p.a.cfg.ll.enable_gen4_recovery = true;
        let now = p.a.t_now.max(10 * SEC);
        p.a.t_now = now;
        p.a.test_exit_watchdog(now - lim + 1);
        assert!(!note(&p, "tTrainingError expired"), "fault {f}: one ps early");
        p.a.test_exit_watchdog(now - lim);
        assert!(note(&p, "tTrainingError expired"), "fault {f}: at the time");
    }
    for (what, f) in [("the defect that never expires", fault::TE_NEVER)] {
        let mut p = g4_up(f, 0);
        p.a.cfg.fault = f;
        p.a.cfg.ll.enable_gen4_recovery = true;
        let now = p.a.t_now.max(10 * SEC);
        p.a.t_now = now;
        p.a.test_exit_watchdog(now - 10 * te);
        assert!(!note(&p, "tTrainingError expired"), "{what}");
    }
    // no exit running, or a Port in TX Compliance mode: no watchdog
    let mut q = g4_up(0, 0);
    q.a.cfg.ll.enable_gen4_recovery = true;
    q.a.t_now = q.a.t_now.max(10 * SEC);
    q.a.test_exit_watchdog(0);
    assert!(!note(&q, "tTrainingError expired"), "no exit is running");
    q.a.cfg.comp = Some(9);
    let now = q.a.t_now;
    q.a.test_exit_watchdog(now - 10 * te);
    assert!(!note(&q, "tTrainingError expired"), "TX Compliance mode");
    // a Link Recovery that runs already is not started again
    let mut r = g4_up(0, 0);
    r.a.cfg.ll.enable_gen4_recovery = true;
    r.a.initiate_recovery();
    let now = r.a.t_now.max(10 * SEC);
    r.a.t_now = now;
    r.a.test_exit_watchdog(now - 10 * te);
    assert!(!note(&r, "tTrainingError expired"));
    // Link Recovery disabled: tTrainingAbort2
    for (f, hit) in [(0u32, true), (fault::NO_ABORT, false)] {
        let mut s = g4_up(f, 0);
        s.a.cfg.fault = f;
        s.a.cfg.ll.enable_gen4_recovery = false;
        let lim = s.a.cfg.scaled(T_TRAINING_ABORT2_MIN);
        let now = s.a.t_now.max(10 * SEC);
        s.a.t_now = now;
        s.a.test_exit_watchdog(now - lim + 1);
        assert!(!note(&s, "tTrainingAbort2 expired"), "fault {f}: one ps early");
        s.a.test_exit_watchdog(now - lim);
        assert_eq!(note(&s, "tTrainingAbort2 expired"), hit, "fault {f}: at the time");
        assert_eq!(s.a.disconnects > 0, hit);
    }
}

// ---- the Port's own timers at the exact instant (the comparison is `at or after`) ---------------------------------------------------------------------------------

#[test]
fn the_cl0s_exit_lfps_starts_tenter_lfps1_after_the_transmitters_went_off_to_the_picosecond() {
    for (dt, to_init) in [(T_ENTER_LFPS1_MAX_G23 - 1, false), (T_ENTER_LFPS1_MAX_G23, true)] {
        let mut p = g4_up(0, 0);
        p.a.cfg.clx_exit_delay = Some(0);
        let since = p.a.t_now;
        p.a.c4 = C4St::Cl0sTx { kind: 1, since };
        p.a.t_now = since + dt;
        p.a.test_clx4_tick(&no_pins());
        assert_eq!(p.a.c4 == C4St::X0sInit, to_init, "{dt} ps after the transmitters went off");
    }
}

#[test]
fn the_recovery_timers_fire_at_exactly_their_time() {
    // an error whose recovery was delayed (the defect REC_ERR_SLOW): due at `at`
    for (dt, hit) in [(1u64, false), (0, true)] {
        let mut p = g4_up(0, 0);
        let now = p.a.t_now;
        p.a.test_set_rec_err_at(Some(now + dt));
        p.a.test_rec_tick();
        assert_eq!(p.a.rec.is_some(), hit, "error due {dt} ps ahead");
    }
    // the response ELT_Recovery, the transmitters off, and tRecoveryAbort
    for (dt, hit) in [(1u64, false), (0, true)] {
        let mut p = g4_up(0, 0);
        let now = p.a.t_now;
        p.a.initiate_recovery();
        let sent = p.a.rec.unwrap().sent_q;
        let mut r = p.a.rec.unwrap();
        r.resp_at = Some(now + dt);
        p.a.rec = Some(r);
        p.a.test_rec_tick();
        assert_eq!(p.a.rec.unwrap().resp_at.is_none(), hit, "response due {dt} ps ahead");
        let _ = sent;
    }
    for (dt, hit) in [(1u64, false), (0, true)] {
        let mut p = g4_up(0, 0);
        let now = p.a.t_now;
        p.a.initiate_recovery();
        let mut r = p.a.rec.unwrap();
        r.tx_off_at = Some(now + dt);
        p.a.rec = Some(r);
        p.a.test_rec_tick();
        assert_eq!(p.a.rec.unwrap().tx_off, hit, "transmitters due off {dt} ps ahead");
    }
    for (dt, hit) in [(1u64, false), (0, true)] {
        let mut p = g4_up(0, 0);
        let lim = p.a.cfg.scaled(T_RECOVERY_ABORT_MAX);
        p.a.initiate_recovery();
        let now = p.a.t_now.max(10 * SEC);
        p.a.t_now = now;
        let mut r = p.a.rec.unwrap();
        r.sent_done = Some(now + dt - lim);
        p.a.rec = Some(r);
        p.a.test_rec_tick();
        assert_eq!(p.a.disconnects > 0, hit, "abort due {dt} ps ahead");
    }
}

#[test]
fn the_cl0s_exit_loads_prts7_only_into_the_lanes_of_its_mask() {
    let mut p = g4_up(0, 0);
    p.a.c4 = C4St::X0sInit;
    p.a.x0s = Default::default();
    p.a.x0s.mask = 0b01;
    p.a.x0s.st = 3;
    // lane 1 is not in the exit: its Training Sequence generator keeps its state
    p.a.lane[1].tx4.ts.ts(TsKind::Ts2, 0);
    let want = p.a.lane[1].tx4.ts.clone().ts(TsKind::Ts2, 1);
    p.a.test_x0s_on_phase(1);
    assert_eq!(p.a.x0s.st, 4);
    assert_eq!(p.a.lane[1].tx4.ts.clone().ts(TsKind::Ts2, 1), want);
}

#[test]
fn a_link_error_starts_a_recovery_only_on_a_gen_4_link_without_one_and_is_logged_in_every_case() {
    // the delayed recovery of the defect is armed only when the error would have started one at once
    let mut p = g4_up(fault::REC_ERR_SLOW, 0);
    p.a.cfg.fault = fault::REC_ERR_SLOW;
    let now = p.a.t_now;
    p.a.test_link_error4(LlErr::Rde);
    assert_eq!(p.a.test_rec_err_at(), Some(now + 200 * US));
    assert!(p.a.err_log.contains(&LlErr::Rde));
    let mut q = g4_up(fault::REC_ERR_SLOW, 0);
    q.a.cfg.fault = fault::REC_ERR_SLOW;
    q.a.initiate_recovery();
    q.a.test_link_error4(LlErr::Rde);
    assert_eq!(q.a.test_rec_err_at(), None, "a recovery runs already");
    assert!(q.a.err_log.contains(&LlErr::Rde));
    let (a, b) = g3_cfgs(20);
    let mut r = Pair::new(a, b);
    assert!(r.run_until(up, 100 * MS), "{}", r.dump());
    r.a.cfg.fault = fault::REC_ERR_SLOW;
    r.a.test_link_error4(LlErr::Rde);
    assert_eq!(r.a.test_rec_err_at(), None, "Gen 3 has no Link Recovery");
    assert!(r.a.err_log.contains(&LlErr::Rde));
    // the defect that ignores the error starts nothing, and a clean Port starts the recovery at once
    let mut s = g4_up(fault::REC_ERR_IGNORED, 0);
    s.a.cfg.fault = fault::REC_ERR_IGNORED;
    s.a.test_link_error4(LlErr::Rde);
    assert!(s.a.rec.is_none() && s.a.test_rec_err_at().is_none());
    let mut t = g4_up(0, 0);
    t.a.test_link_error4(LlErr::Rde);
    assert!(t.a.rec.is_some());
}

#[test]
fn a_recovery_from_training_starts_only_at_gen_4_in_the_lanes_phase_when_none_runs() {
    let mut p = g4_up(0, 0);
    p.a.gn = Gen::G3;
    p.a.test_start_recovery_from_training();
    assert!(p.a.rec.is_none(), "Gen 3");
    p.a.gn = Gen::G4;
    p.a.phase = usb4_ll::port::Phase::P4;
    p.a.test_start_recovery_from_training();
    assert!(p.a.rec.is_none(), "not in the Lanes phase");
    p.a.phase = usb4_ll::port::Phase::Lanes;
    p.a.test_start_recovery_from_training();
    assert!(p.a.rec.is_some());
    let sent = p.a.rec.unwrap().sent_q;
    p.a.t_now += 5 * US;
    p.a.test_start_recovery_from_training();
    assert_eq!(p.a.rec.unwrap().sent_q, sent, "a second start leaves the running recovery alone");
}

// ---- the Transport Layer hold-off of a Gen 4 CLx entry (`tl_busy_until`, `tl_tx`) ----------------------------------------------------------------------------

fn tl_hold_pair() -> Pair {
    let (mut a, mut b) = g4_cfgs(20);
    for c in [&mut a, &mut b] {
        c.ll.cl1_enable = true;
        c.ll.cl0s_enable = true;
    }
    a.clx_delay = Some(18_282 * U);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 20 * MS), "{}", p.dump());
    p
}

fn entry_time(p: &Pair) -> Option<u64> {
    p.a.log.iter().find(|(_, m)| m.contains("entry: CL_OFF sent")).map(|(t, _)| *t)
}

#[test]
fn a_gen_4_clx_entry_waits_for_the_transport_layer_busy_instant_and_starts_at_it() {
    let mut p = tl_hold_pair();
    let t_enter = p.a.lane[0].t_enter;
    let at = t_enter + 18_282 * U + 50 * U;
    p.a.tl_busy_until = at;
    assert!(p.run_until(|p| entry_time(p).is_some(), 4 * MS), "{}", p.dump());
    assert_eq!(entry_time(&p).unwrap(), at, "the entry starts at the very unit the Transport Layer stops being busy, not before and not a unit after");
}

#[test]
fn a_gen_4_clx_entry_does_not_start_while_transport_data_is_queued_after_a_busy_period() {
    let mut p = tl_hold_pair();
    let t_enter = p.a.lane[0].t_enter;
    p.a.tl_busy_until = 1;
    p.a.tl_tx.extend(std::iter::repeat_n(0x5Au8, 8_000_000));
    let end = t_enter + 18_282 * U + 100 * US;
    assert!(p.run_until(|p| p.a.t_now >= end, 4 * MS), "{}", p.dump());
    assert!(!p.a.tl_tx.is_empty(), "the queue must outlast the window");
    assert!(entry_time(&p).is_none(), "no entry with Transport Layer data queued");
}

#[test]
fn a_gen_4_clx_entry_does_not_wait_for_queued_transport_data_when_the_busy_instant_was_never_set() {
    let mut p = tl_hold_pair();
    let t_enter = p.a.lane[0].t_enter;
    p.a.tl_tx.extend(std::iter::repeat_n(0x5Au8, 8_000_000));
    assert!(p.run_until(|p| entry_time(p).is_some(), 4 * MS), "{}", p.dump());
    assert_eq!(entry_time(&p).unwrap(), t_enter + 18_282 * U, "the busy instant 0 means the Transport Layer is not in use: the entry starts one delay after CL0");
}
