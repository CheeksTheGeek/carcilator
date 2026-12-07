// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transmitting port judge (`tsn::port`): gate control list, guard band, queueMaxSDU, strict priority, credit-based shaper. Every rule of `GclRule`, `SelRule`, `CbsRule`
//! that a transmission trace can break has a negative (a gross violation), an at-limit case (the boundary value that is still legal, no report) and a picosecond-exact case (the
//! boundary plus one unit, reporting exactly that rule). `coverage` fails when a rule lacks one of the three.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::Ps;
use tsn::cbs::CbsPortCfg;
use tsn::gcl::{GateList, GateMachine, GateOp};
use tsn::port::{PortCfg, PortChecker};
use tsn::rules::{CbsRule, GclRule, SelRule};

#[derive(Clone, Copy)]
enum E {
    Enq(Ps, u32, u8, u32),
    Tx(Ps, u32, u8, u32),
    Gate(Ps, u8),
    Fin(Ps, Option<u64>, Option<u64>),
}

const CYC: Ps = 10_000_000; // 10 us
const OPEN7: Ps = 4_000_000; // TC7 open 0 .. 4 us, TC0 open 4 .. 10 us
const L: u32 = 100; // octets DA..FCS
const FULL: Ps = (20 + L as Ps) * 800; // 96 000 ps
const WIRE: Ps = (8 + L as Ps) * 800; // 86 400 ps
const LAT: Ps = 12_800;

fn gated() -> PortCfg {
    let mut c = PortCfg::xgmii();
    let l = GateList::new(0, CYC, vec![GateOp::set(0x80, 4000), GateOp::set(0x01, 6000)]);
    c.gates = GateMachine::enable(0, l);
    c
}

fn cbs_cfg() -> PortCfg {
    let mut c = PortCfg::xgmii();
    c.cbs = CbsPortCfg { rate_bps: 10_000_000_000, idle: [None, None, None, None, None, None, None, Some(5_000_000_000)], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0, 0, 0, 0, 0, 0, 0, 75], lock: [false; 8], send_slope: [None; 8] };
    c
}

fn run(cfg: PortCfg, ev: &[E]) -> Vec<&'static str> {
    let mut p = PortChecker::new(cfg);
    for e in ev {
        match *e {
            E::Enq(t, id, prio, len) => p.enq(t, id, prio, len),
            E::Tx(t, id, prio, len) => p.tx(t, id, prio, len),
            E::Gate(t, s) => p.gate_obs(t, s),
            E::Fin(t, o, c) => p.finish(t, o, c),
        }
    }
    p.logs.ids()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum K {
    Neg,
    AtLimit,
    Over,
}

struct Case {
    rule: &'static str,
    kind: K,
    cfg: fn() -> PortCfg,
    ev: Vec<E>,
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    let mut add = |rule: &'static str, kind: K, cfg: fn() -> PortCfg, ev: Vec<E>| v.push(Case { rule, kind, cfg, ev });
    // TSN-G1: TC0 opens at 4 us
    add("TSN-G1", K::Neg, gated, vec![E::Enq(3_000_000, 1, 0, L), E::Tx(3_000_000, 1, 0, L)]);
    add("TSN-G1", K::AtLimit, gated, vec![E::Enq(OPEN7, 1, 0, L), E::Tx(OPEN7, 1, 0, L)]);
    add("TSN-G1", K::Over, gated, vec![E::Enq(OPEN7 - 1, 1, 0, L), E::Tx(OPEN7 - 1, 1, 0, L)]);
    // TSN-G2: TC7 closes at 4 us; the frame plus 20 octets must fit
    add("TSN-G2", K::Neg, gated, vec![E::Enq(3_950_000, 1, 7, L), E::Tx(3_950_000, 1, 7, L)]);
    add("TSN-G2", K::AtLimit, gated, vec![E::Enq(OPEN7 - FULL, 1, 7, L), E::Tx(OPEN7 - FULL, 1, 7, L)]);
    add("TSN-G2", K::Over, gated, vec![E::Enq(OPEN7 - FULL, 1, 7, L), E::Tx(OPEN7 - FULL + 1, 1, 7, L)]);
    // TSN-G3: queueMaxSDU 100 octets of SDU = 122 octets on the wire (22 octets of header, tag and FCS)
    fn sdu() -> PortCfg {
        let mut c = PortCfg::xgmii();
        c.max_sdu[7] = 100;
        c
    }
    add("TSN-G3", K::Neg, sdu, vec![E::Enq(0, 1, 7, 300), E::Tx(0, 1, 7, 300)]);
    add("TSN-G3", K::AtLimit, sdu, vec![E::Enq(0, 1, 7, 122), E::Tx(0, 1, 7, 122)]);
    add("TSN-G3", K::Over, sdu, vec![E::Enq(0, 1, 7, 123), E::Tx(0, 1, 7, 123)]);
    // TSN-G4: the gate states the Port reports; TC0 opens at exactly 4 us
    add("TSN-G4", K::Neg, gated, vec![E::Gate(1_000_000, 0x01)]);
    add("TSN-G4", K::AtLimit, gated, vec![E::Gate(OPEN7 - 1, 0x80), E::Gate(OPEN7, 0x01), E::Gate(CYC, 0x80), E::Gate(CYC + OPEN7, 0x01)]);
    add("TSN-G4", K::Over, gated, vec![E::Gate(OPEN7 - 1, 0x01)]);
    // TSN-G5: the TransmissionOverrun counter; a frame whose wire time ends exactly at the close is not an overrun (it still breaks the guard band: TSN-G2)
    add("TSN-G5", K::Neg, gated, vec![E::Fin(5_000_000, Some(7), None)]);
    add("TSN-G5", K::AtLimit, gated, vec![E::Fin(5_000_000, Some(0), None)]);
    add("TSN-G5", K::Over, gated, vec![E::Fin(5_000_000, Some(1), None)]);
    // TSN-G10
    fn ccerr() -> PortCfg {
        let mut c = PortCfg::xgmii();
        let mut m = GateMachine::enable(0, GateList::new(0, CYC, vec![GateOp::set(0xFF, 10_000)]));
        m.config_change(25_000_000, GateList::new(0, CYC, vec![GateOp::set(0x0F, 10_000)]));
        c.gates = m;
        c
    }
    add("TSN-G10", K::Neg, ccerr, vec![E::Fin(30_000_000, None, Some(5))]);
    add("TSN-G10", K::AtLimit, ccerr, vec![E::Fin(30_000_000, None, Some(1))]);
    add("TSN-G10", K::Over, ccerr, vec![E::Fin(30_000_000, None, Some(0))]);
    // TSN-S1: class 5 queued at the start of the selection window
    fn plain() -> PortCfg {
        PortCfg::xgmii()
    }
    let t = 100_000;
    add("TSN-S1", K::Neg, plain, vec![E::Enq(t - LAT, 1, 3, L), E::Enq(t - LAT, 2, 5, L), E::Enq(t - LAT, 3, 7, L), E::Tx(t, 1, 3, L)]);
    add("TSN-S1", K::AtLimit, plain, vec![E::Enq(t - LAT, 1, 3, L), E::Enq(t - LAT + 1, 2, 5, L), E::Tx(t, 1, 3, L)]);
    add("TSN-S1", K::Over, plain, vec![E::Enq(t - LAT, 1, 3, L), E::Enq(t - LAT, 2, 5, L), E::Tx(t, 1, 3, L)]);
    // TSN-S2: the line is idle with a frame available
    add("TSN-S2", K::Neg, plain, vec![E::Enq(0, 1, 3, L), E::Tx(500_000, 1, 3, L)]);
    add("TSN-S2", K::AtLimit, plain, vec![E::Enq(0, 1, 3, L), E::Tx(LAT, 1, 3, L)]);
    add("TSN-S2", K::Over, plain, vec![E::Enq(0, 1, 3, L), E::Tx(LAT + 1, 1, 3, L)]);
    // starvation at the end of the run is the same rule
    add("TSN-S2", K::Neg, plain, vec![E::Enq(0, 1, 3, L), E::Fin(1_000_000, None, None)]);
    // TSN-S3: order within a class
    add("TSN-S3", K::Neg, plain, vec![E::Enq(0, 1, 3, L), E::Enq(0, 2, 3, L), E::Tx(0, 2, 3, L)]);
    add("TSN-S3", K::AtLimit, plain, vec![E::Enq(0, 1, 3, L), E::Enq(0, 2, 3, L), E::Tx(0, 1, 3, L), E::Tx(FULL, 2, 3, L)]);
    add("TSN-S3", K::Over, plain, vec![E::Enq(0, 1, 3, L), E::Enq(0, 2, 3, L), E::Tx(0, 1, 3, L), E::Tx(FULL, 2, 3, L + 1)]);
    // TSN-S4: the Traffic Class Table maps priority 6 to class 6, the frame was queued as priority 5
    add("TSN-S4", K::Neg, plain, vec![E::Enq(0, 1, 5, L), E::Tx(0, 1, 2, L)]);
    add("TSN-S4", K::AtLimit, plain, vec![E::Enq(0, 1, 5, L), E::Tx(0, 1, 5, L)]);
    add("TSN-S4", K::Over, plain, vec![E::Enq(0, 1, 5, L), E::Tx(0, 1, 6, L)]);
    // TSN-C1: class 7 shaped at 5 Gb/s of 10: after a frame (wire 86 400 ps) credit is -432 bits, back to zero 86 400 ps after the frame ended
    let gap = FULL.max(WIRE + WIRE); // 172 800 ps after the start of the first frame
    add("TSN-C1", K::Neg, cbs_cfg, vec![E::Enq(0, 1, 7, L), E::Enq(0, 2, 7, L), E::Tx(0, 1, 7, L), E::Tx(FULL, 2, 7, L)]);
    add("TSN-C1", K::AtLimit, cbs_cfg, vec![E::Enq(0, 1, 7, L), E::Enq(0, 2, 7, L), E::Tx(0, 1, 7, L), E::Tx(gap, 2, 7, L)]);
    add("TSN-C1", K::Over, cbs_cfg, vec![E::Enq(0, 1, 7, L), E::Enq(0, 2, 7, L), E::Tx(0, 1, 7, L), E::Tx(gap - 1, 2, 7, L)]);
    // TSN-C7: hiCredit = maxInterferenceSize x idleSlope / portTransmitRate = 8000 x 1/2 = 4000 bits, reached 800 000 ps after the frame was queued (the line is busy until 800 000 ps)
    fn cbs_hi() -> PortCfg {
        let mut c = cbs_cfg();
        c.cbs.max_interf_bits[7] = 8000;
        c
    }
    let busy = |tx: Ps| vec![E::Enq(0, 1, 0, 980), E::Tx(0, 1, 0, 980), E::Enq(1, 2, 7, L), E::Tx(tx, 2, 7, L)];
    add("TSN-C7", K::Neg, cbs_hi, busy(810_000));
    add("TSN-C7", K::AtLimit, cbs_hi, busy(800_001));
    add("TSN-C7", K::Over, cbs_hi, busy(800_002));
    // the other half: loCredit = maxFrameSize x sendSlope / portTransmitRate holds while the frame is at most maxFrameSize (here 108 octets of preamble and frame = 864 bits)
    fn cbs_frame() -> PortCfg {
        let mut c = cbs_cfg();
        c.cbs.max_frame_bits[7] = 864;
        c
    }
    add("TSN-C7", K::Neg, cbs_frame, vec![E::Enq(0, 1, 7, 1000), E::Tx(0, 1, 7, 1000)]);
    add("TSN-C7", K::AtLimit, cbs_frame, vec![E::Enq(0, 1, 7, L), E::Tx(0, 1, 7, L)]);
    add("TSN-C7", K::Over, cbs_frame, vec![E::Enq(0, 1, 7, L + 1), E::Tx(0, 1, 7, L + 1)]);
    v
}

#[test]
fn every_case_reports_exactly_its_rule() {
    let mut n = 0;
    for (i, c) in cases().iter().enumerate() {
        let ids = run((c.cfg)(), &c.ev);
        let want: Vec<&str> = match c.kind {
            K::AtLimit => vec![],
            _ => vec![c.rule],
        };
        assert_eq!(ids, want, "case {i}: {} {:?}", c.rule, c.kind);
        n += 1;
    }
    assert!(n >= 30);
    println!("port cases: {n}");
}

#[test]
fn coverage() {
    let cs = cases();
    let all: Vec<&str> = GclRule::ALL.iter().map(|r| r.id()).chain(SelRule::ALL.iter().map(|r| r.id())).chain(CbsRule::ALL.iter().map(|r| r.id())).collect();
    // configuration rules are exercised in tests/config.rs
    let cfg_rules = ["TSN-G6", "TSN-G7", "TSN-G8", "TSN-G9", "TSN-C2", "TSN-C3", "TSN-C4", "TSN-C5", "TSN-C6", "TSN-C7"];
    for id in all {
        if cfg_rules.contains(&id) {
            continue;
        }
        for k in [K::Neg, K::AtLimit, K::Over] {
            assert!(cs.iter().any(|c| c.rule == id && c.kind == k), "{id} has no {k:?} case");
        }
    }
}

#[test]
fn guard_band_at_a_second_cycle_and_with_credit() {
    // the schedule repeats every 10 us: the same boundary one cycle later
    let ids = run(gated(), &[E::Enq(CYC + OPEN7 - FULL, 1, 7, L), E::Tx(CYC + OPEN7 - FULL, 1, 7, L)]);
    assert!(ids.is_empty(), "{ids:?}");
    let ids = run(gated(), &[E::Enq(CYC + OPEN7 - FULL, 1, 7, L), E::Tx(CYC + OPEN7 - FULL + 1, 1, 7, L)]);
    assert_eq!(ids, vec!["TSN-G2"]);
}

#[test]
fn overrun_counter_boundary() {
    // the wire time of the frame ends exactly at the gate-close: not an overrun (counter 0); one picosecond later: an overrun (counter 1). Both break the guard band (TSN-G2) because the
    // 12 octet gap does not fit, but the counter rule is satisfied when the Port counts right.
    let ids = run(gated(), &[E::Enq(OPEN7 - WIRE, 1, 7, L), E::Tx(OPEN7 - WIRE, 1, 7, L), E::Fin(5_000_000, Some(0), None)]);
    assert_eq!(ids, vec!["TSN-G2"]);
    let ids = run(gated(), &[E::Enq(OPEN7 - WIRE + 1, 1, 7, L), E::Tx(OPEN7 - WIRE + 1, 1, 7, L), E::Fin(5_000_000, Some(1), None)]);
    assert_eq!(ids, vec!["TSN-G2"]);
    let ids = run(gated(), &[E::Enq(OPEN7 - WIRE + 1, 1, 7, L), E::Tx(OPEN7 - WIRE + 1, 1, 7, L), E::Fin(5_000_000, Some(0), None)]);
    assert_eq!(ids, vec!["TSN-G2", "TSN-G5"]);
}
