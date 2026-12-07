// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-stream filtering and policing (`tsn::psfp`): the reference model, and the judge against a second, independently driven instance standing for the design under test whose
//! decision is altered at one frame. Every `PsfpRule` has a negative, an at-limit case and an exact case (one octet or one picosecond beyond).
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::Ps;
use tsn::psfp::*;
use tsn::rules::PsfpRule;

/// filter 0: stream 7, maximum SDU 100, gate 0, meter 0; filter 1: any stream, priority 3, gate 1 (never open).
/// gate 0: base 0, cycle 1000 ns: open 400 ns with IPV 6 and 200 octets, closed 600 ns.
fn model(f: impl Fn(&mut Psfp)) -> Psfp {
    let mut p = Psfp::default();
    let mut f0 = StreamFilter::new(Some(7), None, 0);
    f0.max_sdu = 100;
    f0.meter = Some(0);
    p.filters.push(f0);
    p.filters.push(StreamFilter::new(None, Some(3), 1));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: true, ipv: Some(6), interval_ns: 400, octet_max: Some(200) }, SgOp { open: false, ipv: None, interval_ns: 600, octet_max: None }]));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: false, ipv: None, interval_ns: 1000, octet_max: None }]));
    // 1 Gb/s committed rate, 200 octets of burst, no excess
    p.meters.push(FlowMeter::new(1_000_000_000, 200, 0, 0));
    f(&mut p);
    p
}

#[derive(Clone, Copy)]
struct Fr {
    t: Ps,
    handle: u32,
    prio: u8,
    sdu: u32,
}

/// Run `frames` through the judge; the design is a second instance of the same configuration whose decision for frame `alter.0` is replaced by `alter.1(decision)`.
fn run(cfg: impl Fn(&mut Psfp), frames: &[Fr], alter: Option<(usize, fn(Decision) -> Decision)>) -> Vec<&'static str> {
    let mut chk = PsfpChecker::new(model(&cfg));
    let mut dut = model(&cfg);
    for (i, f) in frames.iter().enumerate() {
        let mut d = dut.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false);
        if let Some((k, a)) = alter {
            if k == i {
                d = a(d);
            }
        }
        chk.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false, d);
    }
    let mut ids: Vec<&'static str> = chk.log.v.iter().map(|v| v.rule.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn pass(_: Decision) -> Decision {
    Decision::Pass { ipv: Some(6), de: false }
}
fn pass0(_: Decision) -> Decision {
    Decision::Pass { ipv: None, de: false }
}
fn drop_any(_: Decision) -> Decision {
    Decision::Discard(Drop::MeterRed)
}
fn no_ipv(d: Decision) -> Decision {
    match d {
        Decision::Pass { de, .. } => Decision::Pass { ipv: None, de },
        x => x,
    }
}
fn fr(t: Ps, sdu: u32) -> Fr {
    Fr { t, handle: 7, prio: 0, sdu }
}
fn none(_: &mut Psfp) {}
/// no flow meter: only the filter and the gate act
fn nometer(p: &mut Psfp) {
    p.filters[0].meter = None;
}

#[test]
fn f1_maximum_sdu() {
    assert!(run(none, &[fr(1000, 100)], Some((0, pass))).is_empty(), "at limit: 100 octets pass");
    assert_eq!(run(none, &[fr(1000, 101)], Some((0, pass))), vec!["TSN-F1"], "exact: 101 octets");
    assert_eq!(run(none, &[fr(1000, 1500)], Some((0, pass))), vec!["TSN-F1"], "negative");
    // blocked after an oversize frame when enabled: a later conforming frame is discarded
    let blk = |p: &mut Psfp| p.filters[0].block_oversize_enable = true;
    assert!(run(blk, &[fr(1000, 101), fr(2000, 50)], None).is_empty());
    assert_eq!(run(blk, &[fr(1000, 101), fr(2000, 50)], Some((1, pass))), vec!["TSN-F1"]);
}

#[test]
fn f2_gate_closed() {
    // the gate is open for 400 ns: 399 999 ps is open, 400 000 ps closed
    assert!(run(none, &[fr(399_999, 50)], Some((0, pass))).is_empty());
    assert_eq!(run(none, &[fr(400_000, 50)], Some((0, pass))), vec!["TSN-F2"]);
    assert_eq!(run(none, &[fr(700_000, 50)], Some((0, pass))), vec!["TSN-F2"]);
    // and open again at the next cycle start
    assert!(run(none, &[fr(1_000_000, 50)], Some((0, pass))).is_empty());
}

#[test]
fn f3_octets_left() {
    // 200 octets per interval: 100 + 100 pass (the meter bucket also holds 200 octets), 1 more does not
    let two = [fr(1000, 100), fr(2000, 100)];
    assert!(run(nometer, &two, Some((1, pass))).is_empty(), "at limit");
    let three = [fr(1000, 100), fr(2000, 100), fr(3000, 1)];
    assert_eq!(run(nometer, &three, Some((2, pass))), vec!["TSN-F3"], "exact: one octet over");
    // the next cycle starts a new interval
    let next = [fr(1000, 100), fr(2000, 100), fr(1_001_000, 100)];
    assert!(run(nometer, &next, Some((2, pass))).is_empty());
}

#[test]
fn f4_permanent_discarding() {
    let perm = |p: &mut Psfp| {
        nometer(p);
        p.gates[0].closed_due_invalid_rx_enable = true;
    };
    // a frame in the closed part closes the gate for good: the frame in the next open part is discarded as well
    let fs = [fr(500_000, 10), fr(1_001_000, 10)];
    assert!(run(perm, &fs, None).is_empty());
    assert_eq!(run(perm, &fs, Some((1, pass))), vec!["TSN-F4"]);
    // without the enable the later frame passes
    assert!(run(none, &fs, Some((1, pass))).is_empty() || run(none, &fs, Some((1, pass))) == vec!["TSN-F2"]);
    let oct = |p: &mut Psfp| {
        nometer(p);
        p.gates[0].closed_due_octets_enable = true;
    };
    let fs2 = [fr(1000, 100), fr(2000, 90), fr(3000, 20), fr(1_001_000, 10)];
    assert!(run(oct, &fs2, None).is_empty());
    assert_eq!(run(oct, &fs2, Some((3, pass))), vec!["TSN-F4"]);
    // the frame that exceeds the octets is itself an ordinary octets discard
    assert_eq!(run(oct, &fs2, Some((2, pass))), vec!["TSN-F3"]);
}

#[test]
fn f5_ipv() {
    assert!(run(none, &[fr(1000, 50)], Some((0, |d| d))).is_empty());
    assert_eq!(run(none, &[fr(1000, 50)], Some((0, no_ipv))), vec!["TSN-F5"]);
    assert_eq!(run(none, &[fr(1000, 50)], Some((0, |_| Decision::Pass { ipv: Some(1), de: false }))), vec!["TSN-F5"]);
}

#[test]
fn f6_flow_meter() {
    // the bucket holds 200 octets: two 100 octet frames at t = 0 are green, a third is red; 100 octets refill in 800 ns at 1 Gb/s
    let a = |t: Ps| [fr(0, 78), fr(1000, 78), fr(t, 78)];
    // use a gate that stays open so only the meter acts
    let open = |p: &mut Psfp| {
        p.gates[0] = StreamGate::new(0, 1_000_000_000, vec![SgOp { open: true, ipv: None, interval_ns: 1_000_000, octet_max: None }]);
    };
    assert_eq!(run(open, &a(5001), Some((2, pass0))), vec!["TSN-F6"], "negative: red frame passed");
    // after 800 ns (+ the 1 ns offset of the second frame) the bucket has 100 octets again: green at the limit
    let t_ok = 800_000;
    assert!(run(open, &a(t_ok), Some((2, pass0))).is_empty(), "at limit: exactly refilled");
    assert_eq!(run(open, &a(t_ok - 1), Some((2, pass0))), vec!["TSN-F6"], "exact: one ps early is red");
    // yellow: with an excess bucket and DropOnYellow false the frame passes marked drop eligible; with DropOnYellow it is discarded
    let yel = |p: &mut Psfp| {
        open(p);
        p.meters[0] = FlowMeter::new(0, 100, 0, 100);
    };
    let two = [fr(0, 78), fr(10, 78)];
    assert!(run(yel, &two, Some((1, |_| Decision::Pass { ipv: None, de: true }))).is_empty());
    assert_eq!(run(yel, &two, Some((1, |_| Decision::Pass { ipv: None, de: false }))), vec!["TSN-F6"]);
    let dy = |p: &mut Psfp| {
        yel(p);
        p.meters[0].drop_on_yellow = true;
    };
    assert_eq!(run(dy, &two, Some((1, |_| Decision::Pass { ipv: None, de: true }))), vec!["TSN-F6"]);
    // MarkAllFramesRed: after one red frame everything is red
    let mar = |p: &mut Psfp| {
        open(p);
        p.meters[0].mark_all_red_enable = true;
    };
    let fs = [fr(0, 78), fr(1, 78), fr(2, 78), fr(5_000_000, 10)];
    assert!(run(mar, &fs, Some((3, drop_any))).is_empty());
    assert_eq!(run(mar, &fs, Some((3, pass0))), vec!["TSN-F6"]);
}

#[test]
fn f7_unjustified_discard_and_unmatched() {
    assert_eq!(run(none, &[fr(1000, 50)], Some((0, drop_any))), vec!["TSN-F7"]);
    // a frame of a stream no filter matches is queued untouched
    let un = [Fr { t: 1000, handle: 9, prio: 0, sdu: 5000 }];
    assert!(run(none, &un, Some((0, |_| Decision::Pass { ipv: None, de: false }))).is_empty());
    assert_eq!(run(none, &un, Some((0, drop_any))), vec!["TSN-F7"]);
    // the wildcard filter 1 (priority 3) sends such a frame to the closed gate 1
    let w = [Fr { t: 1000, handle: 9, prio: 3, sdu: 50 }];
    assert_eq!(run(none, &w, Some((0, pass))), vec!["TSN-F2"]);
}

#[test]
fn f8_counters() {
    let mut chk = PsfpChecker::new(model(none));
    let mut dut = model(none);
    for f in [fr(1000, 50), fr(2000, 101), fr(500_000, 10)] {
        let d = dut.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false);
        chk.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false, d);
    }
    let f = &dut.filters[0];
    let right = [f.matching, f.passing_sdu, f.not_passing_sdu, f.passing_frame, f.not_passing_frame, f.red];
    assert_eq!(right, [3, 2, 1, 1, 1, 0]);
    chk.counters(0, 0, right);
    assert!(chk.log.is_empty(), "at limit: exact counters");
    for i in 0..6 {
        let mut c = PsfpChecker::new(chk.model.clone());
        let mut bad = right;
        bad[i] += 1;
        c.counters(0, 0, bad);
        assert_eq!(c.log.ids(), vec!["TSN-F8"], "counter {i} one off");
    }
    let mut c = PsfpChecker::new(chk.model.clone());
    c.counters(0, 0, [0; 6]);
    assert_eq!(c.log.ids(), vec!["TSN-F8"]);
}

/// Every rule's three cases, run again here as a table: (rule id, kind, ids the judge reports). `neg` is a gross violation, `limit` the last conforming case (nothing may be
/// reported), `exact` the smallest violation (one octet, one picosecond, one counter, one priority beyond).
fn cases() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let open = |p: &mut Psfp| {
        p.gates[0] = StreamGate::new(0, 1_000_000_000, vec![SgOp { open: true, ipv: None, interval_ns: 1_000_000, octet_max: None }]);
    };
    let perm = |p: &mut Psfp| {
        nometer(p);
        p.gates[0].closed_due_invalid_rx_enable = true;
    };
    let a = |t: Ps| [fr(0, 78), fr(1000, 78), fr(t, 78)];
    let mut v: Vec<(&'static str, &'static str, Vec<&'static str>)> = Vec::new();
    let mut add = |id, kind, r| v.push((id, kind, r));
    add("TSN-F1", "neg", run(none, &[fr(1000, 1500)], Some((0, pass))));
    add("TSN-F1", "limit", run(none, &[fr(1000, 100)], Some((0, pass))));
    add("TSN-F1", "exact", run(none, &[fr(1000, 101)], Some((0, pass))));
    add("TSN-F2", "neg", run(none, &[fr(700_000, 50)], Some((0, pass))));
    add("TSN-F2", "limit", run(none, &[fr(399_999, 50)], Some((0, pass))));
    add("TSN-F2", "exact", run(none, &[fr(400_000, 50)], Some((0, pass))));
    add("TSN-F3", "neg", run(nometer, &[fr(1000, 100), fr(2000, 100), fr(3000, 100)], Some((2, pass))));
    add("TSN-F3", "limit", run(nometer, &[fr(1000, 100), fr(2000, 100)], Some((1, pass))));
    add("TSN-F3", "exact", run(nometer, &[fr(1000, 100), fr(2000, 100), fr(3000, 1)], Some((2, pass))));
    add("TSN-F4", "neg", run(perm, &[fr(500_000, 10), fr(1_001_000, 10)], Some((1, pass))));
    add("TSN-F4", "limit", run(perm, &[fr(399_999, 10), fr(1_001_000, 10)], Some((1, pass))));
    add("TSN-F4", "exact", run(perm, &[fr(400_000, 10), fr(1_001_000, 10)], Some((1, pass))));
    add("TSN-F5", "neg", run(none, &[fr(1000, 50)], Some((0, no_ipv))));
    add("TSN-F5", "limit", run(none, &[fr(1000, 50)], Some((0, |d| d))));
    add("TSN-F5", "exact", run(none, &[fr(1000, 50)], Some((0, |_| Decision::Pass { ipv: Some(5), de: false }))));
    add("TSN-F6", "neg", run(open, &a(5001), Some((2, pass0))));
    add("TSN-F6", "limit", run(open, &a(800_000), Some((2, pass0))));
    add("TSN-F6", "exact", run(open, &a(799_999), Some((2, pass0))));
    add("TSN-F7", "neg", run(none, &[fr(1000, 50)], Some((0, drop_any))));
    add("TSN-F7", "limit", run(none, &[fr(1000, 50)], Some((0, |d| d))));
    add("TSN-F7", "exact", run(none, &[fr(399_999, 50)], Some((0, drop_any))));
    let counters = |mutate: fn(&mut [u64; 6])| {
        let mut chk = PsfpChecker::new(model(none));
        let mut dut = model(none);
        for f in [fr(1000, 50), fr(2000, 101), fr(500_000, 10)] {
            let d = dut.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false);
            chk.frame(f.t, f.handle, f.prio, f.sdu, f.sdu + 22, false, d);
        }
        let f = &dut.filters[0];
        let mut c = [f.matching, f.passing_sdu, f.not_passing_sdu, f.passing_frame, f.not_passing_frame, f.red];
        mutate(&mut c);
        chk.counters(0, 0, c);
        chk.log.ids()
    };
    add("TSN-F8", "neg", counters(|c| *c = [0; 6]));
    add("TSN-F8", "limit", counters(|_| {}));
    add("TSN-F8", "exact", counters(|c| c[5] += 1));
    v
}

#[test]
fn coverage() {
    // every rule of the catalogue has the three cases and the judge gives exactly the verdict that kind requires: nothing for the last conforming case, exactly the rule otherwise
    let cs = cases();
    for r in PsfpRule::ALL {
        let id = r.id();
        for kind in ["neg", "limit", "exact"] {
            let hits: Vec<_> = cs.iter().filter(|c| c.0 == id && c.1 == kind).collect();
            assert_eq!(hits.len(), 1, "{id} has {} {kind} cases", hits.len());
            let want: Vec<&str> = if kind == "limit" { vec![] } else { vec![id] };
            assert_eq!(hits[0].2, want, "{id} {kind}");
        }
    }
    assert_eq!(cs.len(), 3 * PsfpRule::ALL.len(), "a case for a rule that is not in the catalogue");
}
