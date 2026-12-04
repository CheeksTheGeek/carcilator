// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Gen 2 / Gen 3 low power machine of the Port (`port/clx.rs`, USB4 4.2.1.6) at the exact instant and count of every decision. The line unit grid (6600 ps) never lands on most of the
//! defined times (500 ns, 1700 ns, 300 ns, 1500 ns ... are no whole units), so these tests bring a Link up and then drive the Port A directly through the `test_clx_*` hooks at chosen
//! instants and with chosen Ordered Sets: a decision `<` against `<=` is visible only when the instant lands on the limit. They were written for the survivors of
//! `tools/usb4-ll/mutate_port.py` on `port/clx.rs` (docs/ref/usb4-ll/mutation-report.md).
mod common;
use common::Pair;
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::lane::Rx23;
use usb4_ll::line::*;
use usb4_ll::port::{fault, Clx, ClxSt, Port};
use usb4_ll::t::*;

/// A Link of `lanes` lanes at Gen 2 / Gen 3 in CL0 on both Lanes (bonded when it has two and `bond`), with no CLx entry of its own. Port A has the CL1 enabled (kind 1 requests).
fn link(lanes: usize, gen3: bool, bond: bool) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.gen3 = gen3;
        c.rsfec2 = false;
        c.rsfec3 = false;
        c.ll.cl1_enable = true;
    }
    a.ll.lane_bonding = lanes == 2 && bond;
    let mut p = Pair::new(a, b);
    let want_bond = lanes == 2 && bond;
    assert!(
        p.run_until(|p| (0..lanes).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0) && (!want_bond || (p.a.bonded && p.b.bonded)), 150 * MS),
        "no CL0\n{}",
        p.dump()
    );
    p.run_until(|_| false, 5 * US);
    p
}

fn lfps(level: bool) -> Pins {
    let mut p = Pins::IDLE;
    p.lane[0] = Word::lfps(level);
    p
}

fn idle() -> Pins {
    Pins::IDLE
}

/// Put Port A into the Low state of `kind` entered at `since` (`tx_off`: its transmitter is off) with the exit LFPS allowed `ok_after` later.
fn low(a: &mut Port, kind: u8, tx_off: bool, since: u64, ok_after: u64) {
    a.clx = Clx::new();
    a.lane[0].run = [0; 8];
    a.clx.st = ClxSt::Low { kind, tx_off, rx_off: !tx_off || kind != 0, since, lfps_ok_at: since + ok_after };
    a.clx.low_kind = kind;
}

/// Feed the two LFPS cycles of an exit (3 line units high, 3 low, 6600 ps each) so that the rising edge of the second cycle falls at `at`.
fn two_cycles_ending_at(a: &mut Port, at: u64) {
    for (dt, lvl) in [(39_600, true), (33_000, true), (26_400, true), (19_800, false), (13_200, false), (6_600, false)] {
        a.t_now = at - dt;
        a.test_clx_low_tick(&lfps(lvl));
    }
    a.t_now = at;
    a.test_clx_low_tick(&lfps(true));
}

// ---- the entry decision `clx_tick` (4.2.1.6.1.2, Table 4-73 tCLxRetry) ---------------------------------------------------------------------------------------

fn starts(a: &mut Port, t: u64) -> bool {
    a.clx.st = ClxSt::None;
    a.clx.requested = None;
    a.t_now = t;
    a.test_clx_tick();
    let s = matches!(a.clx.st, ClxSt::Req(1));
    a.clx.st = ClxSt::None;
    s
}

#[test]
fn the_entry_starts_exactly_one_delay_after_cl0() {
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(100_000);
    assert!(!starts(a, t0 + 100_000 - 1), "one ps before the delay ends");
    assert!(starts(a, t0 + 100_000), "the instant the delay ends");
    assert!(starts(a, t0 + 100_001));
}

#[test]
fn the_entry_after_a_cl_nack_waits_tclxretry_and_the_retry_defect_300_ns() {
    // USB4 4.2.1.6.1.2 / Table 4-73: no new request for tCLxRetry (1.5 us) after a CL_NACK; the RETRY_FAST defect (U4L-L7) retries after 300 ns (defined here)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(0);
    let n = t0 + 10_000;
    a.clx.nack_t = n;
    assert!(!starts(a, n + T_CLX_RETRY_MIN - 1));
    assert!(starts(a, n + T_CLX_RETRY_MIN), "the instant tCLxRetry ends");
    a.cfg.fault = fault::RETRY_FAST;
    assert!(!starts(a, n + 300 * NS - 1), "299.999 ns after the CL_NACK");
    assert!(starts(a, n + 300 * NS), "300 ns after the CL_NACK");
    // no CL_NACK seen: the defect has nothing to shorten
    a.clx.nack_t = 0;
    a.clx.t_cl0 = t0;
    assert!(starts(a, t0 + 5), "no retry time without a CL_NACK");
}

#[test]
fn the_entry_waits_for_the_absolute_start_time() {
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(0);
    let at = t0 + 1_000_000;
    a.cfg.clx_at = Some(at);
    assert!(!starts(a, at - 1));
    assert!(starts(a, at), "the instant `clx_at` is reached");
}

#[test]
fn the_entry_waits_for_the_transport_layer_busy_instant_and_for_queued_data() {
    // the Transport Layer is in use until `tl_busy_until`, and data queued after a busy period is sent first (defined here, as at Gen 4: `a_gen_4_clx_entry_waits_for_...`)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(0);
    let busy = t0 + 2_000_000;
    a.tl_busy_until = busy;
    assert!(!starts(a, busy - 1), "still busy");
    assert!(starts(a, busy), "the instant the Transport Layer stops being busy");
    // queued data after a busy period
    a.tl_tx.extend(std::iter::repeat_n(0x5Au8, 16));
    assert!(!starts(a, busy + 10 * US), "data queued after a busy period");
    a.tl_tx.clear();
    assert!(starts(a, busy + 10 * US), "nothing queued");
    // the busy instant was never set: queued data does not hold the entry
    a.tl_busy_until = 0;
    a.tl_tx.extend(std::iter::repeat_n(0x5Au8, 16));
    assert!(starts(a, busy + 10 * US), "no busy instant: the Transport Layer is not in use");
}

#[test]
fn a_bonded_link_enters_only_after_the_de_skew_ordered_set_and_an_unbonded_one_not_at_all() {
    // USB4 4.2.1.6.1.2 / 4.2.2.2: a Symmetric Link runs the flow on both Lanes together; before the De-skew Ordered Set of the bonding its lanes are not yet a pair
    let mut p = link(2, true, true);
    let a = &mut p.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(0);
    a.lane[0].deskew_sent = true;
    assert!(starts(a, t0 + 10 * US), "bonded, De-skew Ordered Set sent");
    a.lane[0].deskew_sent = false;
    assert!(!starts(a, t0 + 10 * US), "bonded but the De-skew Ordered Set has not been sent");
    // two lanes, no bonding: no Symmetric Link, no entry
    let mut q = link(2, true, false);
    let a = &mut q.a;
    let t0 = a.lane[0].t_enter;
    a.clx.t_cl0 = t0;
    a.cfg.clx_delay = Some(0);
    a.lane[0].deskew_sent = true;
    assert!(!starts(a, t0 + 10 * US), "two Lanes that never bonded");
}

// ---- the entry flow: request / hold / shutdown ---------------------------------------------------------------------------------------------------------

fn sync_of(a: &mut Port, f: impl FnOnce(&mut Port)) -> u8 {
    a.lane[0].tx23.q.clear();
    f(a);
    a.lane[0].tx23.q.back().expect("a unit was queued").s
}

#[test]
fn the_back_to_back_defect_sends_data_first_and_alternates() {
    // U4L-L1 (4.2.1.6.1.2): CL1_REQ back to back; the REQ_DATA defect puts a Data Symbol between the requests: the first refill after the start is data, the next the request
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s_os = sync_of(a, |a| a.lane[0].tx23.os(Os::Cl1Req));
    let s_data = sync_of(a, |a| a.lane[0].tx23.data(&[0u8; 16]));
    assert_ne!(s_os, s_data, "an Ordered Set block and a data block differ in the sync bits");
    a.cfg.fault = fault::REQ_DATA;
    a.clx.st = ClxSt::Req(1);
    let mut seq = Vec::new();
    for _ in 0..4 {
        a.lane[0].tx23.q.clear();
        assert!(a.test_clx_refill23(0));
        seq.push(a.lane[0].tx23.q.back().unwrap().s);
    }
    assert_eq!(seq, vec![s_data, s_os, s_data, s_os]);
    // without the defect every refill is the request
    a.cfg.fault = 0;
    for _ in 0..3 {
        a.lane[0].tx23.q.clear();
        assert!(a.test_clx_refill23(0));
        assert_eq!(a.lane[0].tx23.q.back().unwrap().s, s_os);
    }
}

#[test]
fn the_late_tx_off_defect_holds_the_transmitter_300_ns_and_then_shuts_it_down() {
    // U4L-L6 (Table 4-73 tTxOff 100 ns): the TXOFF_LATE defect keeps Transport Layer data going for 300 ns (defined here) after the last CL_OFF
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t = a.t_now + 1_000;
    a.cfg.fault = fault::TXOFF_LATE;
    a.clx.st = ClxSt::Off { left: 1, kind: 1 };
    a.t_now = t;
    assert!(a.test_clx_refill23(0));
    assert_eq!(a.test_clx_hold(), Some((t + 300 * NS, 1)), "the hold ends 300 ns after the last CL_OFF");
    a.t_now = t + 300 * NS - 1;
    assert!(a.test_clx_refill23(0));
    assert!(a.test_clx_hold().is_some() && matches!(a.clx.st, ClxSt::Off { .. }), "299.999 ns: still holding");
    assert!(a.lane[0].tx_on);
    a.t_now = t + 300 * NS;
    assert!(a.test_clx_refill23(0));
    assert!(a.test_clx_hold().is_none(), "the hold ends");
    assert!(matches!(a.clx.st, ClxSt::Low { kind: 1, tx_off: true, .. }), "{:?}", a.clx.st);
    assert!(!a.lane[0].tx_on && a.lane[0].st == AdapterState::Cl1);
}

#[test]
fn the_low_state_records_the_transmitter_off_the_receiver_state_and_the_earliest_lfps() {
    // 4.2.1.6.1.2: the requester shuts its transmitter down after the last CL_OFF and its receiver on the CLx_ACK (CL1 / CL2; CL0s keeps it); Table 4-73: tEnterLFPS1 (400 .. 500 ns)
    // after the transmitter went off for CL1 / CL2, tEnterLFPS4 (1700 .. 2000 ns) for CL0s
    let mut p = link(1, true, false);
    let a = &mut p.a;
    for (kind, ok, rx_off, st) in [(1u8, T_ENTER_LFPS1_MAX_G23, true, AdapterState::Cl1), (2, T_ENTER_LFPS1_MAX_G23, true, AdapterState::Cl2), (0, T_ENTER_LFPS4_MIN, false, AdapterState::Cl0s)] {
        let t = a.t_now + 777;
        a.clx = Clx::new();
        a.lane[0].st = AdapterState::Cl0;
        a.lane[0].tx_on = true;
        a.clx.st = ClxSt::Off { left: 1, kind };
        a.t_now = t;
        assert!(a.test_clx_refill23(0));
        assert_eq!(a.clx.st, ClxSt::Low { kind, tx_off: true, rx_off, since: t, lfps_ok_at: t + ok }, "kind {kind}");
        assert_eq!(a.lane[0].st, st);
        assert_eq!(a.clx.low_kind, kind);
    }
}

#[test]
fn the_slow_off_defect_sends_the_first_cl_off_2_us_after_the_ack() {
    // U4L-L5 (Table 4-73 tCLxResponse 800 ns): the SLOW_OFF defect answers the CLx_ACK 2 us late (defined here)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t = a.t_now + 4_321;
    a.cfg.fault = fault::SLOW_OFF;
    a.clx.st = ClxSt::Req(1);
    a.clx.req_produced = true;
    a.t_now = t;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Ack));
    assert!(matches!(a.clx.st, ClxSt::Req(1)), "the CL_OFF run does not start at once");
    assert_eq!(a.test_clx_slow_off().map(|s| s.0), Some(t + 2 * US));
    a.t_now = t + 2 * US - 1;
    a.test_clx_step(&idle());
    assert!(matches!(a.clx.st, ClxSt::Req(1)), "1999.999 ns");
    a.t_now = t + 2 * US;
    a.test_clx_step(&idle());
    assert_eq!(a.clx.st, ClxSt::Off { left: 375, kind: 1 });
    assert!(!a.lane[0].rx_on, "a CL1 requester shuts its receiver down");
}

#[test]
fn the_slow_ack_defect_answers_the_request_20_us_late() {
    // U4L-L4 (Table 4-73 tCLxRequest: 14 us Host Router, 2 us Device Router): the SLOW_ACK defect answers 20 us late (defined here)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let t = a.t_now + 4_321;
    a.cfg.fault = fault::SLOW_ACK;
    a.clx = Clx::new();
    a.t_now = t;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert_eq!(a.clx.st, ClxSt::None, "not answered at once");
    assert_eq!(a.test_clx_slow().map(|s| s.0), Some(t + 20 * US));
    a.t_now = t + 20 * US - 1;
    a.test_clx_step(&idle());
    assert_eq!(a.clx.st, ClxSt::None, "19.999 us");
    a.t_now = t + 20 * US;
    a.test_clx_step(&idle());
    assert!(matches!(a.clx.st, ClxSt::Ack { ack: Os::Cl1Ack, left: 375, off: true, kind: 1 }), "{:?}", a.clx.st);
}

// ---- requests that arrive after the exchange was answered (4.2.1.6.1.2) -----------------------------------------------------------------------------------

fn objecting_a(p: &mut Pair) -> &mut Port {
    p.a.cfg.ll.cl1_enable = false;
    p.a.cfg.ll.cl2_enable = false;
    p.a.cfg.ll.cl0s_enable = false;
    &mut p.a
}

#[test]
fn request_ordered_sets_that_go_on_arriving_after_a_cl_nack_belong_to_that_exchange_and_a_new_one_after_a_pause_is_answered() {
    // 4.2.1.6.1.2: a Port without a request of its own answers a request; the request Ordered Sets still arriving after its CL_NACK run belong to the exchange (T_CLX_CROSS_QUIET,
    // defined here: 700 ns without one ends it); one after a longer pause is a new request and is answered again
    let mut p = link(1, true, false);
    let a = objecting_a(&mut p);
    let t = a.t_now + 100;
    a.clx = Clx::new();
    a.t_now = t;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert!(matches!(a.clx.st, ClxSt::Ack { ack: Os::ClNack, left: 16, .. }), "the first request is rejected: {:?}", a.clx.st);
    assert_eq!(a.clx.requested, Some(255));
    // the NACK run is over; a request Ordered Set one unit later is a tail of the same exchange
    a.clx.st = ClxSt::None;
    a.t_now = t + TICK_G23_PS;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert_eq!(a.clx.st, ClxSt::None, "a trailing request Ordered Set is not answered again");
    assert_eq!(a.clx.requested, Some(255));
    // after exactly T_CLX_CROSS_QUIET without a request the next one is new
    a.clx.req_rx_t = a.t_now;
    a.t_now += T_CLX_CROSS_QUIET - 1;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert_eq!(a.clx.req_gap, T_CLX_CROSS_QUIET - 1);
    assert_eq!(a.clx.st, ClxSt::None, "699.999 ns of quiet: the same exchange");
    a.clx.requested = Some(255);
    a.clx.req_rx_t = a.t_now;
    a.t_now += T_CLX_CROSS_QUIET;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert_eq!(a.clx.req_gap, T_CLX_CROSS_QUIET);
    assert!(matches!(a.clx.st, ClxSt::Ack { ack: Os::ClNack, left: 16, .. }), "700 ns of quiet: a new request, answered: {:?}", a.clx.st);
    // a request after a long pause, requested = 255 still set
    a.clx.st = ClxSt::None;
    a.clx.requested = Some(255);
    a.clx.req_rx_t = a.t_now;
    a.t_now += 2 * US;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert!(matches!(a.clx.st, ClxSt::Ack { ack: Os::ClNack, .. }), "2 us of quiet: a new request");
}

#[test]
fn the_first_request_of_a_port_without_the_answered_mark_is_answered_whatever_its_gap() {
    // `requested` None: no exchange is pending, so even a request one unit after another (gap smaller than the quiet time) is a new one
    let mut p = link(1, true, false);
    let a = objecting_a(&mut p);
    let t = a.t_now + 100;
    a.clx = Clx::new();
    a.clx.req_rx_t = t - TICK_G23_PS;
    a.t_now = t;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert!(matches!(a.clx.st, ClxSt::Ack { ack: Os::ClNack, .. }), "{:?}", a.clx.st);
}

#[test]
fn crossing_requests_of_kind_2_and_1_are_answered_by_the_requester_of_2_only_with_cl1_ack() {
    // 4.2.1.6.1.2 (responding Port, second and third bullet; U4L-L12): CL2_REQ sent and CL1_REQ received: CL1_ACK; CL1_REQ sent and CL2_REQ received: no answer
    let mut p = link(1, true, false);
    let a = &mut p.a;
    a.clx = Clx::new();
    a.clx.st = ClxSt::Req(2);
    a.clx.req_produced = true;
    a.t_now += 100;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    assert_eq!(a.clx.st, ClxSt::Ack { ack: Os::Cl1Ack, left: 375, off: true, kind: 1 });
    a.clx.st = ClxSt::Req(1);
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl2Req));
    assert_eq!(a.clx.st, ClxSt::Req(1), "a CL2_REQ while requesting CL1: no response");
}

// ---- low power: exit ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_exit_lfps_of_the_port_that_went_off_starts_at_the_later_of_its_delay_and_tenterlfps() {
    // Table 4-73: tEnterLFPS1 500 ns (CL1 / CL2) / tEnterLFPS4 1700 ns (CL0s TX) after the transmitter went off; the exit also waits for the Port's own exit delay (defined here)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s = a.t_now + 1_000;
    for (kind, ok) in [(1u8, T_ENTER_LFPS1_MAX_G23), (0, T_ENTER_LFPS4_MIN)] {
        let exit = |a: &mut Port, d: u64, now: u64| {
            low(a, kind, true, s, ok);
            a.cfg.clx_exit_delay = Some(d);
            a.t_now = now;
            a.test_clx_low_tick(&idle());
            matches!(a.clx.st, ClxSt::ExitLfps { cycles: 0, t0 } if t0 == now)
        };
        // the exit delay is the later: nothing before it, everything after
        let d = ok + 700_000;
        assert!(!exit(a, d, s + d - 1), "kind {kind}: 1 ps before the exit delay");
        assert!(exit(a, d, s + d), "kind {kind}: at the exit delay");
        // tEnterLFPS is the later
        assert!(!exit(a, 0, s + ok - 1), "kind {kind}: 1 ps before LFPS may be enabled");
        assert!(exit(a, 0, s + ok), "kind {kind}: when LFPS may be enabled");
    }
}

#[test]
fn only_the_port_whose_transmitter_is_off_or_that_is_in_cl1_cl2_starts_the_exit_itself() {
    // 4.2.1.6.5.1: the Port in CL0s (RX) has its transmitter on and does not start the exit (the CL0s (TX) Port does); CL1 / CL2 are left by the requester and the responder alike
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s = a.t_now + 1_000;
    for (kind, tx_off, exits) in [(0u8, false, false), (0, true, true), (1, true, true), (2, true, true)] {
        low(a, kind, tx_off, s, T_ENTER_LFPS1_MAX_G23);
        a.cfg.clx_exit_delay = Some(0);
        a.t_now = s + 10 * US;
        a.test_clx_low_tick(&idle());
        assert_eq!(matches!(a.clx.st, ClxSt::ExitLfps { .. }), exits, "kind {kind} tx_off {tx_off}");
    }
}

#[test]
fn the_lfps_detection_counts_the_rising_edges_and_needs_two_cycles_not_earlier_than_tenterlfps() {
    // 4.2.1.6.5.1 step 1 of the responder: "Upon detecting 2 LFPS cycles" (LFPS_DETECT_CYCLES); the response is not before the LFPS may be enabled
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s = a.t_now + 100_000;
    let ok_after = T_ENTER_LFPS1_MAX_G23;
    let ok = s + ok_after;
    // one cycle: counted at its rising edge at the first high unit, the time of the first edge is kept, the detection waits for the second
    low(a, 1, true, s, ok_after);
    a.t_now = ok + 1_000_000;
    a.test_clx_low_tick(&lfps(true));
    assert_eq!((a.clx.lfps_rx, a.clx.lfps_rx_t0), (1, ok + 1_000_000), "counted at the rising edge itself");
    for k in 1..3u64 {
        a.t_now = ok + 1_000_000 + k * TICK_G23_PS;
        a.test_clx_low_tick(&lfps(true));
    }
    for k in 3..6u64 {
        a.t_now = ok + 1_000_000 + k * TICK_G23_PS;
        a.test_clx_low_tick(&lfps(false));
    }
    assert_eq!(a.clx.lfps_rx, 1, "one cycle is one rising edge, not one count per unit");
    assert!(matches!(a.clx.st, ClxSt::Low { .. }), "one cycle is no detection");
    // the second cycle: detected at its rising edge, the first edge's time is kept
    a.t_now = ok + 1_000_000 + 6 * TICK_G23_PS;
    a.test_clx_low_tick(&lfps(true));
    assert_eq!((a.clx.lfps_rx, a.clx.lfps_rx_t0), (2, ok + 1_000_000), "the time of the first edge stays");
    assert!(matches!(a.clx.st, ClxSt::RespWarm { .. }), "two cycles: detected at the rising edge of the second");
    // two cycles whose second rising edge is exactly at the earliest LFPS instant: detected; the same one picosecond earlier: not yet
    for (at, detected) in [(ok - 1, false), (ok, true)] {
        low(a, 1, true, s, ok_after);
        two_cycles_ending_at(a, at);
        assert_eq!(matches!(a.clx.st, ClxSt::RespWarm { .. }), detected, "second rising edge at {at} (earliest {ok})");
    }
}

#[test]
fn a_responder_answers_after_the_port_defined_warm_up_and_enables_its_receiver_170_ns_after_the_detection() {
    // CL1 10 us, CL2 100 us (defined here, inside Table 4-73 tWarmUpCL1 21 us / tWarmUpCL2 250 us); the receiver is enabled tCLxIdleRx (130 ns) + 40 ns (defined here) after the detection
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s = a.t_now + 100_000;
    let ok = s + T_ENTER_LFPS1_MAX_G23;
    for (kind, warm, cl2) in [(1u8, 10 * US, false), (2, 100 * US, true)] {
        low(a, kind, true, s, T_ENTER_LFPS1_MAX_G23);
        two_cycles_ending_at(a, ok + 5_000);
        let now = ok + 5_000;
        assert_eq!(a.clx.st, ClxSt::RespWarm { until: now + warm, cl2 }, "kind {kind}");
        assert_eq!(a.test_clx_rx_enable_at(), Some(now + T_CLX_IDLE_RX_MIN + 40 * NS), "kind {kind}");
    }
}

#[test]
fn the_warm_up_ends_at_exactly_its_time() {
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let u = a.t_now + 100_000;
    a.clx = Clx::new();
    a.clx.st = ClxSt::RespWarm { until: u, cl2: false };
    a.t_now = u - 1;
    a.test_clx_low_tick(&idle());
    assert!(matches!(a.clx.st, ClxSt::RespWarm { .. }));
    a.t_now = u;
    a.test_clx_low_tick(&idle());
    assert_eq!(a.clx.st, ClxSt::RespLfps { cycles: 0 });
}

#[test]
fn a_cl0s_rx_port_that_detects_the_lfps_turns_to_cl0_and_waits_for_the_slos_and_a_cl0s_tx_port_responds_like_cl1() {
    // 4.2.1.6.5.1 (responder steps 1 .. 3): the Lane Adapter in CL0s (RX) enables its receiver, keeps its transmitter on and waits for 3 back-to-back SLOS Symbols; a Port whose
    // transmitter is off answers the LFPS like a CL1 / CL2 Port
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let s = a.t_now + 100_000;
    let ok = s + T_ENTER_LFPS5_MIN;
    let now = ok + 3_000;
    low(a, 0, false, s, T_ENTER_LFPS5_MIN);
    two_cycles_ending_at(a, now);
    assert_eq!(a.clx.st, ClxSt::None);
    assert_eq!(a.clx.x0s, 3, "waits for the SLOS");
    assert_eq!(a.lane[0].st, AdapterState::Cl0);
    assert_eq!(a.clx.lfps_rx, 0);
    assert_eq!(a.test_clx_rx_enable_at(), Some(now + T_CLX_IDLE_RX_MIN + 40 * NS));
    // the same detection at a CL0s Port whose transmitter is off
    a.lane[0].st = AdapterState::Cl0s;
    low(a, 0, true, s, T_ENTER_LFPS5_MIN);
    two_cycles_ending_at(a, now);
    assert_eq!(a.clx.st, ClxSt::RespWarm { until: now + 10 * US, cl2: false });
    assert_eq!(a.lane[0].st, AdapterState::Cl0s);
}

#[test]
fn a_two_lane_link_arms_the_de_skew_of_its_receivers_only_when_bonded() {
    // 4.2.1.6.5.1 step 9 / 4.3.1.5: a Symmetric Link resumes with the De-skew Ordered Set and loads the lane seeds; two Single-Lane Links have none
    for (bond, armed) in [(true, true), (false, false)] {
        let mut p = link(2, true, bond);
        let a = &mut p.a;
        let s = a.t_now + 100_000;
        let now = s + T_ENTER_LFPS5_MIN + 3_000;
        low(a, 0, false, s, T_ENTER_LFPS5_MIN);
        two_cycles_ending_at(a, now);
        assert_eq!(a.clx.x0s, 3);
        for l in 0..2 {
            assert_eq!(a.lane[l].rx23.deskew_seed.is_some(), armed, "bond {bond} lane {l}");
            if armed {
                assert_eq!(a.lane[l].rx23.deskew_need, 2, "Gen 3: the De-skew Ordered Set twice");
                assert_eq!(a.lane[l].rx23.deskew_cnt, 0);
            }
        }
    }
}

// ---- the exit LFPS burst and the idle after it -------------------------------------------------------------------------------------------------------

/// Run refills of lane 0 until the state leaves `ExitLfps`; returns the number of cycles sent and the state.
fn burst(a: &mut Port, low_kind: u8, lfps_rx: u32) -> (u32, ClxSt, u64) {
    let t = a.t_now + 3_333;
    a.clx = Clx::new();
    a.clx.low_kind = low_kind;
    a.clx.lfps_rx = lfps_rx;
    a.clx.st = ClxSt::ExitLfps { cycles: 0, t0: t };
    a.lane[0].tx23.q.clear();
    a.t_now = t;
    let mut n = 0;
    while matches!(a.clx.st, ClxSt::ExitLfps { .. }) && n < 100 {
        assert!(a.test_clx_refill23(0));
        n += 1;
    }
    (n, a.clx.st, t)
}

#[test]
fn a_cl0s_exit_burst_is_16_cycles_and_a_cl1_cl2_exit_burst_ends_16_cycles_after_the_partners_lfps_was_seen() {
    // Table 4-73 / 4.2.1.6.5.1 step 1: at least 16 LFPS cycles (LFPS_MIN_CYCLES_INIT); CL1 / CL2: until the partner's LFPS is seen (4.2.1.6.5.4 step 1); the burst then goes idle for
    // tPreData (80 .. 120 ns; defined here: 100 ns after the last cycle ended)
    let mut p = link(1, true, false);
    let a = &mut p.a;
    let (n, st, t) = burst(a, 0, 0);
    assert_eq!(n, 16, "CL0s exit: exactly 16 cycles");
    assert_eq!(st, ClxSt::ExitIdle { until: t + 100 * NS + 6 * TICK_G23_PS });
    let (n, st, t) = burst(a, 1, 1);
    assert_eq!(n, 16, "CL1 exit with the partner's LFPS already seen: exactly 16 cycles");
    assert_eq!(st, ClxSt::ExitIdle { until: t + 100 * NS + 6 * TICK_G23_PS });
    // the partner's LFPS has not been seen: the burst goes on
    let (n, st, _) = burst(a, 1, 0);
    assert_eq!(n, 100, "no partner LFPS: the burst does not end");
    assert!(matches!(st, ClxSt::ExitLfps { cycles: 100, .. }), "{st:?}");
}

#[test]
fn a_response_burst_is_8_cycles_and_the_short_response_defect_2() {
    // U4L-L9 (4.2.1.6.5, Table 4-73 tLFPSDuration): the response burst has at least 5 cycles (LFPS_MIN_CYCLES_RESPONSE); this model sends 8 (defined here), the SHORT_RESP_LFPS defect 2
    for (f, want) in [(0u32, 8u32), (fault::SHORT_RESP_LFPS, 2)] {
        let mut p = link(1, true, false);
        let a = &mut p.a;
        let t = a.t_now + 3_333;
        a.cfg.fault = f;
        a.clx = Clx::new();
        a.clx.st = ClxSt::RespLfps { cycles: 0 };
        a.t_now = t;
        let mut n = 0;
        while matches!(a.clx.st, ClxSt::RespLfps { .. }) && n < 100 {
            assert!(a.test_clx_refill23(0));
            n += 1;
        }
        assert_eq!(n, want, "fault {f}");
        assert_eq!(a.clx.st, ClxSt::ExitIdle { until: t + 100 * NS + 6 * TICK_G23_PS });
    }
}

#[test]
fn the_exit_idle_lasts_exactly_until_its_end() {
    // 4.2.1.6.5.1 step 2: electrical idle for tPreData, then the Lane starts SLOS1 (CL0s) / Training.LOCK1 (CL1 / CL2)
    for low_kind in [0u8, 1] {
        let mut p = link(1, true, false);
        let a = &mut p.a;
        let u = a.t_now + 1_000_000;
        a.clx = Clx::new();
        a.clx.low_kind = low_kind;
        a.clx.st = ClxSt::ExitIdle { until: u };
        a.t_now = u - 1;
        assert!(a.test_clx_refill23(0));
        assert!(matches!(a.clx.st, ClxSt::ExitIdle { .. }), "kind {low_kind}: 1 ps before the end");
        assert!(!a.lane[0].tx_on);
        a.t_now = u;
        assert!(a.test_clx_refill23(0));
        assert_eq!(a.clx.st, ClxSt::None, "kind {low_kind}: the idle is over");
        assert!(a.lane[0].tx_on);
        assert_eq!(a.clx.x0s == 1, low_kind == 0);
    }
}

// ---- CL0s exit: receive side --------------------------------------------------------------------------------------------------------------------------

fn ts2() -> Rx23 {
    Rx23::Ts(Ts::new(true, 0, 0))
}

fn ts1() -> Rx23 {
    Rx23::Ts(Ts::new(false, 0, 0))
}

#[test]
fn the_cl0s_exit_initiator_leaves_slos1_on_the_second_ts2_and_keeps_it_ttxslos() {
    // 4.2.1.6.5.1.1 step 4 (ECN "Adding Minimum SLOS time on CLx Exit"): "On detection of 2 back-to-back TS2 Ordered Sets, continue sending SLOS1 for tTxSLOS time" (200 ns Gen 2, 100 ns Gen 3)
    for (gen3, tx_slos) in [(false, T_TX_SLOS_MIN_G2), (true, T_TX_SLOS_MIN_G3)] {
        let mut p = link(1, gen3, false);
        let a = &mut p.a;
        let t = a.t_now + 1_000;
        a.clx = Clx::new();
        a.clx.x0s = 1;
        a.t_now = t;
        // one TS2: no detection
        a.lane[0].run[5] = 1;
        a.test_clx_x0s_on_item(0, &ts2());
        assert_eq!(a.clx.x0s, 1, "gen3 {gen3}: one TS2");
        // two back-to-back TS2, but the item is not a TS2 (a TS1): no detection
        a.lane[0].run[5] = 2;
        a.test_clx_x0s_on_item(0, &ts1());
        assert_eq!(a.clx.x0s, 1, "gen3 {gen3}: a TS1 is no TS2");
        a.test_clx_x0s_on_item(0, &Rx23::Os(Os::Skip));
        assert_eq!(a.clx.x0s, 1);
        a.test_clx_x0s_on_item(0, &ts2());
        assert_eq!(a.clx.x0s, 5, "gen3 {gen3}: the second TS2");
        assert_eq!(a.clx.x0s_t, t + tx_slos, "gen3 {gen3}: SLOS1 goes on for tTxSLOS");
    }
}

#[test]
fn the_cl0s_exit_responder_sends_ts2_after_3_back_to_back_slos_symbols() {
    // 4.2.1.6.5.1 step 3 of the responder: "On detection of 3 back-to-back SLOS Symbols ... transmit 16 TS2 Ordered Sets"
    let mut p = link(1, true, false);
    let a = &mut p.a;
    a.clx = Clx::new();
    a.clx.x0s = 3;
    a.clx.x0s_sent = 5;
    let slos = Rx23::Slos { two: false, n: 0 };
    a.lane[0].run[0] = 2;
    a.test_clx_x0s_on_item(0, &slos);
    assert_eq!(a.clx.x0s, 3, "two SLOS Symbols");
    a.lane[0].run[0] = 3;
    a.test_clx_x0s_on_item(0, &ts2());
    assert_eq!(a.clx.x0s, 3, "three in a row, but this is no SLOS Symbol");
    a.test_clx_x0s_on_item(0, &slos);
    assert_eq!(a.clx.x0s, 4);
    assert_eq!(a.clx.x0s_sent, 0, "the 16 TS2 are counted from here");
    // lane 1 never drives the machine
    a.clx.x0s = 3;
    a.lane[0].run[0] = 3;
    a.test_clx_x0s_on_item(1, &slos);
    assert_eq!(a.clx.x0s, 3);
}

#[test]
fn the_cl0s_exit_ends_when_2_ts2_were_received_and_16_sent() {
    // 4.2.1.6.5.1 step 4 / 4.2.1.6.5.1.1: "On detection of 2 back-to-back TS2 Ordered Sets, transition to CL0 state" after at least 16 TS2 were sent
    for x0s in [2u8, 4] {
        for (lat, sent, done) in [(2u32, 16u32, true), (3, 17, true), (1, 16, false), (2, 15, false), (0, 0, false), (1, 15, false)] {
            let mut p = link(1, true, false);
            let a = &mut p.a;
            let t = a.t_now + 1_000;
            a.clx = Clx::new();
            a.clx.x0s = x0s;
            a.clx.x0s_sent = sent;
            a.lane[0].lat[5] = lat;
            a.lane[0].st = AdapterState::Cl0s;
            a.lane[0].deskew_sent = true;
            a.t_now = t;
            a.test_clx_x0s_on_item(0, &Rx23::Os(Os::Skip));
            assert_eq!(a.clx.x0s == 0, done, "x0s {x0s} lat {lat} sent {sent}");
            if done {
                assert_eq!((a.clx.exited, a.clx.t_cl0), (1, t));
                assert_eq!(a.lane[0].st, AdapterState::Cl0);
                assert!(a.lane[0].tx_on && a.lane[0].rx_on && !a.lane[0].deskew_sent);
            } else {
                assert_eq!(a.lane[0].st, AdapterState::Cl0s);
            }
        }
    }
    // the exit runs only in its TS2 phases
    for x0s in [0u8, 1, 3, 5] {
        let mut p = link(1, true, false);
        let a = &mut p.a;
        a.clx = Clx::new();
        a.clx.x0s = x0s;
        a.clx.x0s_sent = 16;
        a.lane[0].lat[5] = 2;
        a.test_clx_x0s_on_item(0, &Rx23::Os(Os::Skip));
        assert_eq!(a.clx.x0s, x0s, "phase {x0s}");
        assert_eq!(a.clx.exited, 0);
    }
}

// ---- Gen 4 ---------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn a_gen_4_port_in_cl1_cl2_starts_its_own_exit_tenterlfps1_after_the_transmitters_went_off_to_the_picosecond() {
    // 4.2.1.6.2.2 / Table 4-73: LFPS may be enabled tEnterLFPS1 (400 ns .. 500 ns) after the transmitters went off, also for an exit this Port starts at once
    for (dt, exits) in [(T_ENTER_LFPS1_MAX_G23 - 1, false), (T_ENTER_LFPS1_MAX_G23, true)] {
        let (mut a, mut b) = Pair::default_cfgs(20);
        for c in [&mut a, &mut b] {
            c.gen4 = true;
            c.cable_gen4 = true;
            c.lanes = 2;
            c.ll.cl1_enable = true;
        }
        // both enter at the same instant: each Port's receivers are off when its transmitters go off, so its Low state starts at that very instant (`since` = the off instant)
        a.clx_delay = Some(20 * US);
        b.clx_delay = Some(20 * US);
        let mut p = Pair::new(a, b);
        assert!(p.run_until(|p| matches!(p.a.c4, usb4_ll::port::C4St::Low { .. }) && matches!(p.b.c4, usb4_ll::port::C4St::Low { .. }), 14 * MS), "{}", p.dump());
        p.a.cfg.clx_exit_delay = Some(0);
        let off = p.a.test_c4_off_t();
        p.a.t_now = off + dt;
        p.a.test_clx4_tick(&Pins::IDLE);
        assert_eq!(!matches!(p.a.c4, usb4_ll::port::C4St::Low { .. }), exits, "{dt} ps after the transmitters went off");
    }
}
