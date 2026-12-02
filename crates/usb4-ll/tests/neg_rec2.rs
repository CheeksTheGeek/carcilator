// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 Link Recovery raised by the Port itself on an uncorrectable RS-FEC block (USB4 4.4.2 Table 4-67, 4.4.7): rules U4L-R4 (tRecoveryRxErr) and U4L-R5 (tRecoveryTLPause).
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::t::*;

fn pair(fb: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    b.fault = fb;
    Pair::new(a, b)
}

fn cl0(p: &Pair) -> bool {
    (0..p.a.n_lanes()).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

/// Step with both Transport Layers sending 4-byte packets (not Idle Packets) all the time.
fn run_with_traffic(p: &mut Pair, ps: u64, mut stop: impl FnMut(&Pair) -> bool) -> bool {
    let end = p.t + ps;
    while p.t < end {
        if p.a.tl_tx.len() < 4000 {
            p.a.tl_tx.extend([0xDE, 0xAD, 0xBE, 0xEF].repeat(200));
        }
        if p.b.tl_tx.len() < 4000 {
            p.b.tl_tx.extend([0xCA, 0xFE, 0xF0, 0x0D].repeat(200));
        }
        p.step();
        if stop(p) {
            return true;
        }
    }
    false
}

/// Inject one uncorrectable block into the direction A to B: the receive channel of B corrupts the next merged block (`Port::rx_inject`) and the checker is told.
fn inject(p: &mut Pair) {
    p.b.rx_inject = true;
    let t = p.t;
    p.chk.note_line_error(0, t);
    p.chk.note_line_unc(0, t);
}

fn setup(fb: u32) -> (Pair, ()) {
    let mut p = pair(fb);
    p.chk.cfg.tl_idle_only = false;
    assert!(p.run_until(cl0, 8 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
    // the recovery timers of 1 ms and above run at tscale 5 (defined here): tRecoveryAbort is 2 ms, a Gen 4 training takes about 1 ms
    p.a.cfg.tscale = 5;
    p.b.cfg.tscale = 5;
    p.chk.cfg.tscale = 5;
    (p, ())
}

fn ids(p: &Pair) -> Vec<&'static str> {
    p.chk.rule_ids().into_iter().collect()
}

#[test]
fn an_uncorrectable_block_starts_a_link_recovery_and_the_link_comes_back() {
    let (mut p, _) = setup(0);
    inject(&mut p);
    assert!(run_with_traffic(&mut p, 7 * MS, |p| p.a.recoveries >= 1 && p.b.recoveries >= 1 && cl0(p)), "no recovery\n{}", p.dump());
    run_with_traffic(&mut p, 50 * US, |_| false);
    p.chk.finish(p.t);
    assert!(p.b.err_log.contains(&LlErr::Rde), "B reports the RDE");
    assert!(p.b.events.iter().any(|e| *e == LlEvent::ErrLink(LlErr::Rde)));
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn r4_the_link_recovery_starts_200_us_after_the_error() {
    let (mut p, _) = setup(fault::REC_ERR_SLOW);
    inject(&mut p);
    run_with_traffic(&mut p, 7 * MS, |p| p.b.recoveries >= 1 && cl0(p));
    run_with_traffic(&mut p, 50 * US, |_| false);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-R4"], "{}", p.violations());
}

#[test]
fn r4_the_port_ignores_the_uncorrectable_block() {
    let (mut p, _) = setup(fault::REC_ERR_IGNORED);
    inject(&mut p);
    run_with_traffic(&mut p, 600 * US, |_| false);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-R4"], "{}", p.violations());
}

#[test]
fn r5_transport_layer_packets_go_on_30_us_after_the_recovery_started() {
    let (mut p, _) = setup(fault::REC_TL_KEEPS);
    inject(&mut p);
    run_with_traffic(&mut p, 7 * MS, |p| p.b.recoveries >= 1 && cl0(p));
    run_with_traffic(&mut p, 50 * US, |_| false);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-R5"], "{}", p.violations());
}
