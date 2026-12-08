// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration rules: the gate control list (`TSN-G6` .. `TSN-G9`) and the credit-based shaper classes (`TSN-C2` .. `TSN-C6`). Each has a negative, an at-limit case (the legal
//! extreme: no report) and an exact case (one unit beyond: exactly that rule; the unit is a picosecond, a nanosecond, a bit per second or a percent).
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use tsn::cbs::CbsPortCfg;
use tsn::gcl::{GateList, GateOp, GclCaps};
use tsn::rules::{CbsRule, GclRule, Log};

fn gl(cycle: u64, ops: Vec<GateOp>) -> Vec<&'static str> {
    let mut log: Log<GclRule> = Log::default();
    GateList::new(0, cycle, ops).check(&GclCaps { list_max: 4, interval_max: 5_000_000, tick: 6_400 }, &mut log);
    log.ids()
}

#[test]
fn gate_list_rules() {
    let op = |ps: u64| GateOp { kind: tsn::gcl::OpKind::SetGateStates, states: 0xFF, interval: ps };
    // G6: cycle time positive and at least one tick
    assert_eq!(gl(0, vec![op(6_400)]), vec!["TSN-G6"]);
    assert_eq!(gl(6_399, vec![op(6_400)]), vec!["TSN-G6"]);
    assert!(gl(6_400, vec![op(6_400)]).is_empty());
    // G7: list length at most 4
    assert!(gl(100_000, vec![op(6_400); 4]).is_empty());
    assert_eq!(gl(100_000, vec![op(6_400); 5]), vec!["TSN-G7"]);
    assert_eq!(gl(100_000, vec![op(6_400); 40]), vec!["TSN-G7"]);
    // G8: interval at most 5 000 000 ps (the capability): a multiple of the tick below and above
    assert!(gl(100_000_000, vec![op(4_998_400)]).is_empty() || gl(100_000_000, vec![op(4_998_400)]) == vec!["TSN-G9"]);
    let caps_ok = |ps: u64| {
        let mut log: Log<GclRule> = Log::default();
        GateList::new(0, 100_000_000, vec![op(ps)]).check(&GclCaps { list_max: 4, interval_max: 5_000_000, tick: 1 }, &mut log);
        log.ids()
    };
    assert!(caps_ok(5_000_000).is_empty());
    assert_eq!(caps_ok(5_000_001), vec!["TSN-G8"]);
    assert_eq!(caps_ok(50_000_000), vec!["TSN-G8"]);
    // G9: a whole number of ticks
    assert!(gl(100_000, vec![op(6_400), op(12_800)]).is_empty());
    assert_eq!(gl(100_000, vec![op(6_401)]), vec!["TSN-G9"]);
    assert_eq!(gl(100_000, vec![op(6_399)]), vec!["TSN-G9"]);
}

fn cc(f: impl Fn(&mut CbsPortCfg)) -> Vec<&'static str> {
    let mut c = CbsPortCfg { rate_bps: 1_000_000_000, idle: [None; 8], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0; 8], lock: [false; 8], send_slope: [None; 8] };
    c.idle[7] = Some(500_000_000);
    c.idle[6] = Some(200_000_000);
    c.delta_pct[7] = 50;
    c.delta_pct[6] = 25;
    f(&mut c);
    let mut log: Log<CbsRule> = Log::default();
    c.check(&mut log);
    log.ids()
}

#[test]
fn cbs_config_rules() {
    assert!(cc(|_| {}).is_empty());
    // C2: idleSlope at most portTransmitRate (the class is also over the reservable bandwidth: set the percentages to 100 so that only C2 can fire)
    let big = |c: &mut CbsPortCfg, v: u64| {
        c.delta_pct[7] = 500;
        c.delta_pct[6] = 500;
        c.idle[7] = Some(v);
        c.idle[6] = Some(0);
    };
    assert!(cc(|c| big(c, 1_000_000_000)).is_empty());
    assert_eq!(cc(|c| big(c, 1_000_000_001)), vec!["TSN-C2"]);
    assert_eq!(cc(|c| big(c, 4_000_000_000)), vec!["TSN-C2"]);
    // C3: sendSlope = idleSlope - portTransmitRate
    assert!(cc(|c| c.send_slope[7] = Some(-500_000_000)).is_empty());
    assert_eq!(cc(|c| c.send_slope[7] = Some(-499_999_999)), vec!["TSN-C3"]);
    assert_eq!(cc(|c| c.send_slope[7] = Some(500_000_000)), vec!["TSN-C3"]);
    // C4: the shaped classes are above every strict priority class, and one strict priority class exists
    assert!(cc(|c| {
        c.idle = [None; 8];
        c.idle[7] = Some(1);
    })
    .is_empty());
    assert_eq!(cc(|c| c.idle[3] = Some(1)), vec!["TSN-C4"]);
    assert_eq!(
        cc(|c| {
            c.idle = [Some(1); 8];
        }),
        vec!["TSN-C4"]
    );
    // C5: the reservable bandwidth: class 7 may reserve 50 % (500 Mb/s), class 6 25 % more (775 Mb/s together with a free class 7)
    assert!(cc(|c| c.idle[7] = Some(500_000_000)).is_empty());
    assert_eq!(cc(|c| c.idle[7] = Some(500_000_001)), vec!["TSN-C5"]);
    assert!(cc(|c| c.idle[6] = Some(250_000_000)).is_empty());
    assert_eq!(cc(|c| c.idle[6] = Some(250_000_001)), vec!["TSN-C5"]);
    assert!(cc(|c| {
        c.idle[7] = Some(100_000_000);
        c.idle[6] = Some(650_000_000);
    })
    .is_empty());
    assert_eq!(
        cc(|c| {
            c.idle[7] = Some(100_000_000);
            c.idle[6] = Some(650_000_001);
        }),
        vec!["TSN-C5"]
    );
    // lockClassBandwidth: class 6 is limited to its own 25 %
    assert!(cc(|c| {
        c.lock[6] = true;
        c.idle[7] = Some(100_000_000);
        c.idle[6] = Some(250_000_000);
    })
    .is_empty());
    assert_eq!(
        cc(|c| {
            c.lock[6] = true;
            c.idle[7] = Some(100_000_000);
            c.idle[6] = Some(250_000_001);
        }),
        vec!["TSN-C5"]
    );
}

#[test]
fn gated_idle_slope() {
    // C6: idleSlope x cycle / open at most portTransmitRate: 500 Mb/s with the gate open a quarter of the cycle is 2 Gb/s: too much for a 1 Gb/s port; open half the cycle it is exactly 1 Gb/s
    let mut c = CbsPortCfg { rate_bps: 1_000_000_000, idle: [None; 8], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0; 8], lock: [false; 8], send_slope: [None; 8] };
    c.idle[7] = Some(500_000_000);
    let chk = |open: u64| {
        let mut log: Log<CbsRule> = Log::default();
        c.check_gated(7, 1_000_000, open, &mut log);
        log.ids()
    };
    assert!(chk(500_000).is_empty());
    assert!(chk(1_000_000).is_empty());
    assert_eq!(chk(499_999), vec!["TSN-C6"]);
    assert_eq!(chk(250_000), vec!["TSN-C6"]);
    assert_eq!(chk(0), vec!["TSN-C6"]);
}

#[test]
fn c6_one_unit_over_the_rate() {
    // cycle 1 ps, gate open the whole time: idleSlope one bit per second above portTransmitRate is over, equal is at the limit
    let mut c = CbsPortCfg { rate_bps: 1_000_000_000, idle: [None; 8], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0; 8], lock: [false; 8], send_slope: [None; 8] };
    c.idle[7] = Some(1_000_000_000);
    let mut log: Log<CbsRule> = Log::default();
    c.check_gated(7, 1, 1, &mut log);
    assert!(log.is_empty());
    c.idle[7] = Some(1_000_000_001);
    c.check_gated(7, 1, 1, &mut log);
    assert_eq!(log.ids(), vec!["TSN-C6"]);
}

#[test]
fn the_credit_threshold_is_exactly_zero() {
    // rate 3, idle 2: the send slope is -1 per ps, so one ps of transmission leaves a credit of exactly one unit below zero
    let mut c = tsn::cbs::Cbs::new(3, 2, 1, 1);
    assert!(c.allowed());
    c.set(0, Some(true), None, Some(true));
    c.advance(1);
    assert_eq!(c.credit, -1);
    assert!(!c.allowed());
    c.set(1, Some(false), None, None);
    c.advance(1 + 1); // one ps at the idle slope 2 brings it to +1
    assert!(c.allowed());
}

#[test]
fn the_pin_rule_reports() {
    let mut l: Log<tsn::rules::PinRule> = Log::default();
    l.report(tsn::rules::PinRule::Unknown, 5, "x".into());
    assert_eq!(l.ids(), vec!["TSN-U1"]);
    // negative: no report without an unknown pin value (U1 has no numeric limit)
    let l: Log<tsn::rules::PinRule> = Log::default();
    assert!(l.ids().is_empty());
}

/// One table of the three required cases of every configuration rule, so that a rule that lost one of them fails here: neg = grossly wrong, limit = the legal extreme (no report),
/// exact = one unit beyond (a picosecond, a list entry, a b/s). Clauses: G6 .. G9 8.6.9.4 / 12.29 and Qcw-2023 YANG, C2 .. C6 8.6.8.2 / 34.3 / Annex L.
#[test]
fn every_configuration_rule_has_its_negative_limit_and_exact_case() {
    let op = |ps: u64| GateOp { kind: tsn::gcl::OpKind::SetGateStates, states: 0xFF, interval: ps };
    let g8 = |ps: u64| {
        let mut log: Log<GclRule> = Log::default();
        GateList::new(0, 100_000_000, vec![op(ps)]).check(&GclCaps { list_max: 4, interval_max: 5_000_000, tick: 1 }, &mut log);
        log.ids()
    };
    let big = |c: &mut CbsPortCfg, v: u64| {
        c.delta_pct[7] = 500;
        c.delta_pct[6] = 500;
        c.idle[7] = Some(v);
        c.idle[6] = Some(0);
    };
    let c6 = |open: u64| {
        let mut c = CbsPortCfg { rate_bps: 1_000_000_000, idle: [None; 8], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0; 8], lock: [false; 8], send_slope: [None; 8] };
        c.idle[7] = Some(500_000_000);
        let mut log: Log<CbsRule> = Log::default();
        c.check_gated(7, 1_000_000, open, &mut log);
        log.ids()
    };
    let only7 = |c: &mut CbsPortCfg| {
        c.idle = [None; 8];
        c.idle[7] = Some(1);
    };
    let cases: Vec<(&str, &str, Vec<&'static str>)> = vec![
        ("TSN-G6", "neg", gl(0, vec![op(6_400)])),
        ("TSN-G6", "limit", gl(6_400, vec![op(6_400)])),
        ("TSN-G6", "exact", gl(6_399, vec![op(6_400)])),
        ("TSN-G7", "neg", gl(100_000, vec![op(6_400); 40])),
        ("TSN-G7", "limit", gl(100_000, vec![op(6_400); 4])),
        ("TSN-G7", "exact", gl(100_000, vec![op(6_400); 5])),
        ("TSN-G8", "neg", g8(50_000_000)),
        ("TSN-G8", "limit", g8(5_000_000)),
        ("TSN-G8", "exact", g8(5_000_001)),
        ("TSN-G9", "neg", gl(100_000, vec![op(3_200)])),
        ("TSN-G9", "limit", gl(100_000, vec![op(12_800)])),
        ("TSN-G9", "exact", gl(100_000, vec![op(6_401)])),
        ("TSN-C2", "neg", cc(|c| big(c, 4_000_000_000))),
        ("TSN-C2", "limit", cc(|c| big(c, 1_000_000_000))),
        ("TSN-C2", "exact", cc(|c| big(c, 1_000_000_001))),
        ("TSN-C3", "neg", cc(|c| c.send_slope[7] = Some(500_000_000))),
        ("TSN-C3", "limit", cc(|c| c.send_slope[7] = Some(-500_000_000))),
        ("TSN-C3", "exact", cc(|c| c.send_slope[7] = Some(-499_999_999))),
        ("TSN-C4", "neg", cc(|c| c.idle = [Some(1); 8])),
        ("TSN-C4", "limit", cc(only7)),
        ("TSN-C4", "exact", cc(|c| c.idle[3] = Some(1))),
        ("TSN-C5", "neg", cc(|c| c.idle[7] = Some(900_000_000))),
        ("TSN-C5", "limit", cc(|c| c.idle[7] = Some(500_000_000))),
        ("TSN-C5", "exact", cc(|c| c.idle[7] = Some(500_000_001))),
        ("TSN-C6", "neg", c6(0)),
        ("TSN-C6", "limit", c6(500_000)),
        ("TSN-C6", "exact", c6(499_999)),
    ];
    for (rule, kind, got) in &cases {
        let want: Vec<&str> = if *kind == "limit" { vec![] } else { vec![*rule] };
        assert_eq!(got, &want, "{rule} {kind}");
    }
    let cfg = ["TSN-G6", "TSN-G7", "TSN-G8", "TSN-G9", "TSN-C2", "TSN-C3", "TSN-C4", "TSN-C5", "TSN-C6"];
    let known: Vec<&str> = GclRule::ALL.iter().map(|r| r.id()).chain(CbsRule::ALL.iter().map(|r| r.id())).collect();
    for r in cfg {
        assert!(known.contains(&r), "{r} is not in the catalogue");
        for kind in ["neg", "limit", "exact"] {
            assert_eq!(cases.iter().filter(|c| c.0 == r && c.1 == kind).count(), 1, "{r} {kind}");
        }
    }
}
