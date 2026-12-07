// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Negative tests of the low power rules (Gen 2 / Gen 3): a fault in one Port, the checker must report the rule of the fault.
mod common;
use common::Pair;
use std::collections::BTreeSet;
use usb4_ll::port::{fault, Cfg};
use usb4_ll::t::*;

fn cfgs(cl1: bool, cl0s: bool) -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = 1;
        c.rsfec3 = false;
        c.ll.cl1_enable = cl1;
        c.ll.cl0s_enable = cl0s;
    }
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(30 * US);
    (a, b)
}

fn run(a: Cfg, b: Cfg) -> BTreeSet<&'static str> {
    let mut p = Pair::new(a, b);
    p.run_until(|p| p.a.clx.exited >= 1 || p.t > 4 * MS, 4 * MS);
    p.run_until(|_| false, 30 * US);
    p.chk.finish(p.t);
    p.chk.rule_ids()
}

fn expect(rule: &str, mut a: Cfg, mut b: Cfg, on_a: bool, f: u32) {
    if on_a {
        a.fault = f;
    } else {
        b.fault = f;
    }
    let s = run(a, b);
    assert!(s.contains(rule), "expected {rule}, got {s:?}");
}

#[test]
fn l1_request_back_to_back() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L1", a, b, true, fault::REQ_DATA);
}

#[test]
fn l2_ack_count() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L2", a, b, false, fault::ACK_SHORT);
}

#[test]
fn l3_off_count() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L3", a, b, true, fault::OFF_SHORT);
}

#[test]
fn l4_request_time() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L4", a, b, false, fault::SLOW_ACK);
}

#[test]
fn l6_tx_off() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L6", a, b, true, fault::TXOFF_LATE);
}

#[test]
fn l9_response_lfps() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L9", a, b, false, fault::SHORT_RESP_LFPS);
}

#[test]
fn l5_first_off_time() {
    let (a, b) = cfgs(true, false);
    expect("U4L-L5", a, b, true, fault::SLOW_OFF);
}

#[test]
fn l7_retry_after_nack() {
    let (mut a, mut b) = cfgs(true, false);
    b.ll.cl1_enable = false;
    b.ll.cl0s_enable = false;
    a.clx_exit_delay = None;
    a.fault = fault::RETRY_FAST;
    let mut p = Pair::new(a, b);
    p.run_until(|_| false, 1_800 * US);
    p.chk.finish(p.t);
    let s = p.chk.rule_ids();
    assert!(s.contains("U4L-L7"), "expected U4L-L7, got {s:?}");
}
