// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The monitor-side logic that lives in the library (`tsn::monitor`): the decoding of the ingress decision side band, the comparison a design took, and the reassembly of preemptable
//! frames from mPackets with the times the preemption judge needs. Every branch is asserted, so that the mutation run of the crate covers the monitors.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use eth::mac::WireFrame;
use eth::merge::{FRAG, SMD_C, SMD_E, SMD_S, mcrc};
use std::collections::HashMap;
use tsn::bmca::{PriorityVector, SystemId, better};
use tsn::monitor::*;
use tsn::psfp::{Decision, Drop};
use tsn::sched;

#[test]
fn the_ingress_decision_side_band_decodes_every_code() {
    assert_eq!(decision(0, 8, false), Decision::Pass { ipv: None, de: false });
    assert_eq!(decision(0, 9, true), Decision::Pass { ipv: None, de: true });
    assert_eq!(decision(0, 7, false), Decision::Pass { ipv: Some(7), de: false });
    assert_eq!(decision(0, 0, true), Decision::Pass { ipv: Some(0), de: true });
    let drops = [Drop::Oversize, Drop::OversizeBlocked, Drop::GateClosed, Drop::GateClosedPermanent, Drop::OctetsExceeded, Drop::OctetsPermanent, Drop::MeterRed, Drop::MeterYellow];
    for (i, d) in drops.iter().enumerate() {
        assert_eq!(decision(i as u64 + 1, 8, false), Decision::Discard(*d), "code {}", i + 1);
        // the IPV and drop-eligible of a discard are not part of it
        assert_eq!(decision(i as u64 + 1, 3, true), Decision::Discard(*d));
    }
    assert_eq!(decision(9, 8, false), Decision::Discard(Drop::MeterYellow), "any other code is the last reason");
}

fn sys(p1: u8, id: u8) -> SystemId {
    SystemId { priority1: p1, clock_class: 248, clock_accuracy: 0xFE, log_variance: 0x4E5D, priority2: 248, clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, id] }
}

fn pv(root: SystemId) -> PriorityVector {
    PriorityVector { root, steps: 1, src_clock: root.clock_id, src_port: 1, rx_port: 1 }
}

#[test]
fn the_observed_comparison_overrides_only_the_pair_of_the_own_and_the_received_root() {
    let (own, rcv, other) = (sys(246, 0xAA), sys(248, 0xBB), sys(250, 0xCC));
    let (a, b, c) = (pv(own), pv(rcv), pv(other));
    // the design took the received root as better (against the order of 10.3.4, where the own root is better)
    let took = Some((own, rcv, true));
    assert!(choice_cmp(took, &b, &a), "received against own: better");
    assert!(!choice_cmp(took, &a, &b), "own against received: not better");
    // the design took the own root
    let kept = Some((own, rcv, false));
    assert!(!choice_cmp(kept, &b, &a));
    assert!(choice_cmp(kept, &a, &b));
    // every other pair follows the order of 10.3.4; without a choice everything does
    for ch in [took, kept, None] {
        assert_eq!(choice_cmp(ch, &a, &c), better(&a, &c));
        assert_eq!(choice_cmp(ch, &c, &a), better(&c, &a));
        assert_eq!(choice_cmp(ch, &a, &a), better(&a, &a));
    }
    assert_eq!(choice_cmp(None, &a, &b), better(&a, &b));
    assert_eq!(choice_cmp(None, &b, &a), better(&b, &a));
}

fn wire(t: u64, pre6: u8, sfd: u8, body: Vec<u8>) -> WireFrame {
    let mut pre = vec![0x55; 7];
    pre[6] = pre6;
    let n = body.len() as u64;
    WireFrame { t_first: t, t_sfd: t + 7 * 800, t_ts: t + 8 * 800, t_end: t + (8 + n) * 800, pre, sfd, body, err: false }
}

fn express(t: u64, id: u32, prio: u8, len: u32) -> WireFrame {
    wire(t, 0x55, SMD_E, sched::frame_octets(0, id, prio, len))
}

/// the two mPackets of a preemptable frame cut after `cut` octets of mData
fn fragments(t0: u64, t1: u64, fc: usize, id: u32, prio: u8, len: u32, cut: usize) -> (WireFrame, WireFrame) {
    let o = sched::frame_octets(0, id, prio, len);
    let mut b0 = o[..cut].to_vec();
    b0.extend_from_slice(&mcrc(&o[..cut]));
    let b1 = o[cut..].to_vec();
    (wire(t0, 0x55, SMD_S[fc], b0), wire(t1, SMD_C[fc], FRAG[0], b1))
}

fn enq(v: &[(u32, u64)]) -> HashMap<u32, u64> {
    v.iter().copied().collect()
}

#[test]
fn an_express_packet_carries_its_availability_and_the_line_it_waited_for() {
    let mut r = Reassembler::new(0);
    let q = enq(&[(1, 1000), (2, 2000)]);
    let f1 = express(10_000, 1, 7, 100);
    let Pkt::Express { tx, body } = r.mpacket(&f1, &q) else { panic!("express") };
    assert!(tx.express && tx.prio == 7);
    assert_eq!(tx.fragments, vec![(f1.t_first, f1.t_end)]);
    assert_eq!((tx.available, tx.line_free, tx.express_busy_until), (1000, 0, 0));
    assert_eq!(body, f1.body);
    // the next express packet: the line was free again 12 octets (9 600 ps) after the end of the first, and the first is an express packet
    let f2 = express(40_000, 2, 6, 64);
    let Pkt::Express { tx, .. } = r.mpacket(&f2, &q) else { panic!("express") };
    assert_eq!((tx.prio, tx.available), (6, 2000));
    assert_eq!((tx.line_free, tx.express_busy_until), (f1.t_end + GAP, f1.t_end + GAP));
    assert_eq!(GAP, 9600);
    // an unknown frame id has availability 0
    let Pkt::Express { tx, .. } = r.mpacket(&express(90_000, 3, 5, 64), &q) else { panic!("express") };
    assert_eq!(tx.available, 0);
    // an express packet that is not a scenario frame
    let bad = wire(100_000, 0x55, SMD_E, vec![0; 64]);
    assert!(matches!(r.mpacket(&bad, &q), Pkt::Bad(m) if m.contains("express")));
}

#[test]
fn the_mpackets_of_a_preemptable_frame_are_reassembled_around_an_express_packet() {
    let mut r = Reassembler::new(0);
    let q = enq(&[(1, 500), (2, 5000)]);
    let (f0, f1) = fragments(20_000, 200_000, 2, 1, 0, 300, 100);
    assert!(matches!(r.mpacket(&f0, &q), Pkt::Fragment));
    assert!(r.pending(), "the frame is interrupted");
    // an express frame in between (its line was freed by the first fragment, it waited behind a preemptable mPacket: express_busy_until 0)
    let e = express(120_000, 2, 7, 64);
    let Pkt::Express { tx, .. } = r.mpacket(&e, &q) else { panic!("express") };
    assert_eq!((tx.line_free, tx.express_busy_until), (f0.t_end + GAP, 0));
    let Pkt::Frame { tx, body, wire: w } = r.mpacket(&f1, &q) else { panic!("frame") };
    assert!(!r.pending());
    assert!(!tx.express && tx.prio == 0);
    assert_eq!(tx.fragments, vec![(f0.t_first, f0.t_end), (f1.t_first, f1.t_end)]);
    assert_eq!(tx.available, 500);
    assert_eq!(tx.line_free, 0, "the line was free (before the first fragment) at time 0");
    assert_eq!(tx.express_busy_until, 0);
    assert_eq!(body, sched::frame_octets(0, 1, 0, 300));
    assert_eq!((w.t_first, w.t_end, w.sfd, w.body.len()), (f0.t_first, f1.t_end, 0xD5, 300));
    assert_eq!((w.t_sfd, w.t_ts), (f0.t_first + 7 * 800, f0.t_first + 8 * 800));
    assert!(r.merge.log.is_empty(), "{:?}", r.merge.log.ids());
    // a frame that arrives in one mPacket (a single fragment is the final one)
    let o = sched::frame_octets(0, 2, 1, 100);
    let single = wire(400_000, 0x55, SMD_S[3], o.clone());
    let Pkt::Frame { tx, body, .. } = r.mpacket(&single, &q) else { panic!("frame") };
    assert_eq!((tx.fragments.len(), tx.prio, tx.available, body), (1, 1, 5000, o));
    assert_eq!(tx.line_free, f1.t_end + GAP, "the line was free after the last mPacket before this frame");
}

#[test]
fn a_wrong_mcrc_is_a_merge_violation_and_a_frame_without_the_tag_is_bad() {
    let mut r = Reassembler::new(0);
    let q = enq(&[]);
    let (mut f0, f1) = fragments(20_000, 200_000, 0, 1, 0, 300, 100);
    let n = f0.body.len();
    f0.body[n - 1] ^= 0xFF;
    assert!(matches!(r.mpacket(&f0, &q), Pkt::Fragment));
    let _ = r.mpacket(&f1, &q);
    assert!(!r.merge.log.is_empty(), "the mCRC of the first fragment is wrong");
    // a preemptable frame whose octets are not a scenario frame
    let mut r = Reassembler::new(0);
    let mut o = vec![0u8; 100];
    let fcs = eth::crc::fcs_octets(&o[..96]);
    o[96..].copy_from_slice(&fcs);
    assert!(matches!(r.mpacket(&wire(1000, 0x55, SMD_S[0], o), &q), Pkt::Bad(m) if m.contains("preemptable")));
}

#[test]
fn a_continuation_without_a_frame_is_a_fragment_and_a_new_frame_replaces_an_interrupted_one() {
    let mut r = Reassembler::new(0);
    let q = enq(&[]);
    let (_, f1) = fragments(20_000, 200_000, 1, 1, 0, 300, 100);
    assert!(matches!(r.mpacket(&f1, &q), Pkt::Fragment), "no frame to continue");
    assert!(!r.merge.log.is_empty(), "the merge judge reports a continuation without an interrupted frame");
    let (g0, _) = fragments(300_000, 500_000, 1, 2, 0, 300, 100);
    let (h0, h1) = fragments(320_000, 520_000, 2, 3, 1, 200, 80);
    assert!(matches!(r.mpacket(&g0, &q), Pkt::Fragment));
    assert!(matches!(r.mpacket(&h0, &q), Pkt::Fragment), "a new frame starts before the interrupted one completed");
    assert!(matches!(r.mpacket(&h1, &q), Pkt::Frame { .. }));
}

#[test]
fn a_final_mpacket_of_exactly_the_four_fcs_octets_completes_the_frame_and_one_of_three_octets_does_not() {
    // the preemptable frame is cut four octets before its end: the continuation carries the FCS alone (n = 4, the smallest body that can complete a frame)
    let q = enq(&[]);
    let mut r = Reassembler::new(0);
    let (f0, f1) = fragments(20_000, 200_000, 0, 7, 0, 100, 96);
    assert_eq!(f1.body.len(), 4);
    assert!(matches!(r.mpacket(&f0, &q), Pkt::Fragment));
    assert!(matches!(r.mpacket(&f1, &q), Pkt::Frame { .. }), "n = 4 completes the frame");
    // an mPacket body of three octets cannot hold an FCS: it is a fragment (and must not underflow the split)
    let mut r = Reassembler::new(0);
    let (f0, _) = fragments(20_000, 200_000, 0, 7, 0, 100, 60);
    assert!(matches!(r.mpacket(&f0, &q), Pkt::Fragment));
    let short = wire(200_000, SMD_C[0], FRAG[0], vec![1, 2, 3]);
    assert!(matches!(r.mpacket(&short, &q), Pkt::Fragment));
}

#[test]
fn the_reassembled_wire_frame_has_a_standard_preamble_and_an_unknown_id_has_availability_zero() {
    let q = enq(&[]);
    let mut r = Reassembler::new(0);
    let o = sched::frame_octets(0, 9, 2, 100);
    let Pkt::Frame { tx, wire: w, .. } = r.mpacket(&wire(5_000, 0x55, SMD_S[0], o), &q) else { panic!("frame") };
    assert_eq!(w.pre, vec![0x55; 7], "seven preamble octets of 0x55");
    assert_eq!(w.sfd, 0xD5);
    assert!(!w.err);
    assert_eq!(tx.available, 0, "a frame id that was never queued");
    assert_eq!(tx.express_busy_until, 0);
}

#[test]
fn pending_is_true_while_either_the_frame_or_the_merge_judge_is_interrupted() {
    let q = enq(&[]);
    let mut r = Reassembler::new(0);
    let (f0, _) = fragments(20_000, 200_000, 0, 7, 0, 100, 60);
    assert!(!r.pending());
    let _ = r.mpacket(&f0, &q);
    assert!(r.pending());
    // a frame that arrives whole with a bad FCS stays open in the Reassembler (cur) while the merge judge sees an mPacket too: record the pair
    let mut r = Reassembler::new(0);
    let mut o = sched::frame_octets(0, 8, 0, 100);
    let n = o.len();
    o[n - 1] ^= 0xFF;
    let _ = r.mpacket(&wire(1_000, 0x55, SMD_S[0], o), &q);
    assert_eq!(r.pending(), r.merge.pending(), "badfcs: the two views of an interrupted frame agree");
    let mut r = Reassembler::new(0);
    let o = sched::frame_octets(0, 8, 0, 100);
    let _ = r.mpacket(&wire(1_000, 0x55, SMD_S[0], o), &q);
    assert_eq!(r.pending(), r.merge.pending(), "whole: the two views of an interrupted frame agree");
    let mut r = Reassembler::new(0);
    let (_, f1) = fragments(20_000, 200_000, 0, 7, 0, 100, 60);
    let _ = r.mpacket(&f1, &q);
    assert_eq!(r.pending(), r.merge.pending(), "orphan: the two views of an interrupted frame agree");
    let mut r = Reassembler::new(0);
    let (mut f0, f1) = fragments(20_000, 200_000, 0, 7, 0, 100, 60);
    let n = f0.body.len();
    f0.body[n - 1] ^= 0xFF;
    let _ = r.mpacket(&f0, &q);
    assert_eq!(r.pending(), r.merge.pending(), "badmcrc1: the two views of an interrupted frame agree");
    let _ = r.mpacket(&f1, &q);
    assert_eq!(r.pending(), r.merge.pending(), "badmcrc2: the two views of an interrupted frame agree");
    let mut r = Reassembler::new(0);
    let (f0, mut f1) = fragments(20_000, 200_000, 0, 7, 0, 100, 60);
    let _ = r.mpacket(&f0, &q);
    let n = f1.body.len();
    f1.body[n - 1] ^= 0xFF;
    let _ = r.mpacket(&f1, &q);
    assert_eq!(r.pending(), r.merge.pending(), "badfcs2: the two views of an interrupted frame agree");
}
