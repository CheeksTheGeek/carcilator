// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link-layer rules of the USB 3 line checker reported at several places each (power management handshake, advertisement, retry, credits, data packet framing):
//! one test per place, told apart by message. Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests exercised
//! only one place of each.

mod common;

use common::W;
use usb3::Rule;
use usb3::code::crc32;
use usb3::hdr::*;

fn dph(ep: u8, seq: u8, len: u16) -> Dph {
    Dph { addr: 1, ep, seq, len, ..Default::default() }
}

fn msgs(w: &W, r: Rule) -> Vec<String> {
    w.c.v.iter().filter(|x| x.rule == r).map(|x| x.msg.clone()).collect()
}

fn any(m: &[String], s: &str) -> bool {
    m.iter().any(|x| x.contains(s))
}

fn ack_pkt() -> Pkt {
    Pkt::Tp(Tp { sub: SUB_ACK, ep: 1, dir_in: true, ..Default::default() })
}

#[test]
fn header_packets_before_both_advertisements() {
    // neither port has advertised
    let mut w = W::new();
    w.to_idle();
    w.hp(0, ack_pkt());
    w.flush();
    assert!(any(&msgs(&w, Rule::Advertisement), "before both advertisements"));
    // only the partner advertised: the sender's own advertisement is missing
    let mut w = W::new();
    w.to_idle();
    w.lc(1, Lc::Good(7));
    for x in 0..4 {
        w.lc(1, Lc::Lcrd(x));
    }
    w.flush();
    w.hp(0, ack_pkt());
    w.flush();
    assert!(any(&msgs(&w, Rule::Advertisement), "before both advertisements"));
    // both advertised: fine
    let mut w = W::new();
    w.to_u0();
    w.hp(0, ack_pkt());
    w.flush();
    assert!(msgs(&w, Rule::Advertisement).is_empty());
}

#[test]
fn header_packets_during_the_power_management_handshake() {
    // the requester sends a header packet after its LGO_U1 and before LAU / LXU
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::GoU1);
    w.flush();
    w.hp(0, ack_pkt());
    w.flush();
    assert!(any(&msgs(&w, Rule::PmHandshake), "after LGO_Ux before LAU"), "{:?}", msgs(&w, Rule::PmHandshake));
    // the acceptor sends one after its LAU, before the LPMA
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::GoU1);
    w.flush();
    w.lc(1, Lc::Lau);
    w.flush();
    w.hp(1, ack_pkt());
    w.flush();
    assert!(any(&msgs(&w, Rule::PmHandshake), "after LAU / LPMA"), "{:?}", msgs(&w, Rule::PmHandshake));
    // the requester, after the LPMA
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::GoU1);
    w.flush();
    w.lc(1, Lc::Lau);
    w.flush();
    w.lc(0, Lc::Lpma);
    w.flush();
    w.hp(0, ack_pkt());
    w.flush();
    assert!(any(&msgs(&w, Rule::PmHandshake), "after LAU / LPMA"), "{:?}", msgs(&w, Rule::PmHandshake));
    // a clean handshake reports nothing
    let mut w = W::new();
    w.to_u0();
    w.enter_u1();
    assert!(msgs(&w, Rule::PmHandshake).is_empty());
}

#[test]
fn retry_rules_have_two_places() {
    // a header packet re-sent without the DL bit
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(0, ack_pkt());
    w.flush();
    w.hp_seq(0, ack_pkt(), s, false);
    w.flush();
    assert!(any(&msgs(&w, Rule::Retry), "without the DL bit"), "{:?}", msgs(&w, Rule::Retry));
    // a header packet sent after LBAD more than 100 ticks before any LRTY
    let after_lbad = |off: u64| {
        let mut w = W::new();
        w.to_u0();
        let s = w.hp(0, ack_pkt());
        w.flush();
        let _ = s;
        w.lc(1, Lc::Lbad);
        w.flush();
        w.run(off);
        w.hp(0, ack_pkt());
        w.flush();
        any(&msgs(&w, Rule::Retry), "between LBAD and LRTY")
    };
    let first = (0..400).find(|&o| after_lbad(o)).expect("a header packet long after LBAD is flagged");
    assert!(first > 0 && !after_lbad(first - 1));
    // calibrated: the checker measures 100 ticks (200 ns) from the start of the LBAD word, the harness's LBAD word (two 4-symbol copies plus framing) ends
    // 1 tick after that point 1 tick after the flush returned: the first flagged idle run is 99 ticks
    assert_eq!(first, 99);
}

#[test]
fn credit_overrun_starts_with_the_fifth_unacknowledged_packet() {
    for (n, bad) in [(4usize, false), (5, true)] {
        let mut w = W::new();
        w.to_u0();
        for _ in 0..n {
            w.hp(0, ack_pkt());
        }
        w.flush();
        assert_eq!(!msgs(&w, Rule::CreditOverrun).is_empty(), bad, "{n} header packets without a returned credit");
    }
}

#[test]
fn data_packet_framing_places() {
    // a payload with no header before it
    let mut w = W::new();
    w.to_u0();
    w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), false);
    w.flush();
    assert!(any(&msgs(&w, Rule::DppFollowsDph), "payload without a header"), "{:?}", msgs(&w, Rule::DppFollowsDph));
    // a data length of 1024 bytes is the maximum
    for (len, bad) in [(1024usize, false), (1025, true)] {
        let mut w = W::new();
        w.to_u0();
        let data: Vec<u8> = (0..len).map(|i| i as u8).collect();
        w.dp(0, dph(1, 0, len as u16), &data);
        w.flush();
        let m = msgs(&w, Rule::DataLength);
        assert_eq!(any(&m, "data length field"), bad, "{len} bytes: {m:?}");
    }
}

#[test]
fn link_up_and_down_belong_to_one_port_each() {
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::Lup);
    w.flush();
    assert!(any(&msgs(&w, Rule::LinkAlive), "sent by the downstream port"), "{:?}", msgs(&w, Rule::LinkAlive));
    let mut w = W::new();
    w.to_u0();
    w.lc(1, Lc::Ldn);
    w.flush();
    assert!(any(&msgs(&w, Rule::LinkAlive), "sent by the upstream port"), "{:?}", msgs(&w, Rule::LinkAlive));
}
