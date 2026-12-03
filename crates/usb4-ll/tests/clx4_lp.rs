// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 CL0s (TX alone / RX alone), the CL_OFF series of a Link with Re-timers, the CL0s exit flow, the CL1 / CL2 exit timers (USB4 4.2.1.6.2.2, 4.2.1.6.5.1.2, 4.2.1.6.5.4,
//! CTS TD 4.102 .. 4.104, 4.110, 4.115): the clean flows end to end between two reference Ports.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::C4St;
use usb4_ll::t::*;

fn base(lanes: usize) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.lanes = lanes;
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = true;
        c.ll.cl0s_enable = true;
    }
    (a, b)
}

/// A enters CL0s (TX) 20 us after CL0 and exits 30 us later; B never starts an entry of its own, so it stays in CL0s (RX).
pub fn cl0s_pair(lanes: usize, fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = base(lanes);
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(30 * US);
    a.fault = fa;
    b.fault = fb;
    Pair::new(a, b)
}

fn cl0(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

#[test]
fn cl0s_tx_and_rx_alone_then_exit() {
    for lanes in [2] {
        let mut p = cl0s_pair(lanes, 0, 0);
        assert!(p.run_until(|p| matches!(p.a.c4, C4St::Cl0sTx { .. }) && matches!(p.b.c4, C4St::Cl0sRx { .. }), 8 * MS), "lanes {lanes}: no CL0s\n{}", p.dump());
        // CL0s (TX): the transmitters of A are off, its receivers on; CL0s (RX): B's transmitters on and still sending data
        assert!((0..lanes).all(|l| !p.a.lane[l].tx_on && p.a.lane[l].rx_on), "A");
        assert!((0..lanes).all(|l| p.b.lane[l].tx_on && !p.b.lane[l].rx_on), "B");
        assert_eq!(p.a.link_state(), LinkState::LowPower);
        let rx0 = p.a.tl_rx.len();
        p.run_until(|_| false, 2 * US);
        assert!(p.a.tl_rx.len() > rx0, "B keeps sending data while it is in CL0s (RX)");
        assert!(p.run_until(|p| p.a.c4_cl0s_out >= 1 && p.b.c4_cl0s_out >= 1 && cl0(p), 8 * MS), "lanes {lanes}: no exit\n{}", p.dump());
        p.run_until(|_| false, 3 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "lanes {lanes}\n{}", p.violations());
        assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty());
        assert_eq!(p.a.disconnects + p.b.disconnects, 0);
    }
}

#[test]
fn cl0s_then_cl1_when_the_other_port_follows() {
    // both ports have an entry of their own: A is in CL0s (TX), B follows with its own CL_OFF: CL1
    let (mut a, mut b) = base(2);
    a.clx_delay = Some(20 * US);
    b.clx_delay = Some(25 * US);
    a.clx_exit_delay = Some(30 * US);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.c4_entries >= 1 && p.b.c4_entries >= 1, 8 * MS), "{}", p.dump());
    assert!(p.a.c4_cl0s_in >= 1 && p.b.c4_cl0s_in >= 1, "CL0s precedes CL1 on both Ports");
    assert!(matches!(p.a.c4, C4St::Low { .. }) && matches!(p.b.c4, C4St::Low { .. }), "{:?} {:?}", p.a.c4, p.b.c4);
    assert!(p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && cl0(p), 8 * MS), "{}", p.dump());
    p.run_until(|_| false, 3 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn the_cl_off_series_of_a_link_with_retimers() {
    for n in [1u8, 2] {
        let (mut a, b) = base(2);
        a.clx_delay = Some(20 * US);
        a.retimers = n;
        let mut p = Pair::new(a, b);
        p.chk.cfg.retimers = n;
        assert!(p.run_until(|p| matches!(p.a.c4, C4St::Cl0sTx { .. }), 8 * MS), "{n}: no CL0s\n{}", p.dump());
        p.run_until(|_| false, 3 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "{n} Re-timers\n{}", p.violations());
    }
}

#[test]
fn cl1_cl2_exit_timers_are_met() {
    for cl2 in [false, true] {
        let (mut a, mut b) = base(2);
        a.ll.cl2_enable = cl2;
        b.ll.cl2_enable = cl2;
        a.clx_delay = Some(20 * US);
        b.clx_delay = Some(20 * US);
        a.clx_exit_delay = Some(40 * US);
        let mut p = Pair::new(a, b);
        assert!(p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && cl0(p), 10 * MS), "cl2={cl2}\n{}", p.dump());
        p.run_until(|_| false, 3 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "cl2={cl2}\n{}", p.violations());
        assert_eq!(p.a.exit_to + p.b.exit_to, 0);
    }
}
