// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Rules U4L-H4 .. U4L-H10 at the limit and one picosecond beyond: the event interface of the Gen 4 low power checker (`Checker::lp_*`) with exact times (no Port).
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::gen4::{Ctl, TsKind};
use usb4_ll::line::*;
use usb4_ll::t::*;

fn chk(a_is_dfp: bool, recovery_enabled: bool) -> Checker {
    let mut c = Checker::new(CheckCfg { tscale: 1000, a_is_dfp, tol: 0, recovery_enabled, ..CheckCfg::default() });
    c.assume_gen(0, Gen::G4);
    c.assume_gen(1, Gen::G4);
    c
}

fn has(c: &Checker, id: &str) -> bool {
    c.rule_ids().contains(id)
}

const T0: u64 = 10 * MS;

// ---- H4 -------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn h4_lfps_enable_after_the_transmitters_went_off() {
    for kind in [1u8, 2] {
        for (dt, bad) in [(T_ENTER_LFPS1_MIN_G23 - 1, true), (T_ENTER_LFPS1_MIN_G23, false), (T_ENTER_LFPS1_MAX_G23, false)] {
            let mut c = chk(true, true);
            c.lp_set_off(0, T0, kind);
            c.lp_lfps_rise(0, T0 + dt);
            assert_eq!(has(&c, "U4L-H4"), bad, "kind {kind} dt {dt}");
        }
    }
}

// ---- H8 -------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn h8_first_lfps_of_the_responder_of_a_cl1_cl2_exit() {
    for (kind, lim) in [(1u8, T_WARMUP_CL1_MAX), (2, T_WARMUP_CL2_MAX)] {
        for (dt, bad) in [(lim, false), (lim + 1, true), (lim / 2, false)] {
            let mut c = chk(true, true);
            c.lp_set_off(0, T0 - 1_000_000, kind);
            c.lp_set_off(1, T0 - 1_000_000, kind);
            c.lp_lfps_rise(0, T0);
            c.lp_lfps_rise(1, T0 + dt);
            assert_eq!(has(&c, "U4L-H8"), bad, "kind {kind} dt {dt}");
        }
    }
}

// ---- H7 -------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn h7_clx_exit_lfps_stops_within_tStopLFPS2_of_16_cycles_after_the_partners_lfps() {
    // A sends cycles every 40 ns from T0; B's first cycle is at T0 + 250 ns (after 7 of A's cycles began): the 16th cycle after it ends where A's cycle 7 + 16 begins
    let period = 40 * NS;
    let tp = T0 + 6 * period + 10 * NS;
    let tc = T0 + 23 * period; // rise of cycle 22 = end of cycle 21 (k = 7 rises before tp, cycles 7 .. 22)
    for (t_end, bad) in [(tc, false), (tc - 1, true), (tc + T_STOP_LFPS2_MAX, false), (tc + T_STOP_LFPS2_MAX + 1, true)] {
        let mut c = chk(true, true);
        c.lp_set_off(0, T0 - 1_000_000, 1);
        c.lp_set_off(1, T0 - 1_000_000, 1);
        for i in 0..24u64 {
            c.lp_lfps_rise(0, T0 + i * period);
        }
        c.lp_lfps_rise(1, tp);
        // lfps_rise of A now holds 24 cycles; the check uses the cycles up to the stop
        c.lp_lfps_end(0, t_end);
        let _ = tc;
        assert_eq!(has(&c, "U4L-H7"), bad || t_end + 1 < T0, "t_end {t_end}");
    }
}

#[test]
fn h7_cl0s_exit_lfps_needs_16_cycles_and_the_cl0s_exit_00t() {
    let period = 40 * NS;
    // the CL0s_EXIT with Phase 00t is complete at `ph_end`; 16 cycles end at T0 + 16 * period
    let c16 = T0 + 16 * period;
    for (ph_end, t_end, bad) in [(c16 - 100 * NS, c16, false), (c16 - 100 * NS, c16 - 1, true), (c16 + 300 * NS, c16 + 300 * NS, false), (c16 + 300 * NS, c16 + 300 * NS + T_STOP_LFPS2_MAX, false), (c16 + 300 * NS, c16 + 300 * NS + T_STOP_LFPS2_MAX + 1, true), (c16 + 300 * NS, c16 + 299 * NS, true)] {
        let mut c = chk(true, true);
        c.lp_set_off(0, T0 - 1_000_000, 1);
        for i in 0..17u64 {
            c.lp_lfps_rise(0, T0 + i * period);
        }
        c.lp_block(1, ph_end - 70 * NS, ph_end, Some((Ctl::Cl0sExit(0), 24)), false);
        c.lp_lfps_end(0, t_end);
        assert_eq!(has(&c, "U4L-H7"), bad, "ph_end {ph_end} t_end {t_end}");
    }
}

// ---- H5 / H6 --------------------------------------------------------------------------------------------------------------------------------------

fn exit_started(a_is_dfp: bool) -> Checker {
    let mut c = chk(a_is_dfp, true);
    c.lp_set_off(0, T0 - 1_000_000, 1);
    c.lp_lfps_rise(0, T0);
    c
}

#[test]
fn h5_24_cl0s_exit_ordered_sets_per_phase_in_order() {
    for (n, bad) in [(23usize, true), (24, false), (25, true)] {
        let mut c = exit_started(true);
        c.lp_block(1, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(0), n)), false);
        assert_eq!(has(&c, "U4L-H5"), bad, "{n} Ordered Sets");
    }
    // a phase out of order, or a phase that no event of the initiator asked for
    let mut c = exit_started(true);
    c.lp_block(1, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(1), 24)), false);
    assert!(has(&c, "U4L-H5"));
    let mut c = exit_started(true);
    c.lp_block(1, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    c.lp_block(1, T0 + 700 * NS, T0 + 770 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    assert!(has(&c, "U4L-H5"), "phase 00t twice");
    // before the event it answers: Phase 01t with no TS1
    let mut c = exit_started(true);
    c.lp_block(1, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    c.lp_block(1, T0 + 700 * NS, T0 + 770 * NS, Some((Ctl::Cl0sExit(1), 24)), false);
    assert!(has(&c, "U4L-H5"), "Phase 01t before any TS1");
    // outside a CL0s exit
    let mut c = chk(true, true);
    c.lp_block(1, T0, T0 + 70 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    assert!(has(&c, "U4L-H5"));
}

#[test]
fn h6_the_response_times_at_the_limit() {
    // Phase 00t: tTrainingTransition of the responding Router (1 us Device, 7 us Host) after the first LFPS cycle
    for (a_dfp, lim) in [(true, T_TRAINING_TRANSITION_MAX_DEVICE), (false, T_TRAINING_TRANSITION_MAX_HOST)] {
        for (dt, bad) in [(lim, false), (lim + 1, true)] {
            let mut c = exit_started(a_dfp);
            c.lp_block(1, T0 + dt, T0 + dt + 70 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
            assert_eq!(has(&c, "U4L-H6"), bad, "a_dfp {a_dfp} dt {dt}");
        }
    }
    // Phase 01t: tWarmUpCL0s + tTrainingTransition after the TS1 with Indication 2h
    for (dt, bad) in [(50 * US + T_TRAINING_TRANSITION_MAX_DEVICE, false), (50 * US + T_TRAINING_TRANSITION_MAX_DEVICE + 1, true)] {
        let mut c = exit_started(true);
        c.lp_block(1, T0 + 200 * NS, T0 + 270 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
        let ts_done = T0 + 700 * NS;
        c.lp_ts(0, ts_done - 17 * NS, ts_done, TsKind::Ts1, 2);
        c.lp_block(1, ts_done + dt, ts_done + dt + 70 * NS, Some((Ctl::Cl0sExit(1), 24)), false);
        assert_eq!(has(&c, "U4L-H6"), bad, "Phase 01t dt {dt}");
    }
    // a missing response is late once its limit has passed (and not before)
    for (t, bad) in [(T0 + T_TRAINING_TRANSITION_MAX_DEVICE, false), (T0 + T_TRAINING_TRANSITION_MAX_DEVICE + 1, true)] {
        let mut c = exit_started(true);
        c.lp_tick(t);
        assert_eq!(has(&c, "U4L-H6"), bad, "silent responder at {t}");
    }
    // ... unless a line error was injected
    let mut c = exit_started(true);
    c.note_line_error(0, T0 + 100 * NS);
    c.lp_tick(T0 + 10 * US);
    assert!(!has(&c, "U4L-H6"));
}

// ---- H9 -------------------------------------------------------------------------------------------------------------------------------------------

fn cl0s_to_phase(c: &mut Checker, upto: u8) {
    c.lp_block(1, T0 + 200 * NS, T0 + 270 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    let mut t = T0 + 700 * NS;
    c.lp_ts(0, t - 17 * NS, t, TsKind::Ts1, 2);
    for p in 1..=upto {
        t += 1000 * NS;
        c.lp_block(1, t, t + 70 * NS, Some((Ctl::Cl0sExit(p), 24)), false);
        // the initiator's Training Sequence of the next stage (kept apart from the checks of the test)
        if p == 1 {
            c.lp_ts(0, t + 70 * NS + 100 * NS, t + 70 * NS + 117 * NS, TsKind::Ts2, 4);
        }
        if p == 2 {
            c.lp_ts(0, t + 70 * NS + 100 * NS, t + 70 * NS + 117 * NS, TsKind::Ts3, 5);
        }
    }
}

#[test]
fn h9_the_initiator_answers_each_phase_within_tTrainingTransition() {
    let tt = T_TRAINING_TRANSITION_MAX_DEVICE; // the responder (B) is the Device Router: its limit applies to the initiator's reaction
    for (stage, kind, val, phase) in [(1usize, TsKind::Ts2, 4u8, 1u8), (2, TsKind::Ts3, 5, 2), (3, TsKind::Ts4, 0, 3)] {
        for (dt, bad) in [(tt, false), (tt + 1, true), (tt / 2, false)] {
            let mut c = exit_started(true);
            c.lp_block(1, T0 + 200 * NS, T0 + 270 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
            let mut t = T0 + 700 * NS;
            c.lp_ts(0, t - 17 * NS, t, TsKind::Ts1, 2);
            // earlier stages with their phases
            for p in 1..phase {
                t += 2000 * NS;
                c.lp_block(1, t, t + 70 * NS, Some((Ctl::Cl0sExit(p), 24)), false);
                let (k, v) = if p == 1 { (TsKind::Ts2, 4) } else { (TsKind::Ts3, 5) };
                c.lp_ts(0, t + 75 * NS, t + 92 * NS, k, v);
            }
            t += 2000 * NS;
            c.lp_block(1, t, t + 70 * NS, Some((Ctl::Cl0sExit(phase), 24)), false);
            c.lp_ts(0, t + 70 * NS + dt, t + 70 * NS + dt + 17 * NS, kind, val);
            assert!(!has(&c, "U4L-H5"), "stage {stage}: {:?}", c.violations());
            assert_eq!(has(&c, "U4L-H9"), bad, "stage {stage} dt {dt}: {:?}", c.violations());
        }
    }
}

#[test]
fn h9_indications_and_the_order_of_the_training_sequences() {
    // TS1 with Indication 1h, TS2 with 3h, TS3 with 6h and a TS4 with a Counter other than 0 at the start are not what a CL0s exit sends
    for (kind, val, bad) in [(TsKind::Ts1, 2u8, false), (TsKind::Ts1, 1, true)] {
        let mut c = exit_started(true);
        c.lp_ts(0, T0 + 700 * NS, T0 + 717 * NS, kind, val);
        assert_eq!(has(&c, "U4L-H9"), bad, "{kind:?} {val}");
    }
    for (val, bad) in [(4u8, false), (3, true)] {
        let mut c = exit_started(true);
        cl0s_to_phase(&mut c, 0);
        c.lp_block(1, T0 + 2000 * NS, T0 + 2070 * NS, Some((Ctl::Cl0sExit(1), 24)), false);
        c.lp_ts(0, T0 + 2100 * NS, T0 + 2117 * NS, TsKind::Ts2, val);
        assert_eq!(has(&c, "U4L-H9"), bad, "TS2 {val}");
    }
    for (val, bad) in [(5u8, false), (6, true)] {
        let mut c = exit_started(true);
        cl0s_to_phase(&mut c, 2);
        let _ = val;
        let mut c2 = exit_started(true);
        cl0s_to_phase(&mut c2, 1);
        c2.lp_block(1, T0 + 9000 * NS, T0 + 9070 * NS, Some((Ctl::Cl0sExit(2), 24)), false);
        c2.lp_ts(0, T0 + 9100 * NS, T0 + 9117 * NS, TsKind::Ts3, val);
        assert_eq!(has(&c2, "U4L-H9"), bad, "TS3 {val}");
        let _ = c;
    }
    for (ctr, bad) in [(0u8, false), (1, true)] {
        let mut c = exit_started(true);
        cl0s_to_phase(&mut c, 2);
        c.lp_block(1, T0 + 12000 * NS, T0 + 12070 * NS, Some((Ctl::Cl0sExit(3), 24)), false);
        c.lp_ts(0, T0 + 12100 * NS, T0 + 12117 * NS, TsKind::Ts4, ctr);
        assert_eq!(has(&c, "U4L-H9"), bad, "TS4 Counter {ctr}");
    }
}

// ---- H10 ------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn h10_link_recovery_not_before_480_us_and_not_after_700_us() {
    for (dt, bad) in [(T_TRAINING_ERROR_MIN - 1, true), (T_TRAINING_ERROR_MIN, false), (T_TRAINING_ERROR_MAX, false)] {
        let mut c = exit_started(true);
        c.lp_elt(0, T0 + dt);
        assert_eq!(has(&c, "U4L-H10"), bad, "ELT_Recovery at {dt}");
    }
    for (t, bad) in [(T0 + T_TRAINING_ERROR_MAX, false), (T0 + T_TRAINING_ERROR_MAX + 1, true)] {
        let mut c = exit_started(true);
        // keep the responder quiet: a line error was injected
        c.note_line_error(0, T0 + 1000);
        c.lp_tick(t);
        assert_eq!(has(&c, "U4L-H10"), bad, "no recovery at {t}");
    }
    // a Link Recovery in time ends the wait
    let mut c = exit_started(true);
    c.note_line_error(0, T0 + 1000);
    c.lp_elt(0, T0 + 600 * US);
    c.lp_tick(T0 + 5 * MS);
    assert!(!has(&c, "U4L-H10"));
    // the Port that is back in CL0 needs none: the first block after TS4(Fh)
    let mut c = exit_started(true);
    c.lp_block(0, T0 + 400 * US, T0 + 400 * US + 70 * NS, None, true);
    c.lp_tick(T0 + 5 * MS);
    assert!(!has(&c, "U4L-H10"));
}

#[test]
fn h10_without_link_recovery_a_disconnect_after_tTrainingAbort2() {
    // tscale 1000: tTrainingAbort2 = 100 us, late at 150 us
    let abort2 = 100 * MS / 1000;
    for (t, bad) in [(T0 + abort2 * 3 / 2, false), (T0 + abort2 * 3 / 2 + 1, true)] {
        let mut c = chk(true, false);
        c.lp_set_off(0, T0 - 1_000_000, 1);
        c.lp_lfps_rise(0, T0);
        c.note_line_error(0, T0 + 1000);
        c.lp_tick(t);
        assert_eq!(has(&c, "U4L-H10"), bad, "at {t}");
    }
}

// ---- the other direction, the phases that a first test left out ------------------------------------------------------------------------------------

fn exit_started_by(init: usize, a_is_dfp: bool) -> Checker {
    let mut c = chk(a_is_dfp, true);
    c.lp_set_off(init, T0 - 1_000_000, 1);
    c.lp_lfps_rise(init, T0);
    c
}

#[test]
fn h6_the_responder_is_the_direction_the_initiator_is_not() {
    // tTrainingTransition of the responding Router: 7 us for the Host Router (the DFP), 1 us for a Device Router
    for (init, a_dfp, lim) in [(1usize, true, T_TRAINING_TRANSITION_MAX_HOST), (0, true, T_TRAINING_TRANSITION_MAX_DEVICE), (1, false, T_TRAINING_TRANSITION_MAX_DEVICE), (0, false, T_TRAINING_TRANSITION_MAX_HOST)] {
        for (t, bad) in [(T0 + lim, false), (T0 + lim + 1, true)] {
            let mut c = exit_started_by(init, a_dfp);
            c.lp_tick(t);
            assert_eq!(has(&c, "U4L-H6"), bad, "initiator {init} a_is_dfp {a_dfp} at {t}");
        }
    }
}

#[test]
fn h6_a_missing_phase_01t_is_late_after_tWarmUpCL0s_plus_tTrainingTransition() {
    for (dt, bad) in [(50 * US + T_TRAINING_TRANSITION_MAX_DEVICE, false), (50 * US + T_TRAINING_TRANSITION_MAX_DEVICE + 1, true)] {
        let mut c = exit_started(true);
        c.lp_block(1, T0 + 200 * NS, T0 + 270 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
        let ts_done = T0 + 700 * NS;
        c.lp_ts(0, ts_done - 17 * NS, ts_done, TsKind::Ts1, 2);
        c.lp_tick(ts_done + dt);
        assert_eq!(has(&c, "U4L-H6"), bad, "dt {dt}");
    }
}

#[test]
fn h6_a_missing_phase_10t_is_late_too() {
    let mut c = exit_started(true);
    cl0s_to_phase(&mut c, 2);
    c.lp_tick(T0 + 1 * MS);
    assert!(has(&c, "U4L-H6"));
}

#[test]
fn h5_a_block_that_starts_at_the_instant_of_its_event_is_not_early() {
    let mut c = exit_started(true);
    c.lp_block(1, T0, T0 + 70 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    assert!(!has(&c, "U4L-H5"));
}

#[test]
fn h5_cl0s_exit_ordered_sets_belong_to_the_responder_of_a_cl0s_exit() {
    // a CL1 / CL2 exit (both directions are off): no CL0s_EXIT Ordered Sets
    let mut c = chk(true, true);
    c.lp_set_off(0, T0 - 1_000_000, 1);
    c.lp_set_off(1, T0 - 1_000_000, 1);
    c.lp_lfps_rise(0, T0);
    c.lp_block(1, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    assert!(has(&c, "U4L-H5"), "in a CL1 exit");
    // the initiator's own direction
    let mut c = exit_started(true);
    c.lp_block(0, T0 + 500 * NS, T0 + 570 * NS, Some((Ctl::Cl0sExit(0), 24)), false);
    assert!(has(&c, "U4L-H5"), "from the initiator");
}

#[test]
fn h8_only_the_first_lfps_of_the_responder_is_timed() {
    let mut c = chk(true, true);
    c.lp_set_off(0, T0 - 1_000_000, 1);
    c.lp_set_off(1, T0 - 1_000_000, 1);
    c.lp_lfps_rise(0, T0);
    c.lp_lfps_rise(1, T0 + 1000 * NS);
    c.lp_lfps_end(1, T0 + 2000 * NS);
    c.lp_lfps_rise(1, T0 + 100 * T_WARMUP_CL1_MAX);
    assert!(!has(&c, "U4L-H8"));
}

// ---- H8 through a Re-timer: the answer is timed from the LFPS that arrived, not from the one the partner drove -----------------------------------------------

#[test]
fn h8_with_a_retimer_the_first_lfps_of_the_responder_is_timed_from_the_lfps_that_arrived_at_it() {
    for (kind, lim) in [(1u8, T_WARMUP_CL1_MAX), (2, T_WARMUP_CL2_MAX)] {
        for (dt, bad) in [(lim, false), (lim + 1, true)] {
            let mut c = Checker::new(CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, retimers: 1, ..CheckCfg::default() });
            c.assume_gen(0, Gen::G4);
            c.assume_gen(1, Gen::G4);
            c.lp_set_off(0, T0 - 1_000_000, kind);
            c.lp_set_off(1, T0 - 1_000_000, kind);
            c.lp_lfps_rise(0, T0);
            // the Re-timer forwards the LFPS: it arrives at Port B 9 us after Port A drove it
            let arrive = T0 + 9 * US;
            let mut at_b = Pins::IDLE;
            at_b.lane[0] = Word::lfps(true);
            c.feed_arrival(arrive, &Pins::IDLE, &at_b);
            c.lp_lfps_rise(1, arrive + dt);
            assert_eq!(has(&c, "U4L-H8"), bad, "kind {kind} dt {dt}");
        }
    }
}
