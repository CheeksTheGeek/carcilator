// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenario files (`tools/tsn/sched.txt`, `tools/tsn/sched_seeds.txt`) and their loader, the Bridge Port's wire-level judgement of the IPV rules, and the observed-comparison variants
//! of the best timeTransmitter clock algorithm that the end-to-end monitors use.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use tsn::bmca::*;
use tsn::bridge::BridgePort;
use tsn::port::PortCfg;
use tsn::psfp::{Decision, Psfp, SgOp, StreamFilter, StreamGate};
use tsn::rules::BmcaRule;
use tsn::sched::{self, NSEEDS};

const BASES: [&str; 8] = ["gcl", "prio", "cbs", "cbsgate", "psfp", "talker", "pre", "reconf"];

#[test]
fn every_base_scenario_has_a_variant_for_every_seed() {
    for (n, name) in BASES.iter().enumerate() {
        let base = sched::load_index(n);
        assert_eq!(base.name, *name);
        assert!(!base.enq.is_empty(), "{name} has frames");
        for seed in 1..=NSEEDS {
            let v = sched::load_index_seed(n, seed);
            assert_eq!(v.name, format!("{name}@{seed}"), "seed {seed} of {name}");
            let cols: Vec<u64> = v.enq.iter().map(|e| e.col).collect();
            assert!(cols.windows(2).all(|w| w[0] < w[1]), "{name}@{seed}: one frame per column, in order: {cols:?}");
            assert!(v.enq.iter().all(|e| (64..=1522).contains(&e.len)), "{name}@{seed}: frame lengths");
            // the configurations build
            let _ = v.port_cfg(seed);
            let _ = v.psfp(seed);
        }
    }
}

#[test]
fn seeds_vary_the_schedule_the_shaper_the_streams_and_the_traffic() {
    let distinct = |f: &dyn Fn(&sched::Scenario) -> String, n: usize| -> usize {
        let mut v: Vec<String> = (1..=NSEEDS).map(|s| f(&sched::load_index_seed(n, s))).collect();
        v.sort();
        v.dedup();
        v.len()
    };
    assert!(distinct(&|s| format!("{} {:?}", s.cycle_ns, s.ops), 0) >= 4, "gate schedules of gcl");
    assert!(distinct(&|s| format!("{:?}", s.cbs), 2) >= 4, "shaper rates of cbs");
    assert!(distinct(&|s| format!("{:?} {:?}", s.cbs, s.ops), 3) >= 4, "shaper rate and window of cbsgate");
    assert!(distinct(&|s| format!("{:?} {:?} {:?}", s.sfilters, s.sgates, s.meters), 4) >= 8, "stream filters, gates and meters of psfp");
    assert!(distinct(&|s| format!("{:?}", s.streams), 5) >= 4, "Talker streams");
    assert!(distinct(&|s| format!("{} {:?}", s.cycle_ns, s.ops), 6) >= 3, "hold / release windows of pre");
    assert!(distinct(&|s| format!("{:?}", s.cfgs), 7) >= 6, "re-configurations of reconf");
    for n in 0..BASES.len() {
        assert!(distinct(&|s| format!("{:?}", s.enq), n) >= 15, "the traffic of {}", BASES[n]);
    }
}

#[test]
fn the_psfp_scenario_builds_the_reference_configuration() {
    let s = sched::load("psfp");
    let p = s.psfp(0);
    assert_eq!(p.filters.len(), 6);
    assert_eq!(p.gates.len(), 4);
    assert_eq!(p.meters.len(), 2);
    assert!(p.gates[3].closed_due_invalid_rx_enable);
    assert_eq!(p.filters[0].max_sdu, 100);
    // a seed shifts the stream gates with the schedule
    assert_eq!(s.psfp(1).gates[0].base, p.gates[0].base + sched::shift_cols(1) * sched::COL_PS);
}

#[test]
fn the_preemption_scenario_has_hold_and_release_operations() {
    let s = sched::load("pre");
    assert_eq!(s.kinds, vec![0, 1, 2, 1, 2]);
    assert!(s.preempt[0] && s.preempt[1] && !s.preempt[7]);
    let list = s.port_cfg(0).gates.oper_list_at(u64::MAX / 2).cloned().unwrap();
    assert!(tsn::preempt::hold_windows(&list, 3_000_000_000).len() >= 4);
}

#[test]
fn the_reconfiguration_scenario_counts_one_config_change_error() {
    let s = sched::load("reconf");
    let cfg = s.port_cfg(0);
    assert_eq!(cfg.gates.config_change_errors, 1, "the second list has an AdminBaseTime in the past");
    let cfg3 = sched::load_index_seed(7, 3).port_cfg(3);
    assert_eq!(cfg3.gates.config_change_errors, 1);
}

fn psfp_with_ipv() -> Psfp {
    let mut p = Psfp::default();
    p.filters.push(StreamFilter::new(Some(7), None, 0));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: true, ipv: Some(6), interval_ns: 1000, octet_max: None }]));
    p
}

fn transmit_ids(prio: u8, wire_prio: u8, queue: usize) -> Vec<&'static str> {
    let mut b = BridgePort::new(psfp_with_ipv(), PortCfg::xgmii());
    b.receive(1000, 1, 7, prio, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(queue), prio);
    b.transmit(2000, 1, wire_prio, 122);
    let mut v = b.log.ids();
    v.extend(b.egress.logs.ids());
    v.sort_unstable();
    v
}

#[test]
fn an_ipv_frame_is_judged_on_the_wire_priority_and_the_queue_it_was_put_in() {
    // the frame keeps its priority 2, is queued in class 6 (the IPV) and transmitted from class 6: nothing is wrong, the Traffic Class Table is not applied to the wire priority
    assert!(transmit_ids(2, 2, 6).is_empty());
    // transmitted with the IPV as its priority: TSN-BR2 only (not TSN-S4)
    assert_eq!(transmit_ids(2, 6, 6), vec!["TSN-BR2"]);
    // queued by its priority although the IPV says class 6: TSN-BR1 only, and the frame is judged against the queue the design used
    assert_eq!(transmit_ids(2, 2, 2), vec!["TSN-BR1"]);
    // a frame without an IPV keeps the class of its wire priority: transmitted with another priority is TSN-S4
    let mut b = BridgePort::new(Psfp::default(), PortCfg::xgmii());
    b.receive(1000, 1, 9, 5, 100, 122, Decision::Pass { ipv: None, de: false }, Some(5), 5);
    b.transmit(2000, 1, 4, 122);
    assert_eq!(b.egress.logs.ids(), vec!["TSN-S4"]);
}

fn sid(p1: u8, id: u8) -> SystemId {
    SystemId { priority1: p1, clock_class: 248, clock_accuracy: 0xFE, log_variance: 0x4E5D, priority2: 248, clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, id] }
}

#[test]
fn decisions_follow_the_comparison_the_design_took() {
    let me = sid(246, 0xAA);
    let peer = sid(248, 0xBB);
    let rv = PriorityVector { root: peer, steps: 0, src_clock: peer.clock_id, src_port: 1, rx_port: 1 };
    let ports = [PortIn { operational: true, as_capable: true, received: Some(rv) }];
    // the algorithm: own is better, the port is a time transmitter
    let (gm, root, st) = decide(me, &ports);
    assert!(root && gm.root == me && st == vec![PortState::TimeTransmitter]);
    // a design that took the received vector as better (a different comparison): it is the time receiver, and judged against its own comparison the decision is right
    let took = |a: &PriorityVector, b: &PriorityVector| if a.root == peer && b.root == me { true } else if a.root == me && b.root == peer { false } else { better(a, b) };
    let (gm2, root2, st2) = decide_with(me, &ports, &took);
    assert!(!root2 && gm2.root == peer && gm2.steps == 1 && st2 == vec![PortState::TimeReceiver]);
    let mut l = tsn::rules::Log::default();
    check_decision_with(me, &ports, &took, &gm2, &st2, &mut l);
    assert!(l.is_empty(), "B3 / B4 are judged on the comparison the design took");
    // and TSN-B1 is the rule that judges that comparison
    let mut l = tsn::rules::Log::default();
    check_order(&[(PriorityVector { rx_port: 1, ..rv.gm_path() }, system_vector(me))], &|_, _| true, &mut l);
    assert_eq!(l.ids(), vec!["TSN-B1"]);
    // the Announce of a design that took the received vector announces that vector: stepsRemoved 1 is not a B2 violation for a port of a time receiver system with another port
    let mut l = tsn::rules::Log::default();
    check_announce_with(me, &ports, &took, 0, &gm2, &mut l);
    assert!(l.is_empty());
    let _ = BmcaRule::ALL;
}

#[test]
fn restarting_the_intervals_after_a_pause_keeps_the_rate_rules_for_the_series_of_one_role() {
    use tsn::gptp::*;
    let mut cfg = GptpCfg::new([2, 0, 0, 0, 0, 0xAA]);
    cfg.sends_sync = true;
    cfg.log_sync = -10;
    let mut c = GptpChecker::new(cfg);
    let mac = [2, 0, 0, 0, 0, 0xAA];
    let src = eth::ptp::PortId { clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, 0xAA], port: 1 };
    let nom = interval_ps(-10);
    // five on-time Syncs, a pause of ten intervals (the port was a time receiver), five more: without the restart the pause breaks the rate rule
    let mut t = 1_000_000_000;
    let mut seq = 0u16;
    let send = |c: &mut GptpChecker, t: u64, seq: &mut u16| {
        c.tx(t, &frame_of(&sync(src, *seq, 0, -10), mac));
        c.tx(t + 100, &frame_of(&follow_up(src, *seq, 0, -10, eth::ptp::Timestamp { sec: 0, ns: 0 }, 0), mac));
        *seq += 1;
    };
    for _ in 0..5 {
        send(&mut c, t, &mut seq);
        t += nom;
    }
    t += 10 * nom;
    c.restart_intervals();
    for _ in 0..5 {
        send(&mut c, t, &mut seq);
        t += nom;
    }
    c.finish(t);
    assert!(c.log.ids().is_empty(), "{:?}", c.log.ids());
}
