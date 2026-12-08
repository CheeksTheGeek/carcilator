// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Frame preemption at the Bridge (`tsn::preempt`): the status table, hold and release windows of a gate control list, the express delay, the advance of holdRequest. Every
//! `PreRule` has a negative, an at-limit case and a picosecond-exact case.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::Ps;
use tsn::gcl::{GateList, GateOp, OpKind};
use tsn::preempt::*;
use tsn::rules::PreRule;

/// cycle 1 us: 0 .. 400 ns plain, Set-And-Hold-MAC at 400 ns, Set-And-Release-MAC at 600 ns
fn list() -> GateList {
    let op = |kind, ns: u64| GateOp { kind, states: 0xFF, interval: ns * 1000 };
    GateList::new(0, 1_000_000, vec![op(OpKind::SetGateStates, 400), op(OpKind::SetAndHoldMac, 200), op(OpKind::SetAndReleaseMac, 400)])
}

fn chk() -> PreChecker {
    let mut c = PreCfg::xgmii(0);
    c.preemptable[0] = true;
    PreChecker::new(c, Some(&list()), 5_000_000)
}

fn ids(c: &PreChecker) -> Vec<&'static str> {
    c.log.ids()
}

fn pre(frag: &[(Ps, Ps)], avail: Ps) -> TxFrame {
    TxFrame { prio: 0, express: false, fragments: frag.to_vec(), available: avail, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] }
}
fn exp(start: Ps, avail: Ps) -> TxFrame {
    TxFrame { prio: 7, express: true, fragments: vec![(start, start + 100_000)], available: avail, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] }
}

#[test]
fn hold_windows_follow_the_gate_operations() {
    let w = hold_windows(&list(), 3_000_000);
    assert_eq!(w, vec![(400_000, 1_000_000), (1_400_000, 2_000_000), (2_400_000, 3_000_000)].into_iter().map(|(a, _)| (a, a + 200_000)).collect::<Vec<_>>());
    // an operation hold without a release in the list holds until the end
    let mut l = list();
    l.ops.pop();
    assert_eq!(hold_windows(&l, 500_000), vec![(400_000, Ps::MAX)]);
}

#[test]
fn p1_status_table() {
    let mut c = chk();
    c.frame(&pre(&[(0, 100_000), (150_000, 250_000)], 0));
    assert!(ids(&c).is_empty(), "at limit: a preemptable priority fragmented");
    c.frame(&exp(1_000_000, 1_000_000));
    assert!(ids(&c).is_empty());
    let mut c = chk();
    c.frame(&TxFrame { prio: 7, express: false, fragments: vec![(0, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(ids(&c), vec!["TSN-P1"], "negative: an express priority sent preemptable");
    let mut c = chk();
    c.frame(&TxFrame { prio: 7, express: true, fragments: vec![(0, 40_000), (50_000, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(ids(&c), vec!["TSN-P1"], "exact: an express frame in two fragments");
    let mut c = chk();
    c.frame(&TxFrame { prio: 0, express: true, fragments: vec![(0, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(ids(&c), vec!["TSN-P1"], "a preemptable priority sent as express");
}

#[test]
fn p2_hold() {
    let mut c = chk();
    c.frame(&pre(&[(300_000, 400_000)], 300_000));
    assert!(ids(&c).is_empty(), "at limit: the fragment ends exactly at the start of the hold");
    let mut c = chk();
    c.frame(&pre(&[(300_000, 400_001)], 300_000));
    assert_eq!(ids(&c), vec!["TSN-P2"], "exact: one ps into the hold");
    let mut c = chk();
    c.frame(&pre(&[(450_000, 550_000)], 600_000 - 150_000));
    assert_eq!(ids(&c), vec!["TSN-P2"], "negative: wholly inside");
    // after the release a frame may go (and the next cycle's window starts at 1.4 us)
    let mut c = chk();
    c.frame(&pre(&[(600_000, 700_000)], 450_000));
    assert!(ids(&c).is_empty());
}

#[test]
fn p3_release() {
    // available at 450 ns inside the hold: ready at the release, 600 ns; start within the 12 800 ps latency
    let mut c = chk();
    c.frame(&pre(&[(600_000 + 12_800, 700_000)], 450_000));
    assert!(ids(&c).is_empty(), "at limit");
    let mut c = chk();
    c.frame(&pre(&[(600_000 + 12_801, 700_000)], 450_000));
    assert_eq!(ids(&c), vec!["TSN-P3"], "exact");
    let mut c = chk();
    c.frame(&pre(&[(900_000, 990_000)], 450_000));
    assert_eq!(ids(&c), vec!["TSN-P3"], "negative");
}

#[test]
fn p4_express_delay() {
    let lim = 80 * 800 + 12_800;
    let mut c = chk();
    c.frame(&exp(2_000_000 + lim, 2_000_000));
    assert!(ids(&c).is_empty(), "at limit: 64 000 ps for a minimum fragment plus the latency");
    let mut c = chk();
    c.frame(&exp(2_000_000 + lim + 1, 2_000_000));
    assert_eq!(ids(&c), vec!["TSN-P4"], "exact");
    let mut c = chk();
    c.frame(&exp(2_500_000, 2_000_000));
    assert_eq!(ids(&c), vec!["TSN-P4"], "negative");
    // addFragSize 3 allows a longer wait: 80 + 192 octets
    let mut cfg = PreCfg::xgmii(3);
    cfg.preemptable[0] = true;
    let mut c = PreChecker::new(cfg, None, 0);
    c.frame(&exp(2_000_000 + (80 + 192) * 800 + 12_800, 2_000_000));
    assert!(ids(&c).is_empty());
}

#[test]
fn p4_waits_behind_express_in_full_and_behind_preemptable_only_one_fragment() {
    // behind an express packet that occupies the line until 2 500 000 ps the express frame waits legitimately
    let mut c = chk();
    c.frame(&TxFrame { prio: 7, express: true, fragments: vec![(2_500_000, 2_600_000)], available: 2_000_000, line_free: 2_500_000, express_busy_until: 2_500_000, uncut_until: 0, cont_free: vec![] });
    assert!(ids(&c).is_empty());
    // behind a preemptable mPacket that ended at 2 500 000 ps (line_free) the wait counts from the availability
    let mut c = chk();
    c.frame(&TxFrame { prio: 7, express: true, fragments: vec![(2_500_000, 2_600_000)], available: 2_000_000, line_free: 2_500_000, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(ids(&c), vec!["TSN-P4"]);
}

#[test]
fn p3_a_frame_available_within_hold_advance_before_a_hold_waits_for_the_release() {
    // the window is 400 .. 600 ns, holdAdvance 100 ns and the selection latency 12 800 ps: a frame available from 287 200 ps on may be deferred to the release (a Port that
    // evaluates its queues once per clock sees a frame that became ready a clock earlier inside the lead), one that became ready a ps earlier is not
    let mut c = chk();
    c.frame(&pre(&[(600_000, 700_000)], 287_200));
    assert!(ids(&c).is_empty(), "available exactly holdAdvance + latency before the hold: deferred to the release");
    let mut c = chk();
    c.frame(&pre(&[(287_199 + 12_801, 380_000)], 287_199));
    assert_eq!(ids(&c), vec!["TSN-P3"], "one ps earlier it is not deferred and starting later than the latency is late");
    let mut c = chk();
    c.frame(&pre(&[(287_199 + 12_800, 380_000)], 287_199));
    assert!(ids(&c).is_empty(), "at the latency it starts in time");
}

#[test]
fn p5_advance() {
    // holdAdvance 100 ns, releaseAdvance 50 ns: the window is 400 .. 600 ns
    let mut c = chk();
    c.requests(&[300_000], &[550_000]);
    assert!(ids(&c).is_empty(), "at limit");
    let mut c = chk();
    c.requests(&[300_001], &[550_000]);
    assert_eq!(ids(&c), vec!["TSN-P5"], "hold one ps late");
    let mut c = chk();
    c.requests(&[300_000], &[550_001]);
    assert_eq!(ids(&c), vec!["TSN-P5"], "release one ps late");
    let mut c = chk();
    c.requests(&[399_000], &[599_000]);
    assert_eq!(ids(&c), vec!["TSN-P5"], "negative");
}

/// (rule id, kind, ids reported): `neg` a gross violation, `limit` the last conforming case, `exact` one unit (a ps, a fragment) beyond it.
fn cases() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let on = |f: TxFrame| {
        let mut c = chk();
        c.frame(&f);
        ids(&c)
    };
    let req = |h: Ps, r: Ps| {
        let mut c = chk();
        c.requests(&[h], &[r]);
        ids(&c)
    };
    let lim4 = 80 * 800 + 12_800;
    let express = |prio: u8, frags: Vec<(Ps, Ps)>| TxFrame { prio, express: true, fragments: frags, available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] };
    vec![
        ("TSN-P1", "neg", on(TxFrame { prio: 7, express: false, fragments: vec![(0, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] })),
        ("TSN-P1", "limit", on(pre(&[(0, 100_000), (150_000, 250_000)], 0))),
        ("TSN-P1", "exact", on(express(7, vec![(0, 40_000), (50_000, 90_000)]))),
        ("TSN-P2", "neg", on(pre(&[(450_000, 550_000)], 450_000))),
        ("TSN-P2", "limit", on(pre(&[(300_000, 400_000)], 300_000))),
        ("TSN-P2", "exact", on(pre(&[(300_000, 400_001)], 300_000))),
        ("TSN-P3", "neg", on(pre(&[(900_000, 990_000)], 450_000))),
        ("TSN-P3", "limit", on(pre(&[(600_000 + 12_800, 700_000)], 450_000))),
        ("TSN-P3", "exact", on(pre(&[(600_000 + 12_801, 700_000)], 450_000))),
        ("TSN-P4", "neg", on(exp(2_500_000, 2_000_000))),
        ("TSN-P4", "limit", on(exp(2_000_000 + lim4, 2_000_000))),
        ("TSN-P4", "exact", on(exp(2_000_000 + lim4 + 1, 2_000_000))),
        ("TSN-P5", "neg", req(399_000, 599_000)),
        ("TSN-P5", "limit", req(300_000, 550_000)),
        ("TSN-P5", "exact", req(300_001, 550_000)),
    ]
}

#[test]
fn coverage() {
    let cs = cases();
    for r in PreRule::ALL {
        let id = r.id();
        for kind in ["neg", "limit", "exact"] {
            let hits: Vec<_> = cs.iter().filter(|c| c.0 == id && c.1 == kind).collect();
            assert_eq!(hits.len(), 1, "{id} has {} {kind} cases", hits.len());
            let want: Vec<&str> = if kind == "limit" { vec![] } else { vec![id] };
            assert_eq!(hits[0].2, want, "{id} {kind}");
        }
    }
    assert_eq!(cs.len(), 3 * PreRule::ALL.len(), "a case for a rule that is not in the catalogue");
}
