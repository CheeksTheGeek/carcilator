// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Negative tests of the crossing-request rules (Gen 2 / Gen 3): a fault in one Port, the checker must report exactly the rule of the fault.
mod common;
use common::cross::*;
use std::collections::BTreeSet;
use usb4_ll::port::fault;
use usb4_ll::t::*;

/// Crossing requests with `fault` in Port A (`on_a`) or Port B; the Port that crosses is the PM primary when `a_primary`.
fn run(v: Variant, b_objects_cl2: bool, a_primary: bool, on_a: bool, f: u32) -> BTreeSet<&'static str> {
    run2(v, b_objects_cl2, a_primary, if on_a { (f, 0) } else { (0, f) })
}

fn run2(v: Variant, b_objects_cl2: bool, a_primary: bool, faults: (u32, u32)) -> BTreeSet<&'static str> {
    let (mut a, mut b) = cross_cfgs(v, b_objects_cl2, 20 * US);
    a.ll.pm_secondary = !a_primary;
    b.ll.pm_secondary = a_primary;
    a.fault = faults.0;
    b.fault = faults.1;
    let mut p = up(a, b, v, 0);
    p.chk.cfg.no_objection = !b_objects_cl2;
    p.run_until(|_| false, 400 * US);
    p.chk.finish(p.t);
    p.chk.rule_ids()
}

fn only(s: BTreeSet<&'static str>, rule: &'static str, what: &str) {
    assert_eq!(s, BTreeSet::from([rule]), "{what}");
}

#[test]
fn l10_primary_answers_a_crossing_request_with_an_ack() {
    for v in VARIANTS {
        only(run(v, false, true, true, fault::CROSS_PRIMARY_ACKS), "U4L-L10", v.name);
    }
}

#[test]
fn l10_primary_stops_rejecting_before_the_partner_stops_requesting() {
    for v in VARIANTS {
        // the secondary answers 1 us late and requests meanwhile: the primary has to reject for that long
        only(run2(v, false, true, (fault::CROSS_NACK_SHORT, fault::CROSS_SECONDARY_SLOW)), "U4L-L10", v.name);
    }
}

#[test]
fn l11_secondary_rejects_a_crossing_request() {
    for v in VARIANTS {
        only(run(v, false, true, false, fault::CROSS_SECONDARY_NACKS), "U4L-L11", v.name);
    }
}

#[test]
fn l12_cl2_requester_does_not_accept_the_cl1_request() {
    // A requests CL2 (no objection), B objects to CL2 and requests CL1
    for v in VARIANTS {
        only(run(v, true, true, true, fault::CROSS_KIND_WRONG), "U4L-L12", v.name);
    }
}

#[test]
fn l12_cl1_requester_answers_the_cl2_request() {
    for v in VARIANTS {
        only(run(v, true, true, false, fault::CROSS_KIND_WRONG), "U4L-L12", v.name);
    }
}
