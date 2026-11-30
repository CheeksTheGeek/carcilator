// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Stream (bulk IN endpoint 2) and configuration-descriptor rules of the USB 3 checker, each condition of a compound test alone and each reporting place by its
//! message. Written after the second mutation run (tools/mutate, docs/ref/usb3/mutation-report.md).

mod common;

use common::W;
use usb3::Rule;
use usb3::hdr::*;

fn msgs(w: &W, r: Rule) -> Vec<String> {
    w.c.v.iter().filter(|x| x.rule == r).map(|x| x.msg.clone()).collect()
}

fn hit(w: &W, r: Rule, s: &str) -> bool {
    w.c.v.iter().any(|x| x.rule == r && x.msg.contains(s))
}

fn cfg(w: &mut W) {
    w.c.cfg.stream_eps = 1 << 2;
    w.c.cfg.stream_out_eps = 1 << 5;
    w.c.cfg.iso_eps = 1 << 3;
    w.c.cfg.iso_out_eps = 1 << 4;
    w.c.cfg.iso_mps = 64;
}

fn host_ack(w: &mut W, sid: u16, nump: u8, pp: bool) {
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 2, dir_in: true, nump, pp, sid, ..Default::default() }));
    w.ack(0, s);
}

fn dev_erdy(w: &mut W, sid: u16, nump: u8) {
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ERDY, addr: 1, ep: 2, dir_in: true, nump, sid, ..Default::default() }));
    w.ack(1, s);
}

#[test]
fn ack_prime_nostream_and_stream_fields() {
    let fresh = || {
        let mut w = W::new();
        cfg(&mut w);
        w.to_u0();
        w
    };
    // ACK(Prime): NumP > 0 and PP 0
    for (nump, pp, bad) in [(1u8, false, false), (0, false, true), (1, true, true), (0, true, true)] {
        let mut w = fresh();
        host_ack(&mut w, SID_PRIME, nump, pp);
        w.flush();
        assert_eq!(hit(&w, Rule::PrimeAck, "ACK(Prime)"), bad, "NumP {nump} PP {pp}");
    }
    // ACK(NoStream): NumP 0 and PP 0 (it answers a proposal; the state is its own rule)
    for (nump, pp, bad) in [(0u8, false, false), (1, false, true), (0, true, true), (1, true, true)] {
        let mut w = fresh();
        host_ack(&mut w, SID_NOSTREAM, nump, pp);
        w.flush();
        assert_eq!(hit(&w, Rule::PrimeAck, "ACK(NoStream)"), bad, "NumP {nump} PP {pp}");
    }
    // an ACK of Stream 1 with data requested must carry PP 1
    for (pp, bad) in [(true, false), (false, true)] {
        let mut w = fresh();
        host_ack(&mut w, 1, 2, pp);
        w.flush();
        assert_eq!(hit(&w, Rule::PrimeAck, "ACK(Stream 1) with NumP 2 and PP 0"), bad, "PP {pp}");
    }
    // a Stream ID that is none of the three kinds
    let mut w = fresh();
    host_ack(&mut w, 0, 1, true);
    w.flush();
    assert!(hit(&w, Rule::StreamId, "ACK TP with Stream ID"), "{:?}", msgs(&w, Rule::StreamId));
    let mut w = fresh();
    host_ack(&mut w, 1, 1, true);
    w.flush();
    assert!(msgs(&w, Rule::StreamId).is_empty());
}

#[test]
fn erdy_of_a_stream_each_condition_alone() {
    let fresh = || {
        let mut w = W::new();
        cfg(&mut w);
        w.to_u0();
        // prime the endpoint: ACK(Prime), NRDY(Prime) leave it Idle
        host_ack(&mut w, SID_PRIME, 1, false);
        let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 2, dir_in: true, sid: SID_PRIME, ..Default::default() }));
        w.ack(1, s);
        w
    };
    // clean: Idle, NumP > 0
    let mut w = fresh();
    dev_erdy(&mut w, 1, 1);
    w.flush();
    assert!(msgs(&w, Rule::StreamState).is_empty() && msgs(&w, Rule::StreamId).is_empty(), "{:?}", msgs(&w, Rule::StreamState));
    // NumP 0 alone
    let mut w = fresh();
    dev_erdy(&mut w, 1, 0);
    w.flush();
    assert!(hit(&w, Rule::StreamState, "ERDY(Stream 1, NumP 0)"), "{:?}", msgs(&w, Rule::StreamState));
    // not Idle alone: a stream is moving data
    let mut w = fresh();
    host_ack(&mut w, 1, 2, true);
    dev_erdy(&mut w, 1, 1);
    w.flush();
    assert!(hit(&w, Rule::StreamState, "ERDY(Stream 1, NumP 1) in Move"), "{:?}", msgs(&w, Rule::StreamState));
    // an invalid Stream ID
    let mut w = fresh();
    dev_erdy(&mut w, 0, 1);
    w.flush();
    assert!(hit(&w, Rule::StreamId, "ERDY with Stream ID"), "{:?}", msgs(&w, Rule::StreamId));
    // an ACK in a state that does not allow it
    let mut w = fresh();
    host_ack(&mut w, SID_NOSTREAM, 0, false);
    w.flush();
    assert!(hit(&w, Rule::StreamState, "ACK(NoStream) in"), "{:?}", msgs(&w, Rule::StreamState));
}

// ---------------------------------------------------------------- GET_DESCRIPTOR(Configuration) walk

fn cfg_read(w: &mut W, wlen: u16, data: &[u8]) {
    let mut st = [0x80u8, 6, 0, 2, 0, 0, 0, 0];
    st[6..8].copy_from_slice(&wlen.to_le_bytes());
    let d = |ep: u8, seq: u8, len: u16| Dph { addr: 1, ep, seq, len, ..Default::default() };
    let s = w.dp(0, Dph { setup: true, ..d(0, 0, 8) }, &st);
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 0, nump: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.dp(1, d(0, 0, data.len() as u16), data);
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_STATUS, addr: 1, ep: 0, dir_in: false, ..Default::default() }));
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, ..Default::default() }));
    w.ack(1, s);
    w.flush();
}

/// One interface, one bulk endpoint with its companion, then `tail` (further descriptors the walk only measures); wTotalLength is set to the whole.
fn cfg_set(tail: &[u8]) -> Vec<u8> {
    let mut v = vec![9, 2, 0, 0, 1, 1, 0, 0xc0, 0x32, 9, 4, 0, 0, 1, 0xff, 0, 0, 0];
    v.extend_from_slice(&[7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 0, 0, 0, 0]);
    v.extend_from_slice(tail);
    let n = v.len() as u16;
    v[2..4].copy_from_slice(&n.to_le_bytes());
    v
}

#[test]
fn descriptor_lengths_in_the_walk() {
    let run = |tail: &[u8]| {
        let mut w = W::new();
        w.to_u0();
        cfg_read(&mut w, 255, &cfg_set(tail));
        w
    };
    // clean: no tail, a two byte descriptor (the smallest legal bLength), a longer one that ends exactly at wTotalLength
    for tail in [&[][..], &[2, 0x24][..], &[3, 0x24, 0][..], &[2, 0x24, 2, 0x24][..]] {
        let w = run(tail);
        assert!(msgs(&w, Rule::DescTotalLength).is_empty(), "{tail:?}: {:?}", msgs(&w, Rule::DescTotalLength));
    }
    // bLength 1 and 0: shorter than a descriptor header
    for tail in [&[1u8][..], &[1, 0x24][..], &[0, 0x24][..]] {
        let w = run(tail);
        assert!(hit(&w, Rule::DescTotalLength, "has bLength"), "{tail:?}: {:?}", msgs(&w, Rule::DescTotalLength));
    }
    // a descriptor that runs past the end of the set (one byte too long, and much too long)
    for tail in [&[4u8, 0x24, 0][..], &[9, 0x24][..]] {
        let w = run(tail);
        assert!(hit(&w, Rule::DescTotalLength, "has bLength"), "{tail:?}: {:?}", msgs(&w, Rule::DescTotalLength));
    }
}
