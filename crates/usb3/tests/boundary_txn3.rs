// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker's own timeouts (`Checker::advance`: link alive, Port Capability time, PM_LC_TIMER, ITP presence and gaps, unacknowledged header packets, the LFPS exit
//! answer), the device response time, the stream OUT / IN data packet rules and the configuration descriptor walk, at the tick edge of every constant and with every
//! condition alone. Written after the second mutation run (tools/mutate, docs/ref/usb3/mutation-report.md).
//!
//! The timeouts are evaluated at an exact tick by calling `advance` on a checker that was fed up to `base` (the first tick after the last thing the harness queued):
//! the offsets below were measured once against the harness; each moves by one tick when the constant it pins moves by one tick (the checker's scan every 64 ticks
//! is the feed path and does not take part).

mod common;

use common::W;
use usb3::Rule;
use usb3::checker::LineItem;
use usb3::code::crc32;
use usb3::hdr::*;

fn msgs(w: &W, r: Rule) -> Vec<String> {
    w.c.v.iter().filter(|x| x.rule == r).map(|x| x.msg.clone()).collect()
}

fn hit(w: &W, r: Rule, s: &str) -> bool {
    w.c.v.iter().any(|x| x.rule == r && x.msg.contains(s))
}

fn ack_pkt() -> Pkt {
    Pkt::Tp(Tp { sub: SUB_ACK, ep: 1, dir_in: true, addr: 1, ..Default::default() })
}

/// Does `advance(base + off)` of the scene `mk` report `rule` with `msg`? Pins `first` as the first flagged offset.
fn pin(mk: &dyn Fn() -> W, rule: Rule, msg: &str, first: u64) {
    let probe = |off: u64| {
        let mut w = mk();
        let base = w.t;
        w.c.advance(base + off);
        hit(&w, rule, msg)
    };
    assert!(!probe(first - 1), "{rule:?} {msg:?}: flagged one tick before offset {first}");
    assert!(probe(first), "{rule:?} {msg:?}: not flagged at offset {first}");
    assert!(probe(first + 1), "{rule:?} {msg:?}: not flagged one tick after offset {first}");
}

fn u0() -> W {
    let mut w = W::new();
    w.to_u0();
    w
}

#[test]
fn link_alive_timeout() {
    // no link command or packet for 7500 ticks (15 us) from the last activity (the advertisement)
    pin(&u0, Rule::LinkAlive, "no link command or packet", 7490);
}

#[test]
fn port_capability_timeout() {
    // 20 ms (10 000 000 ticks) from entering U0 without a Port Capability LMP
    pin(&u0, Rule::PortConfigTime, "no Port Capability LMP within 20 ms", 9_999_927);
}

#[test]
fn pm_lc_timer_timeout() {
    pin(&|| {
        let mut w = u0();
        w.lc(0, Lc::GoU1);
        w.flush();
        w
    }, Rule::PmHandshake, "no LAU / LXU within PM_LC_TIMER", 2400);
}

#[test]
fn itp_presence_and_gaps() {
    // no ITP within 250 us (125 000 ticks) + 200 ticks of entering U0
    pin(&u0, Rule::ItpInterval, "no ITP within 250 us", 125_127);
    // after an ITP, one bus interval (125 us + 8 us + 1 us) without the next
    pin(&|| {
        let mut w = u0();
        w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
        w.flush();
        w.ack(0, 0);
        w.flush();
        w
    }, Rule::ItpInterval, "ITP missing for a bus interval", 66_965);
}

/// The timeouts concern a port that is Active: with the host Active and the device still training, "no ITP" is the host's alone and an unacknowledged host packet
/// is not the device's lateness.
#[test]
fn only_the_host_is_active() {
    let mk = || {
        let mut w = W::new();
        for _ in 0..18 {
            for d in 0..2 {
                for i in 0..500 {
                    w.c.feed(d, w.t + i, LineItem::Lfps);
                }
                w.c.feed(d, w.t + 500, LineItem::Idle);
            }
            w.t += 5000;
        }
        for d in 0..2 {
            for _ in 0..common::TSEQ_SETS {
                w.tx[d].tseq();
            }
            for _ in 0..12 {
                w.tx[d].ts(false, 0);
            }
            for _ in 0..24 {
                w.tx[d].ts(true, 0);
            }
        }
        for _ in 0..24 {
            w.tx[0].idle();
        }
        w.flush();
        w.fill = [true, false];
        w
    };
    // the host's missing ITPs are reported although the device is not Active
    let mut w = mk();
    let base = w.t;
    w.c.advance(base + 60_000);
    assert!(!hit(&w, Rule::ItpInterval, "no ITP within 250 us"), "{:?}", msgs(&w, Rule::ItpInterval));
    w.c.advance(base + 200_000);
    assert!(hit(&w, Rule::ItpInterval, "no ITP within 250 us"), "{:?}", msgs(&w, Rule::ItpInterval));
    // and a gap after the host's ITP
    let mut w = mk();
    w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
    w.flush();
    let base = w.t;
    w.c.advance(base + 60_000);
    assert!(!hit(&w, Rule::ItpInterval, "ITP missing for a bus interval"), "{:?}", msgs(&w, Rule::ItpInterval));
    w.c.advance(base + 70_000);
    assert!(hit(&w, Rule::ItpInterval, "ITP missing for a bus interval"), "{:?}", msgs(&w, Rule::ItpInterval));
    // a host header packet nobody acknowledges: the device is not Active to owe it
    let mut w = mk();
    w.hp(0, ack_pkt());
    w.flush();
    let base = w.t;
    w.c.advance(base + 5000);
    assert!(!hit(&w, Rule::AckLatency, "never acknowledged"), "{:?}", msgs(&w, Rule::AckLatency));
}

#[test]
fn unacknowledged_header_packet() {
    // 2 x tDHPResponse (2540 ticks) after the packet
    let mk = || {
        let mut w = u0();
        w.hp(0, ack_pkt());
        w.flush();
        w
    };
    pin(&mk, Rule::AckLatency, "header packet never acknowledged", 2521);
    // the partner answered LBAD: the packet is not waiting for an LGOOD (and the LBAD is its own report)
    let mut w = u0();
    w.hp(0, ack_pkt());
    w.flush();
    w.lc(1, Lc::Lbad);
    w.flush();
    let base = w.t;
    w.c.advance(base + 6000);
    assert!(!hit(&w, Rule::AckLatency, "never acknowledged"), "{:?}", msgs(&w, Rule::AckLatency));
}

#[test]
fn lfps_exit_answer_timeout() {
    let mk = |go: Lc| {
        move || {
            let mut w = u0();
            w.lc(0, go);
            w.flush();
            w.lc(1, Lc::Lau);
            w.flush();
            w.fill = [false; 2];
            w.lc(0, Lc::Lpma);
            w.flush();
            w.run(200);
            let t0 = w.t;
            w.c.feed(0, t0, LineItem::Lfps);
            w.c.feed(0, t0 + 100, LineItem::Idle);
            w.t = t0 + 100;
            w
        }
    };
    pin(&mk(Lc::GoU1), Rule::ExitResponse, "no LFPS answer", 999_901);
    pin(&mk(Lc::GoU3), Rule::ExitResponse, "no LFPS answer", 4_999_901);
}

/// A device response more than 400 ns (200 ticks) after the end of the host request that it answers.
#[test]
fn device_response_time() {
    let run = |gap: u64| {
        let mut w = u0();
        let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, ..Default::default() }));
        w.ack(0, s);
        w.flush();
        w.run(gap);
        w.dp(1, Dph { addr: 1, ep: 1, dir_in: true, seq: 0, eob: true, len: 4, ..Default::default() }, &[1, 2, 3, 4]);
        w.flush();
        hit(&w, Rule::ResponseTime, "device response")
    };
    assert!(!run(0) && !run(163) && run(164) && run(165));
}

// ---------------------------------------------------------------- stream OUT / IN data packets

fn cfg(w: &mut W) {
    w.c.cfg.stream_eps = 1 << 2;
    w.c.cfg.stream_out_eps = 1 << 5;
    w.c.cfg.iso_eps = 1 << 3;
    w.c.cfg.iso_out_eps = 1 << 4;
    w.c.cfg.iso_mps = 64;
}

fn so_dp(w: &mut W, seq: u8, sid: u16, len: usize, pp: bool) {
    let s = w.dp(0, Dph { addr: 1, ep: 5, seq, len: len as u16, pp, sid, ..Default::default() }, &vec![3; len]);
    w.ack(0, s);
    w.flush();
}

fn so_tp(w: &mut W, sub: u8, sid: u16, seq: u8, nump: u8, rty: bool) {
    let s = w.hp(1, Pkt::Tp(Tp { sub, addr: 1, ep: 5, dir_in: false, seq, nump, rty, sid, ..Default::default() }));
    w.ack(1, s);
    w.flush();
}

/// Primed and with Stream 1 moving data (one data packet of sequence 0, PP 1, not yet acknowledged).
fn so_moving() -> W {
    let mut w = W::new();
    cfg(&mut w);
    w.to_u0();
    so_dp(&mut w, 0, SID_PRIME, 0, false);
    so_tp(&mut w, SUB_NRDY, SID_PRIME, 0, 0, false);
    so_tp(&mut w, SUB_ERDY, 1, 0, 1, false);
    so_dp(&mut w, 0, 1, 8, true);
    w
}

#[test]
fn stream_out_data_packet_fields() {
    let prime = |sid: u16, len: usize, pp: bool| {
        let mut w = W::new();
        cfg(&mut w);
        w.to_u0();
        so_dp(&mut w, 0, sid, len, pp);
        w
    };
    // DP(Prime) and DP(NoStream): zero length and PP 0, each condition alone, each in its own words
    for (sid, name) in [(SID_PRIME, "Prime"), (SID_NOSTREAM, "NoStream")] {
        assert!(!hit(&prime(sid, 0, false), Rule::StreamOutFields, "DP("), "DP({name}) clean");
        assert!(hit(&prime(sid, 4, false), Rule::StreamOutFields, &format!("DP({name}) with 4 data bytes and PP false")), "DP({name}) with data");
        assert!(hit(&prime(sid, 0, true), Rule::StreamOutFields, &format!("DP({name}) with 0 data bytes and PP true")), "DP({name}) with PP");
        assert!(hit(&prime(sid, 4, true), Rule::StreamOutFields, &format!("DP({name}) with 4 data bytes and PP true")), "DP({name}) with both");
    }
    // Stream ID 0 is not a stream
    let w = prime(0, 4, false);
    assert!(hit(&w, Rule::StreamId, "on stream OUT endpoint"), "{:?}", msgs(&w, Rule::StreamId));
    let w = prime(1, 4, false);
    assert!(!hit(&w, Rule::StreamId, "on stream OUT endpoint"));
    // an ERDY with Stream ID 0 on the OUT stream endpoint
    let mut w = W::new();
    cfg(&mut w);
    w.to_u0();
    so_tp(&mut w, SUB_ERDY, 0, 0, 1, false);
    assert!(hit(&w, Rule::StreamId, "ERDY with Stream ID 0000 on stream OUT endpoint"), "{:?}", msgs(&w, Rule::StreamId));
}

#[test]
fn stream_out_acks() {
    // one ACK per data packet: the second has nothing to acknowledge
    let mut w = so_moving();
    so_tp(&mut w, SUB_ACK, 1, 1, 1, false);
    assert!(!hit(&w, Rule::StreamOutState, "no data packet to acknowledge"), "{:?}", msgs(&w, Rule::StreamOutState));
    so_tp(&mut w, SUB_ACK, 1, 2, 1, false);
    assert!(hit(&w, Rule::StreamOutState, "no data packet to acknowledge"), "{:?}", msgs(&w, Rule::StreamOutState));
    // the sequence number after the packet (0) is 1
    for (seq, bad) in [(1u8, false), (2, true), (0, true), (31, true)] {
        let mut w = so_moving();
        so_tp(&mut w, SUB_ACK, 1, seq, 1, false);
        assert_eq!(hit(&w, Rule::StreamOutFields, "ACK sequence number"), bad, "ACK seq {seq}");
    }
    // ACK with Retry: NumP > 0 and the sequence number of the packet itself, each alone
    for (seq, nump, bad) in [(0u8, 1u8, false), (0, 0, true), (3, 1, true), (3, 0, true)] {
        let mut w = so_moving();
        so_tp(&mut w, SUB_ACK, 1, seq, nump, true);
        assert_eq!(hit(&w, Rule::StreamOutFields, "ACK with Retry"), bad, "retry ACK seq {seq} NumP {nump}");
    }
}

#[test]
fn isochronous_out_interval_still_open() {
    let mut w = W::new();
    cfg(&mut w);
    w.to_u0();
    let s = w.dp(0, Dph { addr: 1, ep: 4, seq: 0, eob: false, len: 64, ..Default::default() }, &[0; 64]);
    w.ack(0, s);
    // a second interval begins (sequence 0) before the first was closed by a packet with LPF 1
    let s = w.dp(0, Dph { addr: 1, ep: 4, seq: 0, eob: true, len: 64, ..Default::default() }, &[0; 64]);
    w.ack(0, s);
    w.flush();
    assert!(hit(&w, Rule::IsoOutLpf, "was not closed by a data packet with LPF 1"), "{:?}", msgs(&w, Rule::IsoOutLpf));
}

#[test]
fn stream_id_of_in_data_packets() {
    let dev_dp = |ep: u8, sid: u16| {
        let mut w = W::new();
        cfg(&mut w);
        w.to_u0();
        let s = w.dp(1, Dph { addr: 1, ep, dir_in: true, seq: 0, eob: true, len: 4, sid, ..Default::default() }, &[1, 2, 3, 4]);
        w.ack(1, s);
        w.flush();
        w
    };
    // a stream endpoint: Stream ID 0 is invalid
    assert!(hit(&dev_dp(2, 0), Rule::StreamId, "on stream endpoint"));
    assert!(!hit(&dev_dp(2, 1), Rule::StreamId, "on stream endpoint"));
    // an endpoint without streams: the Stream ID is 0
    assert!(hit(&dev_dp(1, 5), Rule::StreamId, "an endpoint without streams"));
    assert!(!hit(&dev_dp(1, 0), Rule::StreamId, "an endpoint without streams"));
}

// ---------------------------------------------------------------- configuration descriptor walk, second part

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

const IFACE: [u8; 9] = [9, 4, 0, 0, 1, 0xff, 0, 0, 0];
const EP: [u8; 7] = [7, 5, 0x81, 2, 0, 4, 0];
const COMP: [u8; 6] = [6, 0x30, 0, 0, 0, 0];

/// A configuration set from `parts` (descriptors in order); bNumInterfaces and wTotalLength are filled in, `ifs` is the number of interfaces declared.
fn set(ifs: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut v = vec![9, 2, 0, 0, ifs, 1, 0, 0xc0, 0x32];
    for p in parts {
        v.extend_from_slice(p);
    }
    let n = v.len() as u16;
    v[2..4].copy_from_slice(&n.to_le_bytes());
    v
}

fn read(d: &[u8]) -> W {
    let mut w = W::new();
    w.to_u0();
    cfg_read(&mut w, 255, d);
    w
}

#[test]
fn descriptor_walk_places() {
    // the baseline: one interface with one endpoint and its companion
    let good = set(1, &[&IFACE, &EP, &COMP]);
    let w = read(&good);
    for r in [Rule::DescTotalLength, Rule::DescNumInterfaces, Rule::DescNumEndpoints, Rule::DescCompanion, Rule::DescEpSize] {
        assert!(msgs(&w, r).is_empty(), "{r:?}: {:?}", msgs(&w, r));
    }
    // bNumEndpoints is judged for an interface descriptor of nine bytes or more, and only for one: an eight byte "interface" and a long descriptor of another type are not
    let short_iface: [u8; 8] = [8, 4, 1, 0, 7, 0xff, 0, 0];
    let w = read(&set(1, &[&IFACE, &EP, &COMP, &short_iface]));
    assert!(msgs(&w, Rule::DescNumEndpoints).is_empty(), "{:?}", msgs(&w, Rule::DescNumEndpoints));
    let vendor: [u8; 12] = [12, 0x24, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0];
    let w = read(&set(1, &[&IFACE, &EP, &COMP, &vendor]));
    assert!(msgs(&w, Rule::DescNumEndpoints).is_empty(), "{:?}", msgs(&w, Rule::DescNumEndpoints));
    // the endpoints counted for an interface stop at the next interface descriptor
    let iface1: [u8; 9] = [9, 4, 1, 0, 1, 0xff, 0, 0, 0];
    let ep2: [u8; 7] = [7, 5, 0x82, 2, 0, 4, 0];
    let w = read(&set(2, &[&IFACE, &EP, &COMP, &iface1, &ep2, &COMP]));
    assert!(msgs(&w, Rule::DescNumEndpoints).is_empty(), "{:?}", msgs(&w, Rule::DescNumEndpoints));
    // an interface that declares two endpoints and has one
    let mut bad_if = IFACE;
    bad_if[4] = 2;
    let w = read(&set(1, &[&bad_if, &EP, &COMP]));
    assert!(hit(&w, Rule::DescNumEndpoints, "bNumEndpoints 2 but 1"), "{:?}", msgs(&w, Rule::DescNumEndpoints));
    // the same set read with wLength = wTotalLength: the data stage fills wLength, the end of the set is the host's cut, not the device's, so the shortfall at the tail
    // is a wTotalLength that is too small (U3-D1) and no count error (the defect of the RTL's +FAULT=51 behind the xHC, which reads wTotalLength bytes)
    let d = set(1, &[&bad_if, &EP, &COMP]);
    let mut w = W::new();
    w.to_u0();
    cfg_read(&mut w, d.len() as u16, &d);
    assert!(hit(&w, Rule::DescTotalLength, "ends the set after 1 of the 2 endpoint descriptors"), "{:?}", msgs(&w, Rule::DescTotalLength));
    assert!(msgs(&w, Rule::DescNumEndpoints).is_empty(), "{:?}", msgs(&w, Rule::DescNumEndpoints));
    // an endpoint followed by a six byte descriptor that is not a companion, and by a companion of the wrong length
    let six: [u8; 6] = [6, 0x24, 0, 0, 0, 0];
    let w = read(&set(1, &[&IFACE, &EP, &six]));
    assert!(hit(&w, Rule::DescCompanion, "is not followed by an Endpoint Companion"), "{:?}", msgs(&w, Rule::DescCompanion));
    let long_comp: [u8; 7] = [7, 0x30, 0, 0, 0, 0, 0];
    let w = read(&set(1, &[&IFACE, &EP, &long_comp]));
    assert!(hit(&w, Rule::DescCompanion, "is not followed by an Endpoint Companion"), "{:?}", msgs(&w, Rule::DescCompanion));
    // a companion that does not follow an endpoint descriptor; descriptor types next to 0x30 are not companions
    let w = read(&set(1, &[&IFACE, &COMP]));
    assert!(hit(&w, Rule::DescCompanion, "does not follow an endpoint descriptor"), "{:?}", msgs(&w, Rule::DescCompanion));
    for ty in [0x2fu8, 0x31] {
        let other: [u8; 6] = [6, ty, 0, 0, 0, 0];
        let w = read(&set(1, &[&IFACE, &other]));
        assert!(!hit(&w, Rule::DescCompanion, "does not follow an endpoint descriptor"), "type {ty:#x}: {:?}", msgs(&w, Rule::DescCompanion));
    }
    // the endpoint size rule (Table 9-24) looks at endpoint descriptors of seven bytes or more and nothing else: an isochronous 64 byte endpoint is wrong
    let bad_ep: [u8; 7] = [7, 5, 0x82, 1, 64, 0, 0];
    let burst1: [u8; 6] = [6, 0x30, 1, 0, 0, 0];
    let w = read(&set(1, &[&IFACE, &bad_ep, &burst1]));
    assert!(!msgs(&w, Rule::DescEpSize).is_empty(), "an isochronous endpoint of 64 bytes with burst 1 is not a Table 9-24 size");
    let short_ep: [u8; 6] = [6, 5, 0x82, 1, 64, 0];
    let w = read(&set(1, &[&IFACE, &short_ep, &burst1]));
    assert!(msgs(&w, Rule::DescEpSize).is_empty(), "{:?}", msgs(&w, Rule::DescEpSize));
    let not_ep: [u8; 7] = [7, 0x24, 0x82, 1, 64, 0, 0];
    let w = read(&set(1, &[&IFACE, &not_ep, &burst1]));
    assert!(msgs(&w, Rule::DescEpSize).is_empty(), "{:?}", msgs(&w, Rule::DescEpSize));
    let _ = crc32(&[]);
}

/// The device's answer is measured where it is first sent (Table 8-36: "between device reception of the last framing symbol" of the request "and the first framing
/// symbol" of the response), also when its header arrives with a bad CRC-16; the retransmission after LBAD / LRTY (7.2.4.1.12) is link layer recovery and is not
/// measured against the request again (the pins of the xHC's SuperSpeed link with the RTL's +FAULT=1 showed U3-X6 next to U3-K1).
#[test]
fn a_corrupt_answer_is_measured_where_it_is_sent() {
    let run = |first_delay: u64, retry_delay: u64| {
        let mut w = W::new();
        w.to_u0();
        let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_STATUS, addr: 1, ep: 0, ..Default::default() }));
        w.ack(0, s);
        w.flush();
        w.run(first_delay);
        let mut b = hp_bytes(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }).to_dw(), Lcw::default());
        b[12] ^= 0xff;
        w.tx[1].hp(&b);
        w.flush();
        w.run(retry_delay);
        let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
        w.ack(1, s);
        w.end();
        w
    };
    // in time, retried late: the corrupt header is the answer, the retry is not measured
    let w = run(0, 600);
    assert!(hit(&w, Rule::Crc16, "CRC-16"), "{:?}", msgs(&w, Rule::Crc16));
    assert!(msgs(&w, Rule::ResponseTime).is_empty(), "{:?}", msgs(&w, Rule::ResponseTime));
    // the corrupt header itself is late: measured
    let w = run(600, 0);
    assert!(!msgs(&w, Rule::ResponseTime).is_empty());
}
