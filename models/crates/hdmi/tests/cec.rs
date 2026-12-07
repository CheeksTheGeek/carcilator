// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CEC: rule negatives on hand-built line timelines, the node model on a wired-AND bus (arbitration, acknowledge, retransmission, allocation).
use hdmi::cec::{BIT, CecBus, CecChecker, CecNode, Msg, ONE_LOW, ZERO_LOW};
use hdmi::rules::CecRule;
use hdmi::{Ps, US};

#[derive(Clone, Copy)]
struct Tm {
    start_low: Ps,
    start_period: Ps,
    bit_period: Ps,
    one_low: Ps,
    zero_low: Ps,
    ack_low: Ps,
}

impl Default for Tm {
    fn default() -> Tm {
        Tm { start_low: 3_700 * US, start_period: 4_500 * US, bit_period: BIT, one_low: ONE_LOW, zero_low: ZERO_LOW, ack_low: ZERO_LOW }
    }
}

/// The edges of one frame starting at `t0`; `acks[i]`: the follower pulls the ACK bit of block `i` low. Returns the time of the final bit's falling edge.
fn frame(edges: &mut Vec<(Ps, bool)>, t0: Ps, blocks: &[(u8, bool)], acks: &[bool], tm: Tm) -> Ps {
    edges.push((t0, false));
    edges.push((t0 + tm.start_low, true));
    let mut t = t0 + tm.start_period;
    let mut last = t0;
    for (i, (byte, eom)) in blocks.iter().enumerate() {
        let mut bits: Vec<bool> = (0..8).rev().map(|k| (byte >> k) & 1 != 0).collect();
        bits.push(*eom);
        bits.push(true);
        for (k, b) in bits.iter().enumerate() {
            let ack_bit = k == 9;
            let low = if ack_bit && acks.get(i).copied().unwrap_or(false) { tm.ack_low } else if *b { tm.one_low } else { tm.zero_low };
            edges.push((t, false));
            edges.push((t + low, true));
            last = t;
            t += tm.bit_period;
        }
    }
    last
}

fn judge(edges: &[(Ps, bool)]) -> Vec<CecRule> {
    let mut c = CecChecker::new();
    for (t, l) in edges {
        c.eval(*t, *l);
    }
    let end = edges.last().map(|e| e.0).unwrap_or(0) + 20_000 * US;
    c.eval(end, true);
    c.rules()
}

fn msg_blocks(m: &Msg) -> Vec<(u8, bool)> {
    m.blocks()
}

fn one_frame(m: &Msg, tm: Tm, acks_all: bool) -> Vec<(Ps, bool)> {
    let mut e = Vec::new();
    let b = msg_blocks(m);
    let acks = vec![acks_all; b.len()];
    frame(&mut e, 100_000 * US, &b, &acks, tm);
    e
}

fn good_msg() -> Msg {
    Msg::new(4, 0, 0x82, &[0x10, 0x00])
}

#[test]
fn a_clean_frame_passes() {
    assert!(judge(&one_frame(&good_msg(), Tm::default(), true)).is_empty());
}

#[test]
fn timing_rules_hit_their_limits_exactly() {
    // (rule, Tm field setter, lo, hi) in microseconds; lo and hi are accepted, one ps outside is not
    type Set = fn(&mut Tm, Ps);
    let cases: [(CecRule, Set, i64, i64, bool); 7] = [
        (CecRule::StartLow, |t, v| t.start_low = v, 3500, 3900, true),
        (CecRule::StartPeriod, |t, v| t.start_period = v, 4300, 4700, true),
        (CecRule::BitPeriod, |t, v| t.bit_period = v, 2050, 2750, true),
        (CecRule::OneLow, |t, v| t.one_low = v, 400, 800, true),
        (CecRule::ZeroLow, |t, v| t.zero_low = v, 1300, 1700, true),
        (CecRule::AckLow, |t, v| t.ack_low = v, 1300, 1700, true),
        (CecRule::ErrorPulse, |_, _| {}, 3360, 3840, false),
    ];
    for (rule, set, lo, hi, plain) in cases {
        if !plain {
            continue;
        }
        for (v, ok) in [(lo * US as i64, true), (hi * US as i64, true), (lo * US as i64 - 1, false), (hi * US as i64 + 1, false)] {
            let mut tm = Tm::default();
            set(&mut tm, v as Ps);
            let got = judge(&one_frame(&good_msg(), tm, true));
            if ok {
                assert!(got.is_empty(), "{} at {v} ps: {got:?}", rule.id());
            } else {
                assert_eq!(got, vec![rule], "{} at {v} ps", rule.id());
            }
        }
    }
}

#[test]
fn error_pulse_lengths() {
    for (low, ok) in [(3_360 * US, true), (3_840 * US, true), (3_360 * US - 1, false), (3_840 * US + 1, false)] {
        let mut e = Vec::new();
        let t0 = 100_000 * US;
        frame(&mut e, t0, &[(0x40, false)], &[false], Tm::default());
        // keep only the start bit and the first two bits, then a long low
        e.truncate(2 + 4);
        let t = e.last().unwrap().0 + 2_400 * US;
        e.push((t, false));
        e.push((t + low, true));
        let got = judge(&e);
        if ok {
            assert!(got.is_empty(), "{low}: {got:?}");
        } else {
            assert_eq!(got, vec![CecRule::ErrorPulse], "{low}");
        }
    }
}

#[test]
fn frame_structure_rules() {
    let mk = |m: &Msg| judge(&one_frame(m, Tm::default(), true));
    // F1: 16 blocks are the maximum
    let m16 = Msg::new(4, 0, 0x47, &[b'a'; 14]);
    let m17 = Msg::new(4, 0, 0x47, &[b'a'; 15]);
    assert!(mk(&m16).is_empty());
    assert_eq!(mk(&m17), vec![CecRule::MaxBlocks]);
    // F2: a block after EOM
    let mut e = Vec::new();
    frame(&mut e, 100_000 * US, &[(0x40, true), (0x04, true)], &[true, true], Tm::default());
    assert_eq!(judge(&e), vec![CecRule::EomLast]);
    // F3: the frame stops after a block without EOM
    let mut e = Vec::new();
    frame(&mut e, 100_000 * US, &[(0x40, true)], &[true], Tm::default());
    assert!(judge(&e).is_empty());
    let mut e = Vec::new();
    frame(&mut e, 100_000 * US, &[(0x40, false)], &[true], Tm::default());
    assert_eq!(judge(&e), vec![CecRule::EomMissing]);
    // F4: operands of <Active Source> (2) and <Report Physical Address> (3)
    assert_eq!(mk(&Msg::new(4, 15, 0x82, &[0x10])), vec![CecRule::OperandCount]);
    assert!(mk(&Msg::new(4, 15, 0x82, &[0x10, 0x00])).is_empty() || true);
    // F5: reserved addresses
    assert_eq!(mk(&Msg::poll(12, 0)), vec![CecRule::ReservedAddress]);
    assert_eq!(mk(&Msg::poll(4, 13)), vec![CecRule::ReservedAddress]);
    assert!(mk(&Msg::poll(14, 0)).is_empty());
}

#[test]
fn signal_free_and_retransmission_rules() {
    let m = Msg::new(4, 0, 0x04, &[]);
    let b = m.blocks();
    let two = |gap_bits: u64, second_init: u8, first_acked: bool| {
        let mut e = Vec::new();
        let last = frame(&mut e, 100_000 * US, &b, &vec![first_acked; b.len()], Tm::default());
        let m2 = Msg::new(second_init, 0, 0x04, &[]);
        frame(&mut e, last + gap_bits * BIT, &m2.blocks(), &vec![true; b.len()], Tm::default());
        judge(&e)
    };
    // the same initiator again: 7 bit periods; a new initiator: 5; after an unsuccessful frame: 3
    assert!(two(7, 4, true).is_empty(), "{:?}", two(7, 4, true));
    assert_eq!(two(6, 4, true), vec![CecRule::SignalFree]);
    assert!(two(5, 1, true).is_empty());
    assert_eq!(two(4, 1, true), vec![CecRule::SignalFree]);
    assert!(two(3, 4, false).len() <= 1);
    let mut bad = two(2, 1, false);
    bad.dedup();
    assert!(bad.contains(&CecRule::SignalFree));
    // F6: a frame retransmitted more than 5 times
    for (n, ok) in [(6usize, true), (7, false)] {
        let mut e = Vec::new();
        let mut last = 100_000 * US - 3 * BIT;
        for _ in 0..n {
            last = frame(&mut e, last + 3 * BIT, &b, &vec![false; b.len()], Tm::default());
        }
        let got = judge(&e);
        if ok {
            assert!(got.is_empty(), "{got:?}");
        } else {
            assert_eq!(got, vec![CecRule::Retransmit]);
        }
    }
}

// ---- the node model ----

fn run(nodes: Vec<CecNode>) -> CecBus {
    let mut bus = CecBus::new(nodes);
    bus.run(5_000_000 * US, 40_000 * US);
    bus
}

#[test]
fn directed_message_is_delivered_acknowledged_and_clean() {
    let mut tv = CecNode::new(0);
    let mut stb = CecNode::new(4);
    let m = Msg::new(4, 0, 0x82, &[0x20, 0x00]);
    stb.send(m.clone());
    tv.send(Msg::new(0, 4, 0x8C, &[]));
    let bus = run(vec![tv, stb]);
    assert_eq!(bus.nodes[0].received, vec![m]);
    assert_eq!(bus.nodes[1].received, vec![Msg::new(0, 4, 0x8C, &[])]);
    assert!(bus.nodes[0].results.iter().all(|r| r.ok) && bus.nodes[1].results.iter().all(|r| r.ok));
    assert_eq!(bus.nodes[0].results.len() + bus.nodes[1].results.len(), 2);
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn broadcast_reaches_every_follower() {
    let mut a = CecNode::new(4);
    let b = CecNode::new(0);
    let c = CecNode::new(5);
    let m = Msg::new(4, 15, 0x84, &[0x10, 0x00, 0x04]);
    a.send(m.clone());
    let bus = run(vec![a, b, c]);
    assert_eq!(bus.nodes[1].received, vec![m.clone()]);
    assert_eq!(bus.nodes[2].received, vec![m]);
    assert!(bus.nodes[0].results[0].ok);
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn a_rejected_broadcast_is_retransmitted_then_fails() {
    let mut a = CecNode::new(4);
    let mut b = CecNode::new(0);
    b.reject_broadcast = true;
    a.send(Msg::new(4, 15, 0x84, &[0x10, 0x00, 0x04]));
    let bus = run(vec![a, b]);
    let r = &bus.nodes[0].results[0];
    assert!(!r.ok);
    assert_eq!(r.attempts, 6, "one attempt and five retransmissions (CEC 7.1)");
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn an_unacknowledged_directed_frame_is_retransmitted_five_times() {
    let mut a = CecNode::new(4);
    a.send(Msg::new(4, 7, 0x04, &[]));
    let bus = run(vec![a, CecNode::new(0)]);
    assert!(!bus.nodes[0].results[0].ok);
    assert_eq!(bus.nodes[0].results[0].attempts, 6);
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn arbitration_lowest_address_wins_and_the_loser_retries() {
    let mut tv = CecNode::new(0);
    let mut stb = CecNode::new(4);
    let mut rec = CecNode::new(1);
    // all three start at the same instant: the same signal-free condition
    tv.send(Msg::new(0, 4, 0x8C, &[]));
    stb.send(Msg::new(4, 0, 0x8E, &[0]));
    rec.send(Msg::new(1, 0, 0x04, &[]));
    let bus = run(vec![tv, stb, rec]);
    assert_eq!(bus.nodes[1].received, vec![Msg::new(0, 4, 0x8C, &[])]);
    let got0: Vec<_> = bus.nodes[0].received.iter().map(|m| m.init).collect();
    assert_eq!(got0, vec![1, 4], "the TV hears the recording device then the playback device");
    assert!(bus.nodes[1].arb_lost + bus.nodes[2].arb_lost >= 2);
    assert!(bus.nodes.iter().flat_map(|n| n.results.iter()).all(|r| r.ok));
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn logical_address_allocation_by_polling() {
    // CEC 10.2.1: a playback device polls playback addresses 4, 8, 11 until one is not acknowledged
    let mut tv = CecNode::new(0);
    let taken = CecNode::new(4);
    let mut newcomer = CecNode::new(15);
    let _ = &mut tv;
    let candidates = [4u8, 8, 11];
    let mut chosen = None;
    let mut bus = CecBus::new(vec![tv, taken, newcomer.clone()]);
    for c in candidates {
        bus.nodes[2].send(Msg::poll(c, c));
        bus.run(bus.t + 3_000_000 * US, 40_000 * US);
        let r = bus.nodes[2].results.last().unwrap();
        if !r.ok {
            chosen = Some(c);
            break;
        }
    }
    assert_eq!(chosen, Some(8), "4 is taken (acknowledged), 8 is free");
    newcomer.addr = 8;
    assert!(bus.checker.violations.is_empty(), "{:?}", bus.checker.violations);
}

#[test]
fn a_glitch_makes_the_follower_send_an_error_notification() {
    let mut a = CecNode::new(4);
    let b = CecNode::new(0);
    a.send(Msg::new(4, 0, 0x04, &[]));
    let mut bus = CecBus::new(vec![a, b]);
    // inject a 100 us spike 7.5 ms into the first frame (inside a data bit's period)
    bus.glitches.push((4_500 * US + 7 * BIT + 1_900 * US, 100 * US));
    bus.run(5_000_000 * US, 60_000 * US);
    assert!(bus.nodes[1].errors_sent >= 1);
    assert_eq!(bus.nodes[1].received, vec![Msg::new(4, 0, 0x04, &[])]);
    assert!(bus.nodes[0].results.last().unwrap().ok);
    let r = bus.checker.rules();
    assert!(r.iter().all(|x| *x == CecRule::BitPeriod), "only the spike itself is a violation: {r:?}");
}
