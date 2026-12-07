// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Crossing CLx requests (USB4 4.2.1.6.1.2): both Ports request at the same moment and the Link ends up in one low power state, left again, with nothing lost.
mod common;
use common::cross::*;
use common::traffic::Traffic;
use usb4_ll::t::*;

fn run(v: Variant, b_objects_cl2: bool, flip: bool) -> (common::Pair, Traffic) {
    let (mut a, mut b) = cross_cfgs(v, b_objects_cl2, 20 * US);
    if flip {
        // the PM roles swapped
        a.ll.pm_secondary = true;
        b.ll.pm_secondary = false;
    }
    let mut p = up(a, b, v, 0);
    p.chk.cfg.no_objection = !b_objects_cl2;
    let mut t = Traffic::new();
    t.run(&mut p, 2, 3 * US, 400 * US);
    (p, t)
}

fn verdict(p: &common::Pair, t: &Traffic, what: &str) {
    assert!(p.chk.violations().is_empty(), "{what}: {}", p.violations().lines().take(6).collect::<Vec<_>>().join("\n"));
    if let Err(e) = t.verdict(64) {
        panic!("{what}: {}", e.chars().take(400).collect::<String>());
    }
    assert!(p.a.clx.entered >= 1 && p.b.clx.entered >= 1 && p.a.clx.exited >= 1, "{what}: entered {} {} exited {}\n{}", p.a.clx.entered, p.b.clx.entered, p.a.clx.exited, p.dump().lines().rev().take(16).collect::<Vec<_>>().join("\n"));
}

#[test]
fn crossing_requests_of_the_same_state_the_secondary_accepts() {
    for v in VARIANTS {
        for flip in [false, true] {
            let (p, t) = run(v, false, flip);
            let what = format!("{} flip={flip}", v.name);
            assert!(logged(&p, "PM primary rejects") && logged(&p, "PM secondary answers CL2_ACK"), "{what}: the requests did not cross\n{}", p.dump().lines().rev().take(20).collect::<Vec<_>>().join("\n"));
            verdict(&p, &t, &what);
        }
    }
}

#[test]
fn crossing_requests_of_different_states_cl1_wins() {
    for v in VARIANTS {
        for flip in [false, true] {
            // B objects to CL2 and requests CL1; A requests CL2, receives the CL1_REQ and accepts it
            let (p, t) = run(v, true, flip);
            let what = format!("{} flip={flip}", v.name);
            assert!(logged(&p, "CL1_REQ rx while requesting CL2: accept"), "{what}: the requests did not cross\n{}", p.dump().lines().rev().take(20).collect::<Vec<_>>().join("\n"));
            verdict(&p, &t, &what);
            assert!(logged(&p, "entered CL1") && !logged(&p, "entered CL2"), "{what}: not CL1");
        }
    }
}

#[test]
fn the_primary_rejects_for_as_long_as_the_slow_secondary_requests() {
    for v in VARIANTS {
        let (a, mut b) = cross_cfgs(v, false, 20 * US);
        b.fault = usb4_ll::port::fault::CROSS_SECONDARY_SLOW;
        let mut p = up(a, b, v, 0);
        p.chk.cfg.no_objection = true;
        let mut t = Traffic::new();
        t.run(&mut p, 2, 3 * US, 400 * US);
        verdict(&p, &t, v.name);
        // the NACK run lasted longer than the 16 Ordered Sets of an objection
        assert!(logged(&p, "PM primary rejects") && logged(&p, "PM secondary answers"), "{}: did not cross", v.name);
    }
}
