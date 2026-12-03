// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! SET_RX_COMPLIANCE (USB4 8.3, Tables 8-67 / 8-68, CTS TD 4.121 .. 4.126): the Port in RX Compliance mode (U4L-K2 .. U4L-K5), clean and one faulty Port per rule.
mod common;
use common::Pair;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::port::rxc::RxcMeta;
use usb4_ll::t::*;

fn meta(tx_state: u8) -> u32 {
    RxcMeta { port: 0, adapter: 0, tx_state, clock_switch: false }.to_dw()
}

fn ids(p: &Pair) -> Vec<String> {
    if std::env::var_os("RXC_DEBUG").is_some() {
        eprintln!("VIOL {}", p.violations());
    }
    p.chk.rule_ids().into_iter().map(|s| s.to_string()).collect()
}

/// Gen 2 / Gen 3: both Ports are in RX Compliance mode while the partner's lanes are silent (the test equipment is not training); Training must last longer than the timeouts.
fn stalled(fa: u32, with_op: bool) -> Pair {
    let (mut a, b) = Pair::default_cfgs(20);
    a.fault = fa;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Training && p.b.lane[0].st == AdapterState::Training, 6 * MS), "{}", p.dump());
    // from here the partner's lanes are silent: nobody sends a Training Sequence
    p.tap = Some(Box::new(|_t, _dir, pins: &mut Pins| {
        for l in 0..3 {
            pins.lane[l] = Word::EI;
        }
    }));
    if with_op {
        for (d, port) in [(0usize, &mut p.a), (1usize, &mut p.b)] {
            let r = port.set_rx_compliance(meta(0));
            assert!(r.is_some());
            let done = port.rx_compliance_completion();
            p.chk.rxcm_hook_op(d, 0, 0);
            p.chk.rxcm_hook_completion(d, 0, done);
        }
    }
    // tTrainingAbort1 is 1 s / 20 = 50 ms; the checker allows 1.5 times that
    p.run_until(|_| false, 80 * MS);
    p
}

#[test]
fn without_the_operation_the_port_leaves_training_on_the_timeout() {
    let p = stalled(0, false);
    assert!(p.a.disconnects > 0, "the Port disconnects on tTrainingAbort");
    assert!(ids(&p).is_empty(), "{:?}", ids(&p));
}

#[test]
fn k1_in_rx_compliance_mode_training_does_not_time_out() {
    let p = stalled(0, true);
    assert_eq!((p.a.disconnects, p.b.disconnects), (0, 0));
    assert!(p.a.rx_comp);
    assert!(ids(&p).is_empty(), "{:?}", ids(&p));
}

#[test]
fn k1_a_port_that_keeps_the_timeouts_enabled_disconnects() {
    let p = stalled(fault::RXC_TIMEOUT, true);
    assert!(p.a.disconnects > 0);
    assert_eq!(ids(&p), ["U4L-K2"]);
}

#[test]
fn rx_compliance_mode_ends_when_sbrx_is_low_for_tdisconnectrx() {
    let mut p = stalled(0, true);
    // the test equipment disconnects: B drives SBTX low
    p.b.disconnect();
    p.run_until(|_| false, 2 * MS);
    assert!(!p.a.rx_comp, "mode ends after SBRX was low for tDisconnectRx");
}

#[test]
fn the_metadata_is_validated_against_the_link_in_force() {
    use usb4_ll::port::{Cfg, Port};
    let m = |ad: u8, tx: u8| RxcMeta { port: 0, adapter: ad, tx_state: tx, clock_switch: false }.to_dw();
    // before Lane Initialization only the ranges of the fields are known: Adapter RX0 / RX1 (RX2 only with 3 receivers), Transmitter State 000b .. 011b
    for (asym3rx, ad, tx, ok) in [(false, 0u8, 0u8, true), (false, 1, 3, true), (false, 0, 4, false), (false, 2, 0, false), (true, 2, 0, true), (true, 3, 0, false), (false, 1, 1, true), (false, 0, 2, true)] {
        let mut cfg = Cfg::default();
        cfg.asym3rx = asym3rx;
        let mut port = Port::new(cfg);
        assert_eq!(port.set_rx_compliance(m(ad, tx)).is_some(), ok, "asym3rx {asym3rx} adapter {ad} state {tx}");
        assert_eq!(port.rx_comp, ok);
    }
    // in Lane Initialization the Transmitter State must exist at the speed: PAM2 with SSC only at Gen 2 / 3, and not 001b at Gen 4
    for (g4, tx, ok) in [(false, 0u8, true), (false, 1, true), (false, 2, false), (false, 3, false), (true, 0, true), (true, 1, false), (true, 2, true), (true, 3, true), (true, 4, false)] {
        let (mut a, mut b) = Pair::default_cfgs(20);
        for c in [&mut a, &mut b] {
            c.gen4 = g4;
            c.cable_gen4 = g4;
        }
        let mut p = Pair::new(a, b);
        assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Training, 8 * MS));
        let r = p.a.set_rx_compliance(m(0, tx));
        assert_eq!(r.is_some(), ok, "gen4 {g4} state {tx}");
    }
}

#[test]
fn reserved_values_of_the_metadata_are_refused() {
    let (a, b) = Pair::default_cfgs(20);
    let mut p = Pair::new(a, b);
    assert!(p.a.set_rx_compliance(meta(5)).is_none());
    assert!(p.a.set_rx_compliance(RxcMeta { port: 0, adapter: 3, tx_state: 0, clock_switch: false }.to_dw()).is_none());
    assert!(p.a.set_rx_compliance(RxcMeta { port: 0, adapter: 2, tx_state: 0, clock_switch: false }.to_dw()).is_none(), "RX2 only exists with 3 receivers");
    assert!(!p.a.rx_comp);
    assert!(p.a.set_rx_compliance(meta(0)).is_some());
    assert!(p.a.rx_comp);
}

fn gen4(fa: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    a.fault = fa;
    let mut p = Pair::new(a, b);
    // the Link is connected (SBRX high) before the operation arrives; Lane Initialization has not started
    p.run_until(|_| false, 1 * MS);
    assert!(p.a.set_rx_compliance(meta(0)).is_some());
    let t = p.t;
    p.chk.rxcm_hook_op(0, t, 0);
    p.run_until(|p| p.a.lane[0].st == AdapterState::Training, 8 * MS);
    p.run_until(|_| false, 300 * US);
    p
}

#[test]
fn k4_a_gen_4_port_in_rx_compliance_mode_sends_no_lfps() {
    let mut p = gen4(0);
    let t = p.t;
    let done = p.a.rx_compliance_completion();
    p.chk.rxcm_hook_completion(0, t, done);
    assert!(ids(&p).is_empty(), "{:?}", ids(&p));
    assert!(p.a.rx_comp, "the mode is still on");
    assert!(done.is_some_and(|v| v <= 2));
}

#[test]
fn k4_a_port_that_runs_the_lfps_handshake_is_caught() {
    let p = gen4(fault::RXC_LFPS);
    assert_eq!(ids(&p), ["U4L-K5"]);
}

#[test]
fn k2_reserved_bits_of_the_completion_data() {
    let mut p = gen4(fault::RXC_RESERVED);
    let t = p.t;
    let done = p.a.rx_compliance_completion();
    p.chk.rxcm_hook_completion(0, t, done);
    assert_eq!(ids(&p), ["U4L-K3"]);
}

#[test]
fn k3_receiver_state_ready_for_ssc_before_the_operation_with_transmitter_state_010b() {
    let mut p = gen4(fault::RXC_EARLY2);
    let t = p.t;
    let done = p.a.rx_compliance_completion();
    p.chk.rxcm_hook_completion(0, t, done);
    assert_eq!(ids(&p), ["U4L-K4"]);
}

// ---- the Completion Data at the limit (event interface, no Port) -----------------------------------------------------------------------------------

fn chk4() -> Checker {
    let mut c = Checker::new(CheckCfg::default());
    c.assume_gen(0, Gen::G4);
    c.assume_gen(1, Gen::G4);
    c
}

#[test]
fn k2_completion_data_fields_at_the_limit() {
    for (v, bad) in [(0u32, false), (1, false), (2, false), (3, true), (0xF, true), (0x10, true), (0x8000_0000, true)] {
        let mut c = chk4();
        c.rxcm_hook_op(0, 0, 3);
        c.rxcm_hook_completion(0, 1, Some(v));
        assert_eq!(c.rule_ids().contains("U4L-K3"), bad, "v {v:#x}");
    }
    let mut c = chk4();
    c.rxcm_hook_completion(0, 1, None);
    assert!(c.rule_ids().contains("U4L-K3"), "a Gen 4 Link has Completion Data");
    let mut c = Checker::new(CheckCfg::default());
    c.assume_gen(0, Gen::G3);
    c.rxcm_hook_completion(0, 1, Some(0));
    assert!(c.rule_ids().contains("U4L-K3"), "a Gen 3 Link has none");
}

#[test]
fn k3_receiver_state_follows_the_operations() {
    for (ops, st, bad) in [(&[0u8][..], 1u32, false), (&[0], 2, true), (&[0, 2], 2, false), (&[0, 3], 2, false), (&[], 1, true), (&[], 0, false), (&[1], 2, true)] {
        let mut c = chk4();
        for &o in ops {
            c.rxcm_hook_op(0, 0, o);
        }
        c.rxcm_hook_completion(0, 1, Some(st));
        assert_eq!(c.rule_ids().contains("U4L-K4"), bad, "ops {ops:?} state {st}");
    }
}

#[test]
fn k5_lfps_at_the_instant_the_operation_arrived_is_older_than_the_operation() {
    let lfps = |lvl: bool| Pins { lane: [Word::lfps(lvl), Word::EI, Word::EI], sb: Some(true), ssc: false };
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };
    for (dt, bad) in [(0u64, false), (1, true)] {
        let mut c = chk4();
        let t_op = 5 * MS;
        c.rxcm_hook_op(0, t_op, 0);
        // a rising edge of the LFPS level at t_op + dt
        c.feed(t_op + dt, &lfps(true), &quiet);
        assert_eq!(c.rule_ids().contains("U4L-K5"), bad, "dt {dt}");
    }
}

// ---- the Re-timer (ECN "SET_RX_COMPLIANCE Operation Data for Re-timer": 010b = ready for Clock Switch) ------------------------------------------------

#[test]
fn a_retimer_reports_ready_for_pam3_then_ready_for_clock_switch_and_forwards_on_clock_switch() {
    use usb4_ll::lane_rt::LaneRt;
    let mut rt = LaneRt::new(Gen::G4, 1, 1, 2, 0);
    let mut c = chk4();
    let op = |tx: u8, cs: bool| RxcMeta { port: 0, adapter: 0, tx_state: tx, clock_switch: cs }.to_dw();
    // not synchronized yet: 000b
    assert_eq!(rt.set_rx_compliance(op(0, false), false), Some(0));
    // receiver synchronized, PAM2 signalling: 001b
    c.rxcm_hook_op(0, 1, 0);
    let r = rt.set_rx_compliance(op(0, false), true);
    assert_eq!(r, Some(1));
    c.rxcm_hook_completion(0, 2, r);
    // PAM3 without SSC: 010b, the Clock Switch field of a Router is reserved, of a Re-timer it moves the Channel to Forwarding
    c.rxcm_hook_op(0, 3, 2);
    let r = rt.set_rx_compliance(op(2, false), true);
    assert_eq!(r, Some(2));
    assert!(!rt.compliance_forwarding());
    c.rxcm_hook_completion(0, 4, r);
    assert_eq!(rt.set_rx_compliance(op(2, true), true), Some(2));
    assert!(rt.compliance_forwarding());
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    // a Clock Switch before the Re-timer is ready for it does nothing
    let mut rt2 = LaneRt::new(Gen::G4, 1, 1, 2, 0);
    assert_eq!(rt2.set_rx_compliance(op(0, true), true), Some(1));
    assert!(!rt2.compliance_forwarding());
    assert!(rt2.set_rx_compliance(op(5, false), true).is_none());
}
