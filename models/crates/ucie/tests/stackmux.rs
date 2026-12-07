// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Stack multiplexing (UCIe 4.0 3.1): two identical Streaming stacks over one Adapter. Multi_Protocol_Enable negotiation (3.2.1.2), the Stack Identifier in the Flit Header
//! (Tables 3-4, 3-5), no consecutive flits from the same stack (NOP flits are inserted, also for flits from the Retry buffer), per-stack FDI bring-up, and the checker's rules
//! UC-ST1 .. ST3 on synthetic flit sequences.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{self, AN_ACK, AN_EXPLICIT, Adapter, Hdr};
use ucie::flit256::{self, Class};
use ucie::link::Link;
use ucie::pins::Geometry;
use ucie::seq_table::S_ACTIVE;

#[test]
fn multi_protocol_enable_is_negotiated_only_when_both_advertise_it_and_not_with_raw_format() {
    use d2d::{ADV_MULTI, ADV_RAW, ADV_RETRY, ADV_STACK0, ADV_STACK1, ADV_STREAM, FIN_STD_END};
    let base = ADV_STREAM | ADV_RETRY | ADV_STACK0 | FIN_STD_END;
    let both = base | ADV_MULTI | ADV_STACK1;
    let r = d2d::resolve(both, both);
    assert!(r & ADV_MULTI != 0 && r & ADV_STACK0 != 0 && r & ADV_STACK1 != 0);
    // only one side advertises Multi_Protocol_Enable: lowest common denominator, Stack 0
    let r = d2d::resolve(both, base);
    assert!(r & ADV_MULTI == 0 && r & ADV_STACK1 == 0 && r & ADV_STACK0 != 0);
    // Multi_Protocol_Enable and Raw Format are mutually exclusive
    let r = d2d::resolve(both | ADV_RAW, both | ADV_RAW);
    assert!(r & ADV_RAW != 0 && r & ADV_MULTI == 0 && r & ADV_STACK1 == 0);
}

fn mux_link(fmt: u8, total: u64) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::with_format(total, fmt).with_mux());
    l.adb = Some(Adapter::with_format(total, fmt).with_mux());
    l
}

#[test]
fn two_stacks_share_the_link_in_every_flit_format_without_consecutive_flits_of_a_stack() {
    for fmt in [2u8, 3, 4, 5, 6] {
        let mut l = mux_link(fmt, 150);
        let r = run_checked_ad(&mut l, 5_000_000, 150);
        assert!(r.reached && r.ids.is_empty(), "format {fmt}: reached {} {:?}\n{}", r.reached, r.ids, r.text);
        for ad in [l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap()] {
            assert!(ad.mux, "format {fmt}");
            assert_eq!(ad.cnt.stack_tx, [150, 150], "format {fmt}: both stacks send their flits");
            assert_eq!(ad.cnt.stack_rx, [150, 150], "format {fmt}: and receive them in their own stack");
            assert_eq!(ad.cnt.payload_bad, 0);
        }
    }
}

#[test]
fn flits_from_the_retry_buffer_get_nop_flits_between_them_and_stay_clean() {
    let mut inserted = 0;
    for fmt in [2u8, 3, 6] {
        let mut l = mux_link(fmt, 200);
        l.a.rdi_req = ucie::phy::RDI_ACTIVE;
        l.b.rdi_req = ucie::phy::RDI_ACTIVE;
        let mut chk = Checker::new(l.g, MS);
        let (mut armed, mut reached) = (false, false);
        for _ in 0..8_000_000u64 {
            l.step();
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 40) {
                armed = true;
                let t0 = l.t;
                l.a_to_b.flips = (1..8).map(|k| (t0 + 2_500 * k, 3)).collect();
                l.b_to_a.flips = (1..8).map(|k| (t0 + 2_900 * k, 5)).collect();
            }
            if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
                reached = true;
                break;
            }
        }
        let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
        assert!(reached && chk.rule_ids().is_empty(), "format {fmt}: reached {reached}\n{text}");
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(a.cnt.replays + b.cnt.replays > 0, "format {fmt}: no replay");
        inserted += a.cnt.nop_ins + b.cnt.nop_ins;
        assert_eq!(a.cnt.stack_rx, [200, 200]);
        assert_eq!(b.cnt.stack_rx, [200, 200]);
    }
    assert!(inserted > 0, "no NOP flit was inserted for a flit from the Retry buffer");
}

#[test]
fn a_partner_without_multi_protocol_enable_leaves_one_stack() {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::new(120).with_mux());
    l.adb = Some(Adapter::new(120));
    let r = run_checked_ad(&mut l, 4_000_000, 120);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert!(!a.mux && !b.mux);
    assert_eq!((a.cnt.stack_tx, b.cnt.stack_tx), ([120, 0], [120, 0]));
}

// ---- the checker on synthetic flits ----------------------------------------------------------------------------------------------------------------

fn chk() -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::ADV_MULTI | d2d::ADV_STACK1 | d2d::FIN_STD_END;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
        // the phase is not under test here: 9 Explicit and 3 Ack flits end it
    }
    c
}

/// A payload flit of `stack` with sequence number `seq` and the stub payload of that stack.
fn pay(stack: u8, seq: u8) -> [u8; d2d::FLIT] {
    let l = flit256::layout(3, Class::Stream).unwrap();
    let p: Vec<u8> = (0..l.payload_len()).map(|j| d2d::stub_byte(d2d::stub_base(stack, seq), j)).collect();
    let mut f = l.put_payload(&p);
    l.set_header(&mut f, d2d::PID_STREAM << 6 | stack << 5 | (seq >> 4), (seq & 0xf) | AN_EXPLICIT << 4);
    l.seal(&mut f);
    f
}

fn nop() -> [u8; d2d::FLIT] {
    d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_ACK, seq: 0 })
}

/// The checker after the handshake phase of module 0 (flits E A, nine times, with the partner's Explicit flit seen).
fn after_phase() -> Checker {
    let mut c = chk();
    let e = |seq: u8| d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_EXPLICIT, seq });
    let ack = d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_ACK, seq: 255 });
    for _ in 0..9 {
        for m in [1, 0] {
            c.feed_flit(m, &e(255));
            c.feed_flit(m, &ack);
        }
    }
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    c
}

#[test]
fn alternating_stacks_and_a_nop_between_flits_of_one_stack_are_clean() {
    let mut c = after_phase();
    c.feed_flit(0, &pay(0, 1));
    c.feed_flit(0, &pay(1, 2));
    c.feed_flit(0, &pay(0, 3));
    c.feed_flit(0, &nop());
    c.feed_flit(0, &pay(0, 4));
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
}

#[test]
fn two_consecutive_flits_of_one_stack_are_ust1() {
    for stack in [0u8, 1] {
        let mut c = after_phase();
        c.feed_flit(0, &pay(stack, 1));
        c.feed_flit(0, &pay(stack, 2));
        assert_eq!(c.rule_ids(), vec!["UC-ST1"], "stack {stack}");
    }
    // each module has its own adjacency: the partner's flits in between do not count
    let mut c = after_phase();
    c.feed_flit(0, &pay(0, 1));
    c.feed_flit(1, &pay(0, 1));
    c.feed_flit(0, &pay(1, 2));
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
}

#[test]
fn a_payload_of_the_other_stack_is_st3_and_a_stack_1_flit_without_two_stacks_is_pr2() {
    let mut c = after_phase();
    let l = flit256::layout(3, Class::Stream).unwrap();
    let mut f = pay(0, 1);
    // header says stack 1, payload is stack 0's
    f[l.fh] |= 0x20;
    l.seal(&mut f);
    c.feed_flit(0, &f);
    assert_eq!(c.rule_ids(), vec!["UC-ST3"]);
    // one stack only: Stack Identifier 1 is PR2 (and no stack rule)
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::FIN_STD_END;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    c.feed_flit(0, &pay(1, 1));
    assert!(c.rule_ids().contains(&"UC-PR2"), "{:?}", c.rule_ids());
}
