// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Low power entry / exit with Transport Layer data in flight, on a bonded RS-FEC Gen 3 Link and on Gen 4: nothing is lost or garbled, both ends agree on the state, the Link checker is quiet.
mod common;
use common::traffic::Traffic;
use common::Pair;
use usb4_ll::line::AdapterState;
use usb4_ll::port::Cfg;
use usb4_ll::t::*;

fn cfgs(gen4: bool, cl0s: bool, cl1: bool, cl2: bool) -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = 2;
        c.gen4 = gen4;
        c.cable_gen4 = gen4;
        c.rsfec2 = true;
        c.rsfec3 = true;
        c.ll.cl0s_enable = cl0s;
        c.ll.cl1_enable = cl1;
        c.ll.cl2_enable = cl2;
    }
    a.ll.lane_bonding = true;
    (a, b)
}

fn up(p: &mut Pair) {
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (p.a.gn == usb4_ll::line::Gen::G4 || p.a.lane[1].st == AdapterState::Cl0 && p.a.bonded), 120 * MS), "no CL0\n{}", p.dump());
}

/// Run `dur` of traffic in both directions (`burst` words every `period`) over a Link that enters and leaves a low power state `cycles` times.
fn flow(a: Cfg, b: Cfg, burst: u32, period: u64, cycles: u32, dur: u64) -> (Pair, Traffic) {
    let mut p = Pair::new(a, b);
    p.chk.cfg.tl_idle_only = false;
    up(&mut p);
    let count = |p: &Pair| p.a.log.iter().chain(p.b.log.iter()).filter(|(_, m)| m.contains("entered")).count();
    let e0 = count(&p);
    let mut t = Traffic::new();
    t.run(&mut p, burst, period, dur);
    let e = count(&p) - e0;
    assert!(e >= cycles as usize, "only {e} entries\n{}", p.dump().lines().rev().take(20).collect::<Vec<_>>().join("\n"));
    (p, t)
}

fn clean(p: &Pair, t: &Traffic, what: &str) {
    assert!(p.chk.violations().is_empty(), "{what}: {}", p.violations().lines().take(6).collect::<Vec<_>>().join("\n"));
    if let Err(e) = t.verdict(64) {
        panic!("{what}: {}", e.chars().take(400).collect::<String>());
    }
}

fn kinds() -> Vec<(&'static str, bool, bool, bool)> {
    let all = vec![("CL0s", true, false, false), ("CL1", false, true, false), ("CL2", false, true, true)];
    match std::env::var("KIND") { Ok(k) => all.into_iter().filter(|x| x.0 == k).collect(), Err(_) => all }
}

#[test]
fn bonded_rsfec_gen3_entry_and_exit_with_data_in_flight() {
    for (name, cl0s, cl1, cl2) in kinds() {
        let (mut a, mut b) = cfgs(false, cl0s, cl1, cl2);
        a.clx_delay = Some(20 * US);
        a.clx_exit_delay = Some(60 * US);
        b.ll.pm_secondary = true;
        let (p, t) = flow(a, b, 2, 3 * US, 3, 600 * US);
        clean(&p, &t, name);
    }
}

#[test]
fn bonded_gen3_exit_started_by_the_other_end_with_data_in_flight() {
    // CL0s is left by the end whose transmitter is off, never by the other one
    for (name, cl0s, cl1, cl2) in kinds().into_iter().filter(|k| !k.1) {
        let (mut a, mut b) = cfgs(false, cl0s, cl1, cl2);
        a.clx_delay = Some(20 * US);
        b.clx_exit_delay = Some(60 * US);
        b.ll.pm_secondary = true;
        let (p, t) = flow(a, b, 2, 3 * US, 3, 700 * US);
        clean(&p, &t, name);
    }
}

/// Every Link configuration the Port supports: Gen 2 / Gen 3, one Lane or a bonded pair, with and without RS-FEC; Gen 4 (always two Lanes, RS-FEC).
fn link_matrix() -> Vec<(&'static str, bool, usize, bool, bool)> {
    // (name, gen4, lanes, rsfec, gen3)
    vec![("g2x1", false, 1, false, false), ("g2x2fec", false, 2, true, false), ("g3x1", false, 1, false, true), ("g3x1fec", false, 1, true, true), ("g3x2", false, 2, false, true), ("g3x2fec", false, 2, true, true), ("g4", true, 2, true, true)]
}

#[test]
fn every_link_configuration_loses_nothing_across_entry_and_exit() {
    for (lname, gen4, lanes, fec, gen3) in link_matrix() {
        for (name, cl0s, cl1, cl2) in kinds() {
            let (mut a, mut b) = cfgs(gen4, cl0s, cl1, cl2);
            for c in [&mut a, &mut b] {
                c.lanes = lanes;
                c.rsfec2 = fec;
                c.rsfec3 = fec;
                c.gen3 = gen3;
            }
            a.ll.lane_bonding = lanes == 2;
            if gen4 {
                for c in [&mut a, &mut b] {
                    c.ll.cl0s_enable = true;
                    c.ll.cl1_enable = cl1 || cl0s;
                    c.ll.cl2_enable = cl2 || cl0s;
                }
            }
            a.clx_delay = Some(20 * US);
            a.clx_exit_delay = Some(60 * US);
            b.ll.pm_secondary = true;
            let mut p = Pair::new(a, b);
            p.chk.cfg.tl_idle_only = false;
            assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (lanes == 1 || gen4 || p.a.bonded), 150 * MS), "{lname} {name}: no CL0\n{}", p.dump());
            let mut t = Traffic::new();
            t.run(&mut p, 2, 3 * US, 500 * US);
            let entries = p.a.log.iter().chain(p.b.log.iter()).filter(|(_, m)| m.contains("entered")).count();
            assert!(entries >= 3, "{lname} {name}: too few entries {entries}\n{}", p.dump().lines().rev().take(12).collect::<Vec<_>>().join("\n"));
            clean(&p, &t, &format!("{lname} {name}"));
        }
    }
}

#[test]
fn a_rejected_request_with_data_in_flight_loses_and_garbles_nothing() {
    // Port B objects to every low power state: it answers each CL1_REQ / CL2_REQ with 16 CL_NACK between its Transport Layer packets, on every Link configuration
    for v in common::cross::VARIANTS {
        let (mut a, mut b) = cfgs(false, false, true, true);
        for c in [&mut a, &mut b] {
            c.lanes = v.lanes;
            c.rsfec2 = v.rsfec;
            c.rsfec3 = v.rsfec;
            c.gen3 = v.gen3;
        }
        a.ll.lane_bonding = v.lanes == 2;
        b.ll.cl1_enable = false;
        b.ll.cl2_enable = false;
        b.ll.cl0s_enable = false;
        a.clx_delay = Some(5 * US);
        let mut p = Pair::new(a, b);
        p.chk.cfg.tl_idle_only = false;
        assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (v.lanes == 1 || p.a.bonded), 150 * MS), "{}: no CL0", v.name);
        let mut t = Traffic::new();
        t.run(&mut p, 2, 3 * US, 300 * US);
        let nacks = p.a.log.iter().filter(|(_, m)| m.contains("CL_NACK rx")).count();
        assert!(nacks >= 5, "{}: only {nacks} CL_NACK\n{}", v.name, p.dump().lines().filter(|l| l.contains("REQ") || l.contains("NACK")).take(12).collect::<Vec<_>>().join("\n"));
        clean(&p, &t, v.name);
    }
}

#[test]
fn gen4_exit_asked_for_at_once_waits_for_the_lfps_enable_time() {
    // The Transport Layer has a packet the moment the Link is in CL1 / CL2 (its Wake): the exit starts at once, the LFPS no earlier than tEnterLFPS1 after the transmitters went off (U4L-H4)
    for (name, cl0s, cl1, cl2) in kinds() {
        let (mut a, mut b) = cfgs(true, true, cl1 || cl0s, cl2 || cl0s);
        a.clx_delay = Some(20 * US);
        a.clx_exit_delay = Some(0);
        b.clx_delay = Some(20 * US);
        b.clx_exit_delay = Some(0);
        let (p, t) = flow(a, b, 2, 3 * US, 3, 300 * US);
        clean(&p, &t, name);
    }
}

#[test]
fn bonded_cl0s_exit_ends_with_the_deskew_ordered_set() {
    // 4.2.1.6.5.1.1 step 5: a Symmetric Link resumes with a De-skew Ordered Set on both Lanes; the checker (idle-only Transport Layer) sees the first Data Symbols after it (U4L-C11)
    for gen3_fec in [false, true] {
        let (mut a, mut b) = cfgs(false, true, false, false);
        for c in [&mut a, &mut b] {
            c.rsfec3 = gen3_fec;
        }
        a.clx_delay = Some(20 * US);
        a.clx_exit_delay = Some(60 * US);
        let mut p = Pair::new(a, b);
        up(&mut p);
        p.run_until(|_| false, 400 * US);
        assert!(p.a.clx.exited >= 2, "fec={gen3_fec}: exits {}", p.a.clx.exited);
        assert!(p.chk.violations().is_empty(), "fec={gen3_fec}: {}", p.violations().lines().take(4).collect::<Vec<_>>().join("\n"));
    }
}
