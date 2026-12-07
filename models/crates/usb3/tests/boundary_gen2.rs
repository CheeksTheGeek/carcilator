// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training-set counters and ordered-set sequencing of the USB 3 line checker: the Hot Reset TS2 run length, the SYNC / TSEQ / SKP intervals of Gen 2, the SDS
//! ordering rule, the non-deferred data packet header framing and the link commands after LAU / LPMA. Written after a mutation run (tools/mutate,
//! docs/ref/usb3/mutation-report.md) showed the model-driven tests left these limits and places free.

mod common;
mod gen2neg;

use common::W;
use gen2neg::W2;
use usb3::Rule;
use usb3::checker::LineItem;
use usb3::hdr::*;

fn msgs(c: &usb3::checker::Checker, r: Rule) -> Vec<String> {
    c.v.iter().filter(|x| x.rule == r).map(|x| x.msg.clone()).collect()
}

fn any(m: &[String], s: &str) -> bool {
    m.iter().any(|x| x.contains(s))
}

/// A Hot Reset is signalled by TS2 ordered sets with the Reset bit; fewer than 16 before the bit goes away is an entry violation.
#[test]
fn hot_reset_needs_sixteen_ts2_with_the_reset_bit() {
    for (n, bad) in [(1u32, true), (15, true), (16, false), (17, false)] {
        let mut w = W::new();
        for _ in 0..n {
            w.tx[0].ts(true, 1);
        }
        w.tx[0].ts(true, 0);
        w.flush();
        assert_eq!(w.c.rule_set().contains(&Rule::HotResetEntry.id()), bad, "{n} TS2 with the Reset bit");
    }
}

/// Gen 2: a SYNC ordered set at least every 16384 TSEQ ordered sets (Gen 1 has no SYNC).
#[test]
fn gen2_tseq_sync_interval_is_16384() {
    for (n, bad) in [(16384u32, false), (16385, true)] {
        let mut w = W2::new();
        w.tx[0].sync();
        for _ in 0..n {
            w.tx[0].tseq();
        }
        w.flush();
        assert_eq!(any(&msgs(&w.c, Rule::SyncInterval), "TSEQ"), bad, "{n} TSEQ after a SYNC");
    }
    let mut w = W::new();
    for _ in 0..16385 {
        w.tx[0].tseq();
    }
    w.flush();
    assert!(!w.c.rule_set().contains(&Rule::SyncInterval.id()));
}

/// Gen 2 Polling.RxEQ: a SKP ordered set no more often than once per 128 TSEQ ordered sets.
#[test]
fn skp_in_rxeq_at_most_every_128_tseq() {
    for (k, bad) in [(1u32, true), (127, true), (128, false), (129, false)] {
        let mut w = W2::new();
        w.tx[0].sync();
        w.tx[0].tseq();
        w.tx[0].skp();
        for _ in 0..k {
            w.tx[0].tseq();
        }
        w.tx[0].skp();
        w.flush();
        let hit = any(&msgs(&w.c, Rule::SkpRxEq), &format!("SKP ordered set {k} TSEQ"));
        assert_eq!(hit, bad, "{k} TSEQ between two SKP ordered sets: {:?}", msgs(&w.c, Rule::SkpRxEq));
    }
}

/// Gen 2: the block after an SDS is a data block, not another ordered set.
#[test]
fn an_ordered_set_directly_after_sds_is_flagged() {
    let mut w = W2::new();
    w.tx[0].sds();
    w.tx[0].ts(false, 0);
    w.flush();
    assert!(any(&msgs(&w.c, Rule::SdsOrder), "directly after an SDS"), "{:?}", msgs(&w.c, Rule::SdsOrder));
    let mut w = W2::new();
    w.tx[0].sds();
    w.tx[0].idle();
    w.flush();
    assert!(!any(&msgs(&w.c, Rule::SdsOrder), "directly after an SDS"));
}

/// Gen 2: a non-deferred data packet header starts with DPHSTART and carries the length twice; a Data Packet header in an ordinary header packet frame is flagged.
#[test]
fn data_packet_header_in_a_header_packet_frame_is_flagged() {
    let mut w = W2::new();
    w.to_u0();
    let d = Dph { addr: 1, ep: 1, seq: w.seq[0], len: 4, ..Default::default() };
    let b = hp_bytes_ssp(Pkt::Dp(d).to_dw(), Lcw { seq: w.seq[0], ..Default::default() });
    w.tx[0].hp(&b);
    w.flush();
    assert!(any(&msgs(&w.c, Rule::DphReplica), "without DPHSTART"), "{:?}", msgs(&w.c, Rule::DphReplica));
    // a header packet that is not a data packet header, sent in a DPHSTART frame, is flagged for it
    let mut w = W2::new();
    w.to_u0();
    let t = Pkt::Tp(Tp { sub: SUB_ACK, ep: 1, dir_in: true, ..Default::default() });
    let b = hp_bytes_ssp(t.to_dw(), Lcw { seq: w.seq[0], ..Default::default() });
    w.tx[0].dph(&b, 0);
    w.flush();
    assert!(any(&msgs(&w.c, Rule::DphReplica), "data packet header: false"), "{:?}", msgs(&w.c, Rule::DphReplica));
}

/// After LAU (or LPMA) the port that sent it sends no link command except the LPMA handshake; the check is made for LAU alone, before the LPMA.
#[test]
fn link_commands_after_lau_are_flagged() {
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::GoU1);
    w.flush();
    w.lc(1, Lc::Lau);
    w.flush();
    w.lc(1, Lc::Good(3));
    w.flush();
    assert!(any(&msgs(&w.c, Rule::PmHandshake), "after LAU / LPMA"), "{:?}", msgs(&w.c, Rule::PmHandshake));
}

/// A second exit burst of the same port is not the partner's answer: the late answer after it is still late.
#[test]
fn a_repeated_exit_burst_of_one_port_is_not_an_answer() {
    let mut w = W::new();
    w.to_u0();
    w.enter_u1();
    w.run(2000);
    let t0 = w.t;
    w.c.feed(0, t0, LineItem::Lfps);
    w.c.feed(0, t0 + 500, LineItem::Idle);
    w.c.feed(0, t0 + 1000, LineItem::Lfps);
    w.c.feed(0, t0 + 1500, LineItem::Idle);
    let late = t0 + usb3::mac::ms(2) + 2000;
    w.c.feed(0, late - 3, LineItem::Idle);
    w.c.feed(1, late, LineItem::Lfps);
    assert!(w.c.rule_set().contains(&Rule::ExitResponse.id()), "{:?}", w.c.rule_set());
}

/// A SYNC ordered set whose last symbol is wrong, and an SDS ordered set with a wrong symbol, are reported as malformed (each at its own place).
#[test]
fn malformed_sync_and_sds_are_reported_by_their_own_message() {
    use usb3::sym::Sym;
    let inject = |syms: Vec<u8>| {
        let mut w = W2::new();
        w.to_u0();
        w.flush();
        w.auto_skp = false;
        w.to_block_boundary(0);
        for b in syms {
            w.inj[0].push_back(Sym { d: b, k: true });
        }
        w.flush();
        w.run(40);
        w
    };
    let mut sync: Vec<u8> = (0..16).map(|i| if i % 2 == 0 { 0x00 } else { 0xff }).collect();
    sync[15] = 0x55;
    let w = inject(sync);
    assert!(any(&msgs(&w.c, Rule::TsSymbols), "malformed SYNC"), "{:?}", w.c.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
    let mut sds: Vec<u8> = (0..16).map(|i| if i < 4 { 0xe1 } else { 0x55 }).collect();
    sds[12] = 0x66;
    let w = inject(sds);
    assert!(any(&msgs(&w.c, Rule::TsSymbols), "malformed SDS"), "{:?}", w.c.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}
