// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Round 5: regressions of the seed sweep. Two legal scenarios made the judge report a rule the Port did not break:
//! * a frame whose end is not on the Port's transmit grid: the next frame starts on a column boundary (802.3-2022 46.3.1.4), so at a guard band edge it no longer fits where the
//!   judge, working to the picosecond, said it did (`TSN-S2`, `PortCfg::start_align`);
//! * an express frame behind a preemptable mPacket that could not be preempted: 802.3-2022 99.4.4 preempts only if at least 60 octets were sent and at least 64 octets remain, so a
//!   frame with fewer than 124 octets left is waited for to its end (`TSN-P4`, `TxFrame::uncut_until`, `Reassembler::cut_align`).
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use eth::mac::WireFrame;
use eth::merge::{SMD_E, SMD_S};
use periph::Ps;
use std::collections::HashMap;
use tsn::gcl::{GateList, GateMachine, GateOp};
use tsn::monitor::{GAP, Pkt, Reassembler};
use tsn::port::{PortCfg, PortChecker};
use tsn::preempt::{PreCfg, PreChecker, TxFrame};
use tsn::sched;

const COL: Ps = 6400;
const CLOSE7: Ps = 4_000_000; // TC7 closes at 4 us (625 columns), cycle 6.4 us (1000 columns)

fn gated(align: Ps) -> PortCfg {
    let mut c = PortCfg::xgmii();
    c.gates = GateMachine::enable(0, GateList::new(0, 6_400_000, vec![GateOp::set(0x80, 4000), GateOp::set(0x01, 2400)]));
    c.start_align = align;
    c
}

/// Two TC7 frames queued at the same instant; the first (120 octets, 112 000 ps with the overhead) ends 17.5 columns after it started, the second (`len2` octets) is sent at `t2`.
fn two_frames(align: Ps, len2: u32, t2: Ps) -> Vec<&'static str> {
    let mut p = PortChecker::new(gated(align));
    let t1 = 3_776_000; // column 590
    p.enq(t1, 1, 7, 120);
    p.enq(t1, 2, 7, len2);
    p.tx(t1, 1, 7, 120);
    p.tx(t2, 2, 7, len2);
    p.finish(t2 + 2_000_000, None, None);
    p.logs.ids()
}

#[test]
fn a_frame_starts_on_the_ports_grid_so_a_guard_band_edge_moves_to_the_next_window() {
    // the first frame ends at 3 888 000 ps (column 607.5): the next start is column 608 = 3 891 200 ps; a 120 octet frame (112 000 ps) then ends at 4 003 200 ps, after the gate closed
    assert_eq!(3_776_000 + 112_000, 3_888_000);
    assert_eq!(3_888_000_u64.div_ceil(COL) * COL, 3_891_200);
    assert_eq!((3_891_200 + 112_000 > CLOSE7) as u8, 1);
    // the Port waited for the next window (6.4 us): not a TSN-S2 violation on the grid ...
    assert!(two_frames(COL, 120, 6_400_000).is_empty());
    // ... and it is one for a Port that can start at any instant: it could have sent the frame at 3 888 000 ps, which fits exactly
    assert_eq!(two_frames(0, 120, 6_400_000), vec!["TSN-S2"]);
}

#[test]
fn the_grid_start_that_still_fits_must_be_taken() {
    // a 116 octet second frame (108 800 ps) fits when started on the grid: 3 891 200 + 108 800 = 4 000 000 ps, exactly the close
    assert_eq!(3_891_200 + 108_800, CLOSE7);
    assert!(two_frames(COL, 116, 3_891_200).is_empty(), "at the limit: sent at the grid start that fits exactly");
    // waiting for the next window is then a violation on the grid (the frame could have gone at 3 891 200 ps, the latency is 12 800 ps) ...
    assert_eq!(two_frames(COL, 116, 6_400_000), vec!["TSN-S2"]);
    // ... and a start one column later than the latency allows is reported too
    assert_eq!(two_frames(COL, 116, 3_891_200 + 12_800 + COL), vec!["TSN-G2", "TSN-S2"]);
}

#[test]
fn a_grid_of_one_picosecond_or_zero_is_no_grid() {
    let mut c = PortCfg::xgmii();
    c.start_align = 1;
    assert_eq!(c.align_up(1234), 1234);
    c.start_align = 0;
    assert_eq!(c.align_up(1234), 1234);
    c.start_align = COL;
    assert_eq!(c.align_up(0), 0);
    assert_eq!(c.align_up(1), COL);
    assert_eq!(c.align_up(COL), COL);
    assert_eq!(c.align_up(COL + 1), 2 * COL);
}

#[test]
fn the_scenario_ports_use_the_column_grid() {
    let s = sched::load_index_seed(0, 1);
    assert_eq!(s.port_cfg(1).start_align, COL);
}

// ---- TSN-P4 behind an mPacket that cannot be preempted ----

fn wire(t: Ps, pre6: u8, sfd: u8, body: Vec<u8>) -> WireFrame {
    let mut pre = vec![0x55; 7];
    pre[6] = pre6;
    let n = body.len() as u64;
    WireFrame { t_first: t, t_sfd: t + 7 * 800, t_ts: t + 8 * 800, t_end: t + (8 + n) * 800, pre, sfd, body, err: false }
}

/// A preemptable frame of `len` octets sent whole (one mPacket from `t0`), then an express frame (id 2, 64 octets) that became available `sent` octets of mData into it, and the
/// `uncut_until` the reassembler gives that express frame.
fn behind(len: u32, sent: u64, cut_align: u64) -> (WireFrame, Ps) {
    let mut r = Reassembler::new(0);
    r.cut_align = cut_align;
    let t0 = 100_000;
    let f = wire(t0, 0x55, SMD_S[0], sched::frame_octets(0, 1, 0, len));
    assert!(matches!(r.mpacket(&f, &HashMap::new()), Pkt::Frame { .. }), "the whole frame is one mPacket");
    let q: HashMap<u32, u64> = [(2, t0 + (8 + sent) * 800)].into_iter().collect();
    let e = wire(f.t_end + GAP + 40_000, 0x55, SMD_E, sched::frame_octets(0, 2, 7, 64));
    let Pkt::Express { tx, .. } = r.mpacket(&e, &q) else { panic!("express") };
    (f, tx.uncut_until)
}

#[test]
fn a_preemptable_frame_with_fewer_than_124_octets_cannot_be_cut() {
    // 99.4.4: at least 60 octets sent and at least 64 left: a frame of 123 octets has no preemption point, one of 124 has (at 60)
    let (f, u) = behind(123, 10, 1);
    assert_eq!(u, f.t_end + GAP, "123 octets: waited for to its end and gap");
    let (_, u) = behind(124, 10, 1);
    assert_eq!(u, 0, "124 octets: a cut after 60 leaves 64");
    // an express frame that became available after the cut position (octet 61) of a 124 octet frame finds no point left
    let (f, u) = behind(124, 61, 1);
    assert_eq!(u, f.t_end + GAP);
    let (_, u) = behind(124, 60, 1);
    assert_eq!(u, 0, "exactly at the first preemption point");
}

#[test]
fn the_reference_cut_granularity_moves_the_last_preemption_point() {
    // a Port that ends fragments on a column of 8 octets cuts a 126 octet frame no earlier than octet 64, leaving 62: no point; one that cuts at any octet cuts at 60
    let (f, u) = behind(126, 10, 8);
    assert_eq!(u, f.t_end + GAP);
    let (_, u) = behind(126, 10, 1);
    assert_eq!(u, 0);
    // 128 octets: octet 64 leaves 64
    let (_, u) = behind(128, 10, 8);
    assert_eq!(u, 0);
    // later availability: octet 70 rounds to 72 and leaves 56 of 128
    let (f, u) = behind(128, 70, 8);
    assert_eq!(u, f.t_end + GAP);
}

#[test]
fn only_a_frame_on_the_line_when_the_express_frame_became_available_counts() {
    // available before the preemptable mPacket began, or after it ended: no uncut wait
    let mut r = Reassembler::new(0);
    let t0 = 100_000;
    let f = wire(t0, 0x55, SMD_S[0], sched::frame_octets(0, 1, 0, 100));
    let _ = r.mpacket(&f, &HashMap::new());
    for avail in [t0 - 1, f.t_end, f.t_end + 5_000] {
        let q: HashMap<u32, u64> = [(2, avail)].into_iter().collect();
        let mut r2 = Reassembler::new(0);
        let _ = r2.mpacket(&f, &HashMap::new());
        let e = wire(f.t_end + GAP + 40_000, 0x55, SMD_E, sched::frame_octets(0, 2, 7, 64));
        let Pkt::Express { tx, .. } = r2.mpacket(&e, &q) else { panic!("express") };
        assert_eq!(tx.uncut_until, 0, "available at {avail}");
    }
    // the first instant of the mPacket counts
    let q: HashMap<u32, u64> = [(2, t0)].into_iter().collect();
    let e = wire(f.t_end + GAP + 40_000, 0x55, SMD_E, sched::frame_octets(0, 2, 7, 64));
    let Pkt::Express { tx, .. } = r.mpacket(&e, &q) else { panic!("express") };
    assert_eq!(tx.uncut_until, f.t_end + GAP);
    // a fragment that is not the end of its frame is not an uncuttable mPacket (it was cut)
    let mut r = Reassembler::new(0);
    let o = sched::frame_octets(0, 1, 0, 300);
    let mut b0 = o[..100].to_vec();
    b0.extend_from_slice(&eth::merge::mcrc(&o[..100]));
    let f0 = wire(t0, 0x55, SMD_S[0], b0);
    assert!(matches!(r.mpacket(&f0, &HashMap::new()), Pkt::Fragment));
    let q: HashMap<u32, u64> = [(2, t0 + 9 * 800)].into_iter().collect();
    let e = wire(f0.t_end + GAP + 40_000, 0x55, SMD_E, sched::frame_octets(0, 2, 7, 64));
    let Pkt::Express { tx, .. } = r.mpacket(&e, &q) else { panic!("express") };
    assert_eq!(tx.uncut_until, 0);
}

fn exp(start: Ps, avail: Ps, uncut: Ps) -> TxFrame {
    TxFrame { prio: 7, express: true, fragments: vec![(start, start + 100_000)], available: avail, line_free: 0, express_busy_until: 0, uncut_until: uncut, cont_free: vec![] }
}

#[test]
fn p4_allows_the_wait_for_an_uncuttable_mpacket_and_no_more() {
    let mut cfg = PreCfg::xgmii(0);
    cfg.preemptable[0] = true;
    let bound = 1_000_000 + cfg.express_delay + cfg.lat;
    let ids = |f: TxFrame| {
        let mut c = PreChecker::new(cfg.clone(), None, 5_000_000);
        c.frame(&f);
        c.log.ids()
    };
    // a cuttable mPacket: the express frame is late after the bound
    assert_eq!(ids(exp(bound + 1, 1_000_000, 0)), vec!["TSN-P4"]);
    assert!(ids(exp(bound, 1_000_000, 0)).is_empty());
    // an uncuttable one that ended later than the bound: the frame may start until the end of its gap plus the latency
    let until = bound + 50_000;
    assert!(ids(exp(until + cfg.lat, 1_000_000, until)).is_empty(), "at the limit");
    assert_eq!(ids(exp(until + cfg.lat + 1, 1_000_000, until)), vec!["TSN-P4"], "one picosecond late");
    // an uncuttable mPacket that ended before the bound does not shorten it
    assert!(ids(exp(bound, 1_000_000, 1_000_000 + 1_000)).is_empty());
}

// ---- TSN-P3 judges the restart of an interrupted frame ----

fn pre_cfg() -> PreCfg {
    let mut cfg = PreCfg::xgmii(0);
    cfg.preemptable[0] = true;
    cfg
}

fn two_fragments(cont_free: Ps, second: Ps) -> TxFrame {
    TxFrame { prio: 0, express: false, fragments: vec![(0, 100_000), (second, second + 100_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![cont_free] }
}

#[test]
fn p3_judges_the_continuation_fragment_from_the_instant_the_line_was_free() {
    let cfg = pre_cfg();
    let ids = |f: TxFrame| {
        let mut c = PreChecker::new(cfg.clone(), None, 5_000_000);
        c.frame(&f);
        c.log.ids()
    };
    let free = 109_600;
    assert!(ids(two_fragments(free, free)).is_empty(), "restarted at once");
    assert!(ids(two_fragments(free, free + cfg.lat)).is_empty(), "at the limit: one selection latency late");
    assert_eq!(ids(two_fragments(free, free + cfg.lat + 1)), vec!["TSN-P3"], "one picosecond more");
    assert_eq!(ids(two_fragments(free, free + 6 * COL)), vec!["TSN-P3"], "six idle columns (the reference fault)");
    // an express packet between the fragments moves the instant the line was free
    assert!(ids(two_fragments(free + 400_000, free + 400_000 + cfg.lat)).is_empty());
    // a frame without the continuation instants (as built by the unit tests of the other rules) is not judged beyond its first fragment
    let mut f = two_fragments(free, free + 1_000_000);
    f.cont_free.clear();
    assert!(ids(f).is_empty());
}

#[test]
fn p3_defers_a_continuation_that_would_start_inside_the_hold_advance() {
    use tsn::gcl::OpKind;
    let op = |kind, ns: u64| GateOp { kind, states: 0xFF, interval: ns * 1000 };
    // 1 us cycle: hold from 400 ns for 200 ns, released at 600 ns; holdAdvance 100 ns
    let l = GateList::new(0, 1_000_000, vec![op(OpKind::SetGateStates, 400), op(OpKind::SetAndHoldMac, 200), op(OpKind::SetAndReleaseMac, 400)]);
    let cfg = pre_cfg();
    let mut c = PreChecker::new(cfg.clone(), Some(&l), 5_000_000);
    // the line is free at 330 ns: within hold advance + latency of the hold at 400 ns: the restart is judged from the release at 600 ns
    let f = TxFrame { prio: 0, express: false, fragments: vec![(0, 100_000), (600_000 + cfg.lat, 700_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![330_000] };
    c.frame(&f);
    assert!(c.log.ids().iter().all(|i| *i != "TSN-P3"), "{:?}", c.log.ids());
    let mut c = PreChecker::new(cfg.clone(), Some(&l), 5_000_000);
    let f = TxFrame { prio: 0, express: false, fragments: vec![(0, 100_000), (600_000 + cfg.lat + 1, 700_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![330_000] };
    c.frame(&f);
    assert!(c.log.ids().contains(&"TSN-P3"));
}

#[test]
fn the_reassembler_keeps_the_instant_the_line_was_free_before_each_continuation() {
    let mut r = Reassembler::new(0);
    let q: HashMap<u32, u64> = [(1, 500)].into_iter().collect();
    let o = sched::frame_octets(0, 1, 0, 300);
    let mut b0 = o[..100].to_vec();
    b0.extend_from_slice(&eth::merge::mcrc(&o[..100]));
    let f0 = wire(20_000, 0x55, SMD_S[0], b0);
    assert!(matches!(r.mpacket(&f0, &q), Pkt::Fragment));
    let f1 = wire(f0.t_end + GAP + 30_000, eth::merge::SMD_C[0], eth::merge::FRAG[0], o[100..].to_vec());
    let Pkt::Frame { tx, .. } = r.mpacket(&f1, &q) else { panic!("frame") };
    assert_eq!(tx.cont_free, vec![f0.t_end + GAP], "free after the first fragment and its gap");
    assert_eq!(tx.fragments.len(), 2);
}

// ---- TSN-P4 is the delay of the express priorities ----

#[test]
fn p4_does_not_judge_a_frame_of_a_preemptable_priority_sent_as_express() {
    let cfg = pre_cfg();
    let mut c = PreChecker::new(cfg.clone(), None, 5_000_000);
    // priority 0 is preemptable: sent as express it is TSN-P1 (the status table), and its wait behind frames of its own queue is not an express delay
    c.frame(&TxFrame { prio: 0, express: true, fragments: vec![(9_000_000, 9_100_000)], available: 1_000_000, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(c.log.ids(), vec!["TSN-P1"]);
    // the same delay of an express priority is TSN-P4
    let mut c = PreChecker::new(cfg, None, 5_000_000);
    c.frame(&TxFrame { prio: 7, express: true, fragments: vec![(9_000_000, 9_100_000)], available: 1_000_000, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(c.log.ids(), vec!["TSN-P4"]);
}
