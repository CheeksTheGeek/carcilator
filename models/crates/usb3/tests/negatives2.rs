// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2x1 variants of the link rules: the same rule IDs, defects specific to 128b/132b, 4-bit sequence numbers and Type 1 / Type 2 credits, each reported by exactly its
//! own ID (the catalogue-wide one-negative-per-rule test is `negatives.rs`).

mod common;
mod gen2neg;

use gen2neg::*;
use usb3::hdr::*;
use usb3::sym2::*;

fn only(w: &mut W2, id: &str) {
    let ids = w.end();
    if ids != vec![id] {
        w.show();
    }
    assert_eq!(ids, vec![id.to_string()]);
}

#[test]
fn g2_clean_stream_reports_nothing() {
    let mut w = W2::new();
    w.to_u0();
    for i in 0..20u8 {
        let s = w.hp(0, tp(SUB_ACK, 1, true));
        w.ack(0, s, 0);
        let s = w.dp(0, dph(1, i, 4), &[1, 2, 3, 4]);
        w.ack(0, s, 1);
    }
    w.run(3000);
    assert_eq!(w.end(), Vec::<&str>::new());
}

#[test]
fn g2_type2_credits_are_separate_from_type1() {
    // five bulk data packets without a returned Type 2 credit: the fifth has no credit; Type 1 packets are not affected
    let mut w = W2::new();
    w.to_u0();
    for i in 0..4u8 {
        w.dp(0, dph(1, i, 4), &[1, 2, 3, 4]);
    }
    w.flush();
    w.hp(0, tp(SUB_ACK, 1, true));
    w.flush();
    w.dp(0, dph(1, 4, 4), &[1, 2, 3, 4]);
    only(&mut w, "U3-L4");
}

#[test]
fn g2_type2_credit_index() {
    let mut w = W2::new();
    w.to_u0();
    let s = w.dp(0, dph(1, 0, 4), &[1, 2, 3, 4]);
    w.flush();
    w.lc(1, Lc::Good(s));
    w.lc(1, Lc::Lcrd2(1));
    only(&mut w, "U3-L3");
}

#[test]
fn g2_header_sequence_numbers_are_four_bits() {
    let mut w = W2::new();
    w.to_u0();
    // header sequence numbers 0..15: 8 is not the successor of 0
    let s = w.hp(0, tp(SUB_ACK, 1, true));
    w.ack(0, s, 0);
    w.flush();
    w.hp_seq(0, tp(SUB_ACK, 1, true), 8, false);
    only(&mut w, "U3-L1");
}

#[test]
fn g2_port_capability_reserves_speed_and_buffers() {
    let mut w = W2::new();
    w.to_u0();
    let s = w.hp(1, Pkt::Lmp(Lmp::port_cap(2, 0)));
    w.ack(1, s, 0);
    only(&mut w, "U3-X1");
    let mut w = W2::new();
    w.to_u0();
    let s = w.hp(1, Pkt::Lmp(Lmp::port_cap_ssp(2, 0)));
    w.ack(1, s, 0);
    assert_eq!(w.end(), Vec::<&str>::new());
}

#[test]
fn g2_sds_in_a_running_stream() {
    let mut w = W2::new();
    w.to_u0();
    w.flush();
    w.tx[0].sds();
    w.flush();
    only(&mut w, "U3-G5");
}

#[test]
fn g2_sync_missing_in_training() {
    let mut w = W2::new();
    w.tx[0].sync();
    for _ in 0..40 {
        w.tx[0].ts(false, 0);
    }
    only(&mut w, "U3-G2");
}

#[test]
fn g2_skp_interval() {
    let mut w = W2::new();
    w.auto_skp = false;
    w.to_u0();
    w.run(3000);
    only(&mut w, "U3-C4");
}

#[test]
fn g2_skp_inside_a_packet() {
    let mut w = W2::new();
    w.to_u0();
    w.flush();
    w.auto_skp = false;
    w.to_block_boundary(0);
    // a header packet is 20 symbols: its first block ends after 16, where an ordered set is injected
    let s = w.hp(0, tp(SUB_ACK, 1, true));
    for _ in 0..16 {
        w.tick();
    }
    let seed = w.c_seed();
    w.inject_skp(0, seed);
    w.flush();
    w.ack(0, s, 0);
    only(&mut w, "U3-C3");
}

#[test]
fn g2_skp_malformed() {
    let mut w = W2::new();
    w.to_u0();
    w.flush();
    w.auto_skp = false;
    w.to_block_boundary(0);
    // wrong seed symbols
    let seed = w.c_seed();
    w.inject_skp(0, [seed[0], seed[1], seed[2] ^ 0x10]);
    only(&mut w, "U3-G4");
}

#[test]
fn g2_reserved_tt_in_superspeed() {
    // Gen 1 link: the transfer type field of a data packet header is reserved (zero)
    let mut w = common::W::new();
    w.to_u0();
    let s = w.dp(0, Dph { tt: TT_BULK, addr: 1, ep: 1, len: 4, ..Default::default() }, &[1, 2, 3, 4]);
    w.ack(0, s);
    assert_eq!(w.end(), vec!["U3-K5"]);
}

#[test]
fn g2_tx_block_alignment() {
    // ordered sets start on a block boundary: the transmitter pads with idle symbols, whatever came before
    let mut tx = SymTx2::default();
    tx.hp(&[0u8; 16]);
    assert_eq!(tx.block_pos(), 4);
    tx.skp();
    assert_eq!(tx.block_pos(), 0);
    let mut n = 0;
    let mut ctl = 0;
    while let Some(s) = tx.pop() {
        n += 1;
        if s.k {
            ctl += 1;
        }
    }
    assert_eq!((n, ctl), (56, 24), "20 header symbols, 12 idle padding, then a 24-symbol SKP block");
}

#[test]
fn an_upstream_port_does_not_reject_u3() {
    let mut w = common::W::new();
    w.to_u0();
    w.lc(0, Lc::GoU3);
    w.flush();
    w.lc(1, Lc::Lxu);
    assert_eq!(w.end(), vec!["U3-P8"]);
}

#[test]
fn function_wake_after_enabling_is_clean_and_bad_types_are_reported() {
    // enabled by SET_FEATURE(FUNCTION_SUSPEND) with wIndex bit 9: clean
    let mut w = common::W::new();
    w.to_u0();
    let setup = [0x01u8, 3, 0, 0, 0, 2, 0, 0];
    let s = w.dp(0, Dph { setup: true, addr: 1, ep: 0, len: 8, pp: true, ..Default::default() }, &setup);
    w.ack(0, s);
    w.flush();
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: 1, ntype: NOTIF_FUNCTION_WAKE, ..Default::default() }));
    w.ack(1, s);
    assert_eq!(w.end(), Vec::<&str>::new());
    // a reserved notification type
    let mut w = common::W::new();
    w.to_u0();
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: 1, ntype: 9, ..Default::default() }));
    w.ack(1, s);
    assert_eq!(w.end(), vec!["U3-X8"]);
}
