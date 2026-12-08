// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests added by the round-4 source mutation of `bridge`, `bmca`, `preempt`, `sched` and `monitor` (`docs/ref/tsn/mutation-results/round4-source-mutation.md`): every test here
//! kills mutants that survived the earlier suite. The clause each one defends is named at the test.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::Ps;
use tsn::bmca::*;
use tsn::bridge::*;
use tsn::gcl::{GateList, GateMachine, GateOp, GclCaps, OpKind};
use tsn::port::PortCfg;
use tsn::preempt::*;
use tsn::psfp::*;
use tsn::rules::{BmcaRule, Log, PreRule};
use tsn::sched;

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------
// bridge.rs

/// 802.1Q 8.6.8.2 / Annex L: the gated idle-slope rule applies to every class that has an idleSlope, class 0 included.
#[test]
fn the_whole_port_configuration_check_reaches_class_zero() {
    let mut port = PortCfg::xgmii();
    port.cbs.idle[0] = Some(8_000_000_000); // 80 % of the port rate
    // class 0 is open a quarter of the cycle: 8 Gb/s x 4 = 32 Gb/s over a 10 Gb/s port
    let list = GateList::new(0, 1_000_000, vec![GateOp::set(0x01, 250), GateOp::set(0xFE, 750)]);
    port.gates = GateMachine::enable(0, list);
    let cfg = BridgeCfg { port, num_classes: 8, fqtss: None };
    let r = cfg.check(&GclCaps { list_max: 8, interval_max: 1_000_000, tick: 1 });
    assert!(r.cbs.ids().contains(&"TSN-C6"), "{:?}", r.ids());
}

fn psfp_with(ipv: u8) -> Psfp {
    let mut p = Psfp::default();
    p.filters.push(StreamFilter::new(Some(7), None, 0));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: true, ipv: Some(ipv), interval_ns: 1000, octet_max: None }]));
    p
}

/// 8.6.6 c) .. e): the priority that selects the class is the IPV, all three bits of it (an odd IPV maps to its own class).
#[test]
fn an_odd_ipv_selects_its_own_class() {
    for ipv in [1u8, 3, 5, 7] {
        let mut b = BridgePort::new(psfp_with(ipv), PortCfg::xgmii());
        b.receive(1000, 1, 7, 0, 100, 122, Decision::Pass { ipv: Some(ipv), de: false }, Some(usize::from(ipv)), 0);
        assert!(b.log.ids().is_empty(), "ipv {ipv}: {:?}", b.log.ids());
        // and the neighbour class below is wrong
        let mut b = BridgePort::new(psfp_with(ipv), PortCfg::xgmii());
        b.receive(1000, 1, 7, 0, 100, 122, Decision::Pass { ipv: Some(ipv), de: false }, Some(usize::from(ipv) - 1), 0);
        assert_eq!(b.log.ids(), vec!["TSN-BR1"], "ipv {ipv}");
    }
}

/// The frame is judged against the queue the design used: the highest class (7) is the only member of its class and the egress judge must see the frame there.
#[test]
fn the_egress_judge_sees_a_frame_in_the_queue_the_design_used() {
    let mut b = BridgePort::new(psfp_with(7), PortCfg::xgmii());
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(7), de: false }, Some(7), 2);
    b.transmit(2000, 1, 2, 122);
    let mut v = b.log.ids();
    v.extend(b.egress.logs.ids());
    assert!(v.is_empty(), "{v:?}");
}

/// A design that queued the frame in a class no priority maps to: BR1 is reported and the judge must not panic looking for a priority of that class.
#[test]
fn a_queue_no_priority_maps_to_is_a_br1_report_not_a_crash() {
    let mut cfg = PortCfg::xgmii();
    cfg.prio_to_tc = [0, 0, 1, 1, 2, 2, 3, 3];
    let mut b = BridgePort::new(psfp_with(6), cfg);
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(5), 2);
    assert_eq!(b.log.ids(), vec!["TSN-BR1"]);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------
// bmca.rs (802.1AS-2025 10.3)

fn sid(p1: u8, id: u8) -> SystemId {
    SystemId { priority1: p1, clock_class: 248, clock_accuracy: 0xFE, log_variance: 0x4E5D, priority2: 248, clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, id] }
}

/// 10.3.2 / 8.6.2.1: priority1 255 marks a system that is not grandmaster-capable; 254 is still capable.
#[test]
fn priority1_255_is_the_only_value_that_is_not_grandmaster_capable() {
    assert!(sid(254, 1).gm_capable());
    assert!(!sid(255, 1).gm_capable());
    assert!(sid(0, 1).gm_capable());
    let pv = |s: SystemId| PriorityVector { root: s, steps: 0, src_clock: s.clock_id, src_port: 0, rx_port: 0 };
    // a capable root beats a non-capable one whatever the rest of the vector says
    assert!(better(&pv(sid(254, 9)), &pv(sid(255, 1))));
    assert!(!better(&pv(sid(255, 1)), &pv(sid(254, 9))));
}

/// 10.3.4: the concatenation is compared as one number; the octets are in the order of the vector and the tail beyond the 28 defined octets is zero.
#[test]
fn the_vector_octets_follow_10_3_4() {
    let s = SystemId { priority1: 1, clock_class: 2, clock_accuracy: 3, log_variance: 0x0405, priority2: 6, clock_id: [7, 8, 9, 10, 11, 12, 13, 14] };
    assert_eq!(s.octets(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    let v = PriorityVector { root: s, steps: 0x1516, src_clock: [17, 18, 19, 20, 21, 22, 23, 24], src_port: 0x191A, rx_port: 0x1B1C };
    let o = v.octets();
    assert_eq!(o[..28], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0x15, 0x16, 17, 18, 19, 20, 21, 22, 23, 24, 0x19, 0x1A, 0x1B, 0x1C]);
    assert_eq!(o[28..], [0; 6], "nothing beyond the four components");
}

/// 10.3.5: the messagePriorityVector replaces the portPriorityVector if it is better, or if it is from the same timeTransmitter PTP Instance and Port as the current one.
#[test]
fn supersedes_follows_10_3_5() {
    let a = sid(246, 0xAA);
    let b = sid(248, 0xBB);
    let v = |root: SystemId, clock: u8, port: u16| PriorityVector { root, steps: 1, src_clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, clock], src_port: port, rx_port: 1 };
    let port = v(b, 0x11, 3);
    // better: replaces, from anyone
    assert!(supersedes(&v(a, 0x22, 9), &port));
    // not better, other clock: no
    assert!(!supersedes(&v(sid(250, 0xCC), 0x22, 9), &port));
    // not better, same clock and same port: yes (the same time transmitter)
    assert!(supersedes(&v(sid(250, 0xCC), 0x11, 3), &port));
    // not better, same clock, other port: no; other clock, same port: no
    assert!(!supersedes(&v(sid(250, 0xCC), 0x11, 4), &port));
    assert!(!supersedes(&v(sid(250, 0xCC), 0x12, 3), &port));
}

/// 10.3.5: systemPriorityVector = {SS : 0 : {CS : 0} : 0}.
#[test]
fn the_system_priority_vector_is_ss_zero_cs_zero_zero() {
    let s = sid(246, 0xAA);
    let v = system_vector(s);
    assert_eq!((v.root, v.steps, v.src_clock, v.src_port, v.rx_port), (s, 0, s.clock_id, 0, 0));
}

/// 10.3.5: the gmPathPriorityVector of a port carries that port's number (1 based) as the receiving port number; the Passive decision compares the port's own
/// timeTransmitterPriorityVector (the instance's clock, the port's number twice) with what the port received.
#[test]
fn the_port_numbers_of_the_vectors_are_one_based() {
    let me = sid(248, 0xAA);
    let peer = sid(246, 0xBB);
    let rv = |port: u16| PriorityVector { root: peer, steps: 0, src_clock: peer.clock_id, src_port: port, rx_port: 0 };
    let ports = [PortIn { operational: true, as_capable: true, received: None }, PortIn { operational: true, as_capable: true, received: Some(rv(5)) }];
    let (gm, root, st) = decide(me, &ports);
    assert!(!root);
    assert_eq!((gm.rx_port, gm.steps), (2, 1), "received on the second port");
    assert_eq!(st, vec![PortState::TimeTransmitter, PortState::TimeReceiver]);
    let ports = [PortIn { operational: true, as_capable: true, received: Some(rv(5)) }, PortIn { operational: true, as_capable: true, received: None }];
    let (gm, _, _) = decide(me, &ports);
    assert_eq!(gm.rx_port, 1, "received on the first port");

    // Passive: own root, a port that receives its own Announce back (same clock, same port number, same rx port): not better than what was received -> Passive
    let own = |port: u16, rx: u16| PriorityVector { root: me, steps: 0, src_clock: me.clock_id, src_port: port, rx_port: rx };
    let one = |recv: PriorityVector| decide(me, &[PortIn { operational: true, as_capable: true, received: Some(recv) }]).2;
    assert_eq!(one(own(1, 1)), vec![PortState::Passive], "an identical vector: the timeTransmitter vector is not better");
    // the received vector is worse in the source port number: ours is better, the port transmits
    assert_eq!(one(own(2, 1)), vec![PortState::TimeTransmitter]);
    // better in the source port number: Passive
    assert_eq!(one(own(0, 1)), vec![PortState::Passive]);
    // the receiving port number is the last component: only it differs
    assert_eq!(one(own(1, 2)), vec![PortState::TimeTransmitter]);
    assert_eq!(one(own(1, 0)), vec![PortState::Passive]);
}

/// The reports of the BMCA rules carry no time (they are judged on decisions, not on a pin) and name the port 1-based.
#[test]
fn bmca_reports_carry_time_zero_and_one_based_port_numbers() {
    let me = sid(246, 0xAA);
    let peer = sid(248, 0xBB);
    let rv = PriorityVector { root: peer, steps: 0, src_clock: peer.clock_id, src_port: 1, rx_port: 1 };
    let ports = [PortIn { operational: true, as_capable: true, received: Some(rv) }, PortIn { operational: true, as_capable: true, received: Some(rv) }];
    let (gm, _, st) = decide(me, &ports);
    // wrong root and wrong steps
    let mut l: Log<BmcaRule> = Log::default();
    let wrong = PriorityVector { root: peer, steps: 3, ..gm };
    check_decision(me, &ports, &wrong, &st, &mut l);
    assert_eq!(l.ids(), vec!["TSN-B3"]);
    assert!(l.v.iter().all(|v| v.t == 0));
    assert!(l.v[0].msg.contains("at 3 steps") && l.v[0].msg.contains("at 0"), "{}", l.v[0].msg);
    // a wrong state of the second port: the message names port 2
    let mut l: Log<BmcaRule> = Log::default();
    check_decision(me, &ports, &gm, &[PortState::TimeTransmitter, PortState::TimeReceiver], &mut l);
    assert_eq!(l.ids(), vec!["TSN-B4"]);
    assert_eq!(l.v.len(), 1);
    assert_eq!(l.v[0].t, 0);
    assert!(l.v[0].msg.starts_with("port 2 is TimeReceiver"), "{}", l.v[0].msg);
    // Announce fields
    let mut l: Log<BmcaRule> = Log::default();
    check_announce(me, &ports, 1, &wrong, &mut l);
    assert_eq!(l.ids(), vec!["TSN-B2"]);
    assert_eq!(l.v[0].t, 0);
    assert!(l.v[0].msg.starts_with("port 2 announces"), "{}", l.v[0].msg);
    // timeout
    let mut l: Log<BmcaRule> = Log::default();
    assert_eq!(check_announce_timeout(1, &mut l), None);
    assert_eq!(l.v[0].t, 0);
    assert_eq!(check_announce_timeout(2, &mut l), Some(2));
    assert_eq!(check_announce_timeout(255, &mut l), Some(255));
    // vector order
    let mut l: Log<BmcaRule> = Log::default();
    check_order(&[(PriorityVector { rx_port: 1, ..rv.gm_path() }, system_vector(me))], &|_, _| true, &mut l);
    assert_eq!(l.v.len(), 1);
    assert_eq!(l.v[0].t, 0);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------
// preempt.rs (802.1Q 6.7.2, 8.6.8.4 Table 8-7)

#[test]
fn express_delay_is_80_octets_plus_the_additional_fragment_size() {
    // 99.3.5 as used here: (80 + 64 addFragSize) octets of 800 ps
    assert_eq!(PreCfg::xgmii(0).express_delay, 80 * 800);
    assert_eq!(PreCfg::xgmii(1).express_delay, 144 * 800);
    assert_eq!(PreCfg::xgmii(3).express_delay, 272 * 800);
}

fn op(kind: OpKind, interval: Ps) -> GateOp {
    GateOp { kind, states: 0xFF, interval }
}

#[test]
fn hold_windows_of_a_one_picosecond_cycle_and_of_a_zero_cycle() {
    // a cycle of 1 ps: still a cycle (the loop runs three times for `until` = 3); the hold operation opens a window that never closes
    let l = GateList::new(0, 1, vec![op(OpKind::SetAndHoldMac, 1)]);
    assert_eq!(hold_windows(&l, 3), vec![(0, Ps::MAX)]);
    // a cycle of 0 never advances: no windows (and no endless loop)
    let l = GateList::new(0, 0, vec![op(OpKind::SetAndHoldMac, 1)]);
    assert_eq!(hold_windows(&l, 3), vec![]);
}

#[test]
fn an_operation_that_starts_exactly_at_the_end_of_the_cycle_is_not_executed() {
    // cycle 1000 ps, the hold operation would start at offset 1000: it is cut off by the cycle time (8.6.9.2: the list is executed only for OperCycleTime)
    let l = GateList::new(0, 1000, vec![op(OpKind::SetGateStates, 1000), op(OpKind::SetAndHoldMac, 500)]);
    assert_eq!(hold_windows(&l, 5000), vec![]);
    // one picosecond earlier it is executed
    let l = GateList::new(0, 1000, vec![op(OpKind::SetGateStates, 999), op(OpKind::SetAndHoldMac, 500)]);
    assert_eq!(hold_windows(&l, 1000), vec![(999, Ps::MAX)]);
}

#[test]
fn a_frame_without_fragments_is_reported_at_time_zero_and_priority_seven_is_its_own_entry() {
    let mut cfg = PreCfg::xgmii(0);
    cfg.preemptable[7] = true;
    let mut c = PreChecker::new(cfg, None, 0);
    // priority 7 is preemptable and sent as express: P1, reported at 0 because the frame has no fragment time
    c.frame(&TxFrame { prio: 7, express: true, fragments: vec![], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(c.log.ids(), vec!["TSN-P1"]);
    assert_eq!(c.log.v[0].t, 0);
    // priority 7 preemptable and sent preemptable: nothing (priority 6, with the same bits above bit 0, is express)
    let mut cfg = PreCfg::xgmii(0);
    cfg.preemptable[7] = true;
    let mut c = PreChecker::new(cfg, None, 0);
    c.frame(&TxFrame { prio: 7, express: false, fragments: vec![(0, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert!(c.log.ids().is_empty(), "{:?}", c.log.ids());
    let mut c = PreChecker::new(c.cfg, None, 0);
    c.frame(&TxFrame { prio: 6, express: false, fragments: vec![(0, 90_000)], available: 0, line_free: 0, express_busy_until: 0, uncut_until: 0, cont_free: vec![] });
    assert_eq!(c.log.ids(), vec![PreRule::StatusTable.id()]);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------
// sched.rs: the scenario loader and the frame builder, pinned to their documented values

#[test]
fn the_column_the_origin_and_the_seed_shift_are_the_documented_numbers() {
    assert_eq!(sched::COL_PS, 6400);
    assert_eq!(sched::ORIGIN_COLS, 200);
    let want = [0u64, 5, 10, 15, 20, 25, 30, 0, 5, 10, 15, 20, 25, 30, 0];
    for (seed, w) in want.iter().enumerate() {
        assert_eq!(sched::shift_cols(seed), *w, "seed {seed}");
    }
}

#[test]
fn the_gcl_scenario_is_read_as_written() {
    let s = sched::load("gcl");
    assert_eq!(s.cycle_ns, 640);
    assert_eq!(s.ops, vec![(0x80, 192), (0x7F, 448)], "hexadecimal operands");
    assert_eq!(s.kinds, vec![0, 0]);
    assert_eq!(s.sdu[3], 100);
    assert_eq!(s.cool, 300);
    assert_eq!(s.preempt.len(), 8);
    // enq COL PRIO LEN without a handle has handle 0
    assert!(s.enq.iter().all(|e| e.handle == 0));
    assert_eq!((s.enq[0].col, s.enq[0].prio, s.enq[0].len), (0, 7, 100));
    // a scenario without a cool directive has 100 columns of cooldown only when it never says so: build one
}

#[test]
fn the_psfp_scenario_enq_lines_carry_the_stream_handle() {
    let s = sched::load("psfp");
    assert!(s.enq.iter().any(|e| e.handle != 0));
    // handles are small stream numbers: a wrong column index would read the priority or a length
    assert!(s.enq.iter().all(|e| e.handle < 16), "{:?}", s.enq.iter().map(|e| e.handle).collect::<Vec<_>>());
    // sop operands: sgate 0 = open IPV 6 for 320 ns, then closed 320 ns
    let g = &s.sgates[0];
    assert_eq!((g.cycle_ns, g.flags), (640, 0));
    assert_eq!((g.ops[0].open, g.ops[0].ipv, g.ops[0].interval_ns, g.ops[0].octet_max), (true, 6, 320, -1));
    assert_eq!((g.ops[1].open, g.ops[1].ipv), (false, -1));
    assert_eq!(s.sgates[1].ops[0].octet_max, 200);
    assert_eq!(s.sgates[3].flags, 1);
}

/// The loader's default cooldown (100 columns) applies only to a scenario without a `cool` line. Every scenario of both files states its cooldown, so the default is never
/// used by a run; this test is the proof (the mutation of the default 100 is equivalent for as long as it passes).
#[test]
fn every_scenario_of_the_files_states_its_cooldown() {
    for f in ["sched.txt", "sched_seeds.txt"] {
        let text = std::fs::read_to_string(format!("{}/../../tools/tsn/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut headers = 0;
        let mut cools = 0;
        for l in text.lines() {
            let l = l.split('#').next().unwrap().trim();
            if l.starts_with('[') {
                headers += 1;
            } else if l.starts_with("cool ") {
                cools += 1;
            }
        }
        assert!(headers > 0 && headers == cools, "{f}: {headers} scenarios, {cools} cool lines");
    }
}

fn flags_scenario(sf: u32, sg: u32, m: u32) -> sched::Scenario {
    let mut s = sched::Scenario::default();
    s.sfilters.push(sched::SFilter { handle: 3, prio: -1, max_sdu: 100, gate: 0, meter: 0, flags: sf });
    s.sgates.push(sched::SGate { cycle_ns: 640, flags: sg, ops: vec![sched::SOp { open: true, ipv: -1, interval_ns: 640, octet_max: -1 }] });
    s.meters.push(sched::Meter { cir: 1_000_000, cbs: 100, eir: 1_000_000, ebs: 100, flags: m });
    s
}

#[test]
fn the_flag_bits_of_the_psfp_configuration_map_to_their_fields() {
    for sf in 0..2u32 {
        let p = flags_scenario(sf, 0, 0).psfp(0);
        assert_eq!(p.filters[0].block_oversize_enable, sf == 1, "sfilter flags {sf}");
        assert_eq!(p.filters[0].max_sdu, 100);
        assert_eq!(p.filters[0].meter, Some(0));
    }
    for sg in 0..4u32 {
        let p = flags_scenario(0, sg, 0).psfp(0);
        assert_eq!(p.gates[0].closed_due_invalid_rx_enable, sg & 1 == 1, "sgate flags {sg}");
        assert_eq!(p.gates[0].closed_due_octets_enable, sg & 2 == 2, "sgate flags {sg}");
        assert_eq!(p.gates[0].cycle, 640_000);
    }
    for m in 0..8u32 {
        let p = flags_scenario(0, 0, m).psfp(0);
        assert_eq!(p.meters[0].coupling, m & 1 == 1, "meter flags {m}");
        assert_eq!(p.meters[0].drop_on_yellow, m & 2 == 2, "meter flags {m}");
        assert_eq!(p.meters[0].mark_all_red_enable, m & 4 == 4, "meter flags {m}");
    }
    // a negative handle / priority / meter is a wildcard / none
    let mut s = flags_scenario(0, 0, 0);
    s.sfilters[0].handle = -1;
    s.sfilters[0].meter = -1;
    let p = s.psfp(0);
    assert_eq!((p.filters[0].stream_handle, p.filters[0].priority, p.filters[0].meter), (None, None, None));
}

#[test]
fn the_port_configuration_of_a_scenario_is_the_10g_port_with_a_two_column_latency() {
    let s = sched::load("cbs");
    let c = s.port_cfg(0);
    assert_eq!(c.lat, 2 * 6400);
    assert_eq!(c.cbs.rate_bps, 10_000_000_000);
    assert_eq!(c.cbs.max_frame_bits, [0; 8]);
    assert_eq!(c.cbs.max_interf_bits, [0; 8]);
    assert_eq!(c.cbs.delta_pct, [0, 0, 0, 0, 0, 0, 0, 75]);
    assert_eq!(c.cbs.lock, [false; 8]);
    assert_eq!(c.cbs.send_slope, [None; 8]);
    assert_eq!(c.cbs.idle, s.cbs);
    // no gate list: the machine is disabled (no operational list); a one picosecond-free cycle of 1 ns is a list
    assert!(c.gates.oper_list_at(Ps::MAX / 2).is_none());
    let one = sched::Scenario { cycle_ns: 1, ops: vec![(0xFF, 1)], kinds: vec![0], ..Default::default() };
    let l = one.port_cfg(0).gates.oper_list_at(Ps::MAX / 2).cloned().expect("a one nanosecond cycle is a list");
    assert_eq!(l.cycle, 1000);
    // the base is the shifted origin
    let g = sched::load("gcl");
    for seed in [0usize, 3, 6] {
        let l = g.port_cfg(seed).gates.oper_list_at(Ps::MAX / 2).cloned().unwrap();
        assert_eq!(l.base, (200 + sched::shift_cols(seed)) * 6400);
        assert_eq!(l.cycle, 640_000);
        // enable(0, list) and enable(1, list) differ only when the base is before time 1; every scenario base is at least the origin (column 200), so they are equal (equivalent mutant)
        assert!(l.base > 1);
        assert_eq!(g.port_cfg(seed).gates.config_change_errors, 0);
    }
}

#[test]
fn operation_kinds_become_hold_and_release_and_a_reconfiguration_list_has_plain_operations() {
    let p = sched::load("pre");
    let l = p.port_cfg(0).gates.oper_list_at(Ps::MAX / 2).cloned().unwrap();
    let kinds: Vec<OpKind> = l.ops.iter().map(|o| o.kind).collect();
    assert_eq!(kinds, vec![OpKind::SetGateStates, OpKind::SetAndHoldMac, OpKind::SetAndReleaseMac, OpKind::SetAndHoldMac, OpKind::SetAndReleaseMac]);
    assert_eq!(l.cycle, 1_280_000);
    // the last re-configuration of reconf takes effect: its list is plain SetGateStates, its cycle 1280 ns, its base the absolute base plus the seed shift
    let r = sched::load("reconf");
    for seed in [0usize, 3, 6] {
        let l = r.port_cfg(seed).gates.oper_list_at(Ps::MAX / 2).cloned().unwrap();
        assert!(l.ops.iter().all(|o| o.kind == OpKind::SetGateStates));
        assert_eq!(l.cycle, 1_280_000);
        assert_eq!(l.base, 20_000_000 + sched::shift_cols(seed) * 6400, "seed {seed}: base 20000 ns + the shift");
        assert_eq!(l.ops.iter().map(|o| o.interval).collect::<Vec<_>>(), vec![256_000, 1_024_000]);
    }
}

#[test]
fn frames_are_numbered_from_one_and_shifted_by_the_seed() {
    let s = sched::load("gcl");
    let f = s.frames(0);
    assert_eq!(f[0], (1, 200, 7, 100));
    assert_eq!(f[1].0, 2);
    assert_eq!(s.frames(3)[0].1, 200 + 15);
}

#[test]
fn the_frame_builder_and_the_identification_agree_on_the_layout() {
    let o = sched::frame_octets(1, 300, 5, 100);
    assert_eq!(o.len(), 100);
    assert_eq!(o[..6], [2, 0, 0, 0, 0, 0x0B]);
    assert_eq!(o[6..12], [2, 0, 0, 0, 0, 0x0A]);
    assert_eq!(o[12..14], [0x81, 0x00]);
    // TCI: PCP 5, DEI 0, VID 1 + 300 % 100 = 1
    assert_eq!(u16::from_be_bytes([o[14], o[15]]), (5 << 13) | 1);
    assert_eq!(o[16..18], [0x88, 0xB5]);
    // payload: id high, id low, priority, then (id x 31 + j x 7 + seed x 13) mod 256
    assert_eq!((o[18], o[19], o[20]), (1, 44, 5));
    for j in 3..78usize {
        assert_eq!(o[18 + j], (300 * 31 + j * 7 + 13) as u8, "payload octet {j}");
    }
    // the VID follows the id modulo 100
    for (id, vid) in [(1u32, 2u16), (99, 100), (100, 1), (101, 2)] {
        let o = sched::frame_octets(0, id, 0, 64);
        assert_eq!(u16::from_be_bytes([o[14], o[15]]) & 0x0FFF, vid, "id {id}");
    }
    let o = sched::frame_octets(0, 300, 6, 100);
    assert_eq!(sched::identify(&o), Some((300, 6, 100)));
    assert_eq!(sched::payload_prio(&o), Some(6));
    // 64 octets is the shortest identified frame; 63 is not a frame
    assert!(sched::identify(&o[..64]).is_some());
    assert!(sched::identify(&o[..63]).is_none());
    // not a VLAN frame
    let mut bad = o.clone();
    bad[12] = 0x08;
    assert!(sched::identify(&bad).is_none());
    let mut bad = o.clone();
    bad[13] = 0x01;
    assert!(sched::identify(&bad).is_none());
    // the priority octet is the third payload octet (index 20), not a neighbour
    let mut p = o.clone();
    p[19] = 0x11;
    p[20] = 0x22;
    p[21] = 0x33;
    assert_eq!(sched::payload_prio(&p), Some(0x22));
    assert_eq!(sched::payload_prio(&p[..20]), None);
    assert_eq!(sched::payload_prio(&p[..21]), Some(0x22));
}
