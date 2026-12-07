// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The best timeTransmitter clock algorithm (IEEE 802.1AS-2025 10.3): the priority vector order, the selection, the port states and the Announce fields, with a negative, an
//! at-limit case and an exact case (the smallest change of one component) for each of `TSN-B1` .. `TSN-B5`.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use tsn::bmca::*;
use tsn::rules::{BmcaRule, Log};

fn sid(p1: u8, class: u8, acc: u8, var: u16, p2: u8, id: u8) -> SystemId {
    SystemId { priority1: p1, clock_class: class, clock_accuracy: acc, log_variance: var, priority2: p2, clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, id] }
}

fn pv(root: SystemId, steps: u16, src: u8, src_port: u16, rx_port: u16) -> PriorityVector {
    PriorityVector { root, steps, src_clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, src], src_port, rx_port }
}

fn ids(f: impl FnOnce(&mut Log<BmcaRule>)) -> Vec<&'static str> {
    let mut l = Log::default();
    f(&mut l);
    l.ids()
}

#[test]
fn b1_vector_order() {
    let base = sid(246, 248, 0xFE, 0x4E5D, 246, 5);
    let v = pv(base, 3, 9, 2, 1);
    // every component, one unit worse (greater), is worse; one unit better (lesser) is better
    let comps: Vec<(&str, Box<dyn Fn(i32) -> PriorityVector>)> = vec![
        ("priority1", Box::new(|d| pv(SystemId { priority1: (246 + d) as u8, ..base }, 3, 9, 2, 1))),
        ("clockClass", Box::new(|d| pv(SystemId { clock_class: (248 + d) as u8, ..base }, 3, 9, 2, 1))),
        ("clockAccuracy", Box::new(|d| pv(SystemId { clock_accuracy: (0xFE + d) as u8, ..base }, 3, 9, 2, 1))),
        ("offsetScaledLogVariance", Box::new(|d| pv(SystemId { log_variance: (0x4E5D + d) as u16, ..base }, 3, 9, 2, 1))),
        ("priority2", Box::new(|d| pv(SystemId { priority2: (246 + d) as u8, ..base }, 3, 9, 2, 1))),
        ("clockIdentity", Box::new(|d| pv(SystemId { clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, (5 + d) as u8], ..base }, 3, 9, 2, 1))),
        ("stepsRemoved", Box::new(|d| pv(base, (3 + d) as u16, 9, 2, 1))),
        ("source clock", Box::new(|d| pv(base, 3, (9 + d) as u8, 2, 1))),
        ("source port", Box::new(|d| pv(base, 3, 9, (2 + d) as u16, 1))),
        ("receiving port", Box::new(|d| pv(base, 3, 9, 2, (1 + d) as u16))),
    ];
    for (name, f) in &comps {
        assert!(better(&f(-1), &v), "{name}: a lesser value is better");
        assert!(!better(&f(1), &v), "{name}: a greater value is worse");
        assert!(!better(&v, &v));
    }
    // earlier components dominate later ones
    assert!(better(&pv(SystemId { priority1: 245, ..base }, 200, 200, 99, 99), &v));
    // a grandmaster-capable root (priority1 < 255) is always better than a non-capable one, whatever else
    let nc = pv(sid(255, 0, 0, 0, 0, 1), 0, 1, 1, 1);
    let cap = pv(sid(254, 255, 255, 0xFFFF, 255, 250), 200, 250, 99, 99);
    assert!(better(&cap, &nc) && !better(&nc, &cap));
    // exactness against the reference order
    let cases: Vec<(PriorityVector, PriorityVector)> = comps.iter().flat_map(|(_, f)| [(f(-1), v), (v, f(-1)), (f(1), v), (v, f(1))]).collect();
    assert!(ids(|l| check_order(&cases, &better, l)).is_empty());
    // a design that compares the components in the wrong order (stepsRemoved before the identity) is caught
    let wrong = |a: &PriorityVector, b: &PriorityVector| (a.steps, a.root.octets()) < (b.steps, b.root.octets());
    assert_eq!(ids(|l| check_order(&cases, &wrong, l)), vec!["TSN-B1"]);
    // negative: reversed order everywhere
    assert_eq!(ids(|l| check_order(&cases, &|a, b| better(b, a), l)), vec!["TSN-B1"]);
}

fn port(rx: Option<PriorityVector>) -> PortIn {
    PortIn { operational: true, as_capable: true, received: rx }
}

#[test]
fn b3_b4_selection_and_states() {
    let me = sid(248, 248, 0xFE, 0x4E5D, 248, 7);
    let gm = sid(100, 6, 0x20, 0x4E5D, 100, 1);
    // port 1 hears the grandmaster (1 step away): me is not the root; port 2 hears nothing: time transmitter; port 3 hears a worse vector: time transmitter
    let worse = pv(sid(250, 248, 0xFE, 0x4E5D, 250, 9), 2, 9, 1, 3);
    let from_gm = pv(gm, 0, 1, 1, 1);
    let ports = [port(Some(from_gm)), port(None), port(Some(worse))];
    let (g, root, st) = decide(me, &ports);
    assert!(!root);
    assert_eq!(g.root, gm);
    assert_eq!(g.steps, 1, "the gm path adds one step (10.3.5)");
    assert_eq!(st, vec![PortState::TimeReceiver, PortState::TimeTransmitter, PortState::TimeTransmitter]);
    // a port that hears an equally good vector via another port is passive
    let alt = pv(gm, 0, 2, 1, 2);
    let (_, _, st2) = decide(me, &[port(Some(from_gm)), port(Some(alt))]);
    assert_eq!(st2[0], PortState::TimeReceiver);
    assert_eq!(st2[1], PortState::Passive);
    // asCapable FALSE or not operational: DisabledPort, and its vector is not a candidate
    let mut p = port(Some(from_gm));
    p.as_capable = false;
    let (g3, root3, st3) = decide(me, &[p, port(None)]);
    assert!(root3 && g3.root == me);
    assert_eq!(st3, vec![PortState::Disabled, PortState::TimeTransmitter]);
    // the instance itself being the best: root, steps 0, every port a time transmitter
    let better_me = sid(1, 6, 0x20, 0x4E5D, 1, 7);
    let (g4, root4, st4) = decide(better_me, &ports);
    assert!(root4 && g4.steps == 0);
    assert!(st4.iter().all(|s| *s == PortState::TimeTransmitter));
    // a vector from this instance itself is never a gm path candidate
    let own = pv(sid(1, 6, 0x20, 0x4E5D, 1, 7), 2, 7, 1, 1);
    let (_, root5, _) = decide(me, &[port(Some(own))]);
    assert!(root5);

    // checks of a design's decisions: negative (wrong root), exact (steps one off), at limit (the reference itself)
    let (gref, _, stref) = decide(me, &ports);
    assert!(ids(|l| check_decision(me, &ports, &gref, &stref, l)).is_empty());
    assert_eq!(ids(|l| check_decision(me, &ports, &system_vector(me), &stref, l)), vec!["TSN-B3"]);
    assert_eq!(ids(|l| check_decision(me, &ports, &PriorityVector { steps: gref.steps + 1, ..gref }, &stref, l)), vec!["TSN-B3"]);
    let mut bad = stref.clone();
    bad[1] = PortState::Passive;
    assert_eq!(ids(|l| check_decision(me, &ports, &gref, &bad, l)), vec!["TSN-B4"]);
    let mut bad2 = stref.clone();
    bad2[0] = PortState::TimeTransmitter;
    assert_eq!(ids(|l| check_decision(me, &ports, &gref, &bad2, l)), vec!["TSN-B4"]);
    assert_eq!(ids(|l| check_decision(me, &ports, &gref, &vec![PortState::Disabled; 3], l)), vec!["TSN-B4"]);
}

#[test]
fn b2_announce_fields() {
    let me = sid(248, 248, 0xFE, 0x4E5D, 248, 7);
    let gm = sid(100, 6, 0x20, 0x4E5D, 100, 1);
    let ports = [port(Some(pv(gm, 0, 1, 1, 1))), port(None)];
    let (g, _, _) = decide(me, &ports);
    // port 2 announces the gm path priority vector: the root and stepsRemoved = 1
    assert!(ids(|l| check_announce(me, &ports, 1, &g, l)).is_empty());
    assert_eq!(ids(|l| check_announce(me, &ports, 1, &PriorityVector { steps: g.steps + 1, ..g }, l)), vec!["TSN-B2"]);
    assert_eq!(ids(|l| check_announce(me, &ports, 1, &PriorityVector { steps: g.steps - 1, ..g }, l)), vec!["TSN-B2"]);
    assert_eq!(ids(|l| check_announce(me, &ports, 1, &system_vector(me), l)), vec!["TSN-B2"]);
}

#[test]
fn b5_announce_receipt_timeout() {
    for ok in [2u32, 3, 255] {
        assert!(ids(|l| {
            assert!(check_announce_timeout(ok, l).is_some());
        })
        .is_empty());
    }
    for bad in [0u32, 1, 256, 1000] {
        assert_eq!(
            ids(|l| {
                assert!(check_announce_timeout(bad, l).is_none());
            }),
            vec!["TSN-B5"]
        );
    }
    // three announce intervals of 1 s
    assert_eq!(announce_timeout_ps(3, 0), 3_000_000_000_000);
    assert_eq!(announce_timeout_ps(3, -1), 1_500_000_000_000);
}

/// (rule id, kind, ids reported): `neg` a gross violation, `limit` the last conforming case, `exact` the smallest deviation (one step, one component unit, one announce interval).
fn cases() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let me = sid(248, 248, 0xFE, 0x4E5D, 248, 7);
    let gm = sid(100, 6, 0x20, 0x4E5D, 100, 1);
    let ports = [port(Some(pv(gm, 0, 1, 1, 1))), port(None), port(Some(pv(sid(250, 248, 0xFE, 0x4E5D, 250, 9), 2, 9, 1, 3)))];
    let (g, _, st) = decide(me, &ports);
    // B1: a design that compares by a single component, and an order that is exact except for the last (receiving port) component
    let v = pv(sid(246, 248, 0xFE, 0x4E5D, 246, 5), 3, 9, 2, 1);
    let worse_rx = PriorityVector { rx_port: 2, ..v };
    let cs1 = [(v, worse_rx), (worse_rx, v)];
    let by_steps = |a: &PriorityVector, b: &PriorityVector| a.steps < b.steps;
    let swapped_rx = |a: &PriorityVector, b: &PriorityVector| if a.root == b.root && a.steps == b.steps && a.src_clock == b.src_clock && a.src_port == b.src_port { a.rx_port > b.rx_port } else { better(a, b) };
    let dec = |gmv: &PriorityVector, states: &[PortState]| ids(|l| check_decision(me, &ports, gmv, states, l));
    let mut one_state = st.clone();
    one_state[1] = PortState::Passive;
    let ann = |steps: i32| ids(|l| check_announce(me, &ports, 1, &PriorityVector { steps: (i32::from(g.steps) + steps) as u16, ..g }, l));
    let tmo = |n: u32| ids(|l| {
        let _ = check_announce_timeout(n, l);
    });
    vec![
        ("TSN-B1", "neg", ids(|l| check_order(&cs1, &|a, b| better(b, a), l))),
        ("TSN-B1", "limit", ids(|l| check_order(&cs1, &better, l))),
        ("TSN-B1", "exact", ids(|l| check_order(&cs1, &swapped_rx, l))),
        ("TSN-B1", "neg2", ids(|l| check_order(&cs1, &by_steps, l))),
        ("TSN-B2", "neg", ids(|l| check_announce(me, &ports, 1, &system_vector(me), l))),
        ("TSN-B2", "limit", ann(0)),
        ("TSN-B2", "exact", ann(1)),
        ("TSN-B3", "neg", dec(&system_vector(me), &st)),
        ("TSN-B3", "limit", dec(&g, &st)),
        ("TSN-B3", "exact", dec(&PriorityVector { steps: g.steps + 1, ..g }, &st)),
        ("TSN-B4", "neg", dec(&g, &vec![PortState::Disabled; 3])),
        ("TSN-B4", "limit", dec(&g, &st)),
        ("TSN-B4", "exact", dec(&g, &one_state)),
        ("TSN-B5", "neg", tmo(0)),
        ("TSN-B5", "limit", tmo(255)),
        ("TSN-B5", "exact", tmo(256)),
        ("TSN-B5", "limit2", tmo(2)),
        ("TSN-B5", "exact2", tmo(1)),
    ]
}

#[test]
fn coverage() {
    let cs = cases();
    for r in BmcaRule::ALL {
        let id = r.id();
        for kind in ["neg", "limit", "exact"] {
            let hits: Vec<_> = cs.iter().filter(|c| c.0 == id && c.1 == kind).collect();
            assert_eq!(hits.len(), 1, "{id} has {} {kind} cases", hits.len());
            let want: Vec<&str> = if kind == "limit" { vec![] } else { vec![id] };
            assert_eq!(hits[0].2, want, "{id} {kind}");
        }
    }
    // the second edge of the announceReceiptTimeout range (2 .. 255) and a second gross B1 case
    for (id, kind, got) in cs.iter().filter(|c| matches!(c.1, "limit2" | "exact2" | "neg2")) {
        let want: Vec<&str> = if *kind == "limit2" { vec![] } else { vec![id] };
        assert_eq!(got, &want, "{id} {kind}");
    }
}
