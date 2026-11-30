// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The link-command timing and the transaction layer of the USB 3 Gen 1 line checker at the picosecond (here: tick) edge of every limit: the power-management
//! handshake windows, the acknowledgement latency, the ITP interval, the response time, plus the places of the rules that report at several (advertisement, LMP,
//! device notification, TP / DP directions, SETUP, Hot Reset address, isochronous and stream endpoints). Written after the second mutation run (tools/mutate,
//! docs/ref/usb3/mutation-report.md). The idle gaps are placed with `W::run` between a queued packet and the next one; the first flagged gap is the pinned constant
//! (the checker measures from the start of a command / packet to the start of the next, and the harness's command words are what they are: each constant below was
//! measured once against the harness and moves by one tick when the limit it pins moves by one tick).

mod common;

use common::W;
use usb3::Rule;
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

fn tp(sub: u8, ep: u8, dir_in: bool) -> Pkt {
    Pkt::Tp(Tp { sub, addr: 1, ep, dir_in, ..Default::default() })
}

/// An isochronous endpoint (3, MaxPacketSize 64, isochronous OUT 4) and a stream endpoint (2, OUT 5), as the harness of `negatives.rs` declares them.
fn iso_stream_cfg(w: &mut W) {
    w.c.cfg.stream_eps = 1 << 2;
    w.c.cfg.stream_out_eps = 1 << 5;
    w.c.cfg.iso_eps = 1 << 3;
    w.c.cfg.iso_out_eps = 1 << 4;
    w.c.cfg.iso_mps = 64;
}

// ---------------------------------------------------------------- power management

/// LAU and LXU answer an LGO_Ux within PM_LC_TIMER (4 us = 2000 ticks of 2 ns), measured from the end of the LGO to the start of the answer.
#[test]
fn lau_and_lxu_windows() {
    for (lc, name) in [(Lc::Lau, "LAU"), (Lc::Lxu, "LXU")] {
        for (gap, bad) in [(1998u64, false), (1999, false), (2000, true), (2001, true)] {
            let mut w = W::new();
            w.to_u0();
            w.lc(0, Lc::GoU1);
            w.flush();
            w.run(gap);
            w.lc(1, lc);
            w.flush();
            assert_eq!(hit(&w, Rule::PmHandshake, &format!("{name} ")) && hit(&w, Rule::PmHandshake, "ns after LGO_Ux"), bad, "{name} after a gap of {gap} ticks: {:?}", msgs(&w, Rule::PmHandshake));
        }
    }
}

/// An upstream port does not reject U3 with LXU; LGO_U3 itself is the downstream port's.
#[test]
fn lxu_in_answer_to_lgo_u3() {
    let w = |go: Lc, by: usize, answer: Lc, from: usize| {
        let mut w = W::new();
        w.to_u0();
        w.lc(by, go);
        w.flush();
        w.lc(from, answer);
        w.flush();
        w
    };
    assert!(hit(&w(Lc::GoU3, 0, Lc::Lxu, 1), Rule::U3Entry, "LXU in answer to LGO_U3"));
    assert!(!hit(&w(Lc::GoU1, 0, Lc::Lxu, 1), Rule::U3Entry, "LXU in answer to LGO_U3"));
    assert!(!hit(&w(Lc::GoU2, 0, Lc::Lxu, 1), Rule::U3Entry, "LXU in answer to LGO_U3"));
    // the device's own LGO_U3 is flagged for its direction; the host's LXU to it is not the device rejecting U3
    let x = w(Lc::GoU3, 1, Lc::Lxu, 0);
    assert!(hit(&x, Rule::U3Entry, "LGO_U3 sent by the upstream port"));
    assert!(!hit(&x, Rule::U3Entry, "LXU in answer to LGO_U3"));
}

#[test]
fn lpma_needs_a_lau() {
    // nothing requested
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::Lpma);
    w.flush();
    assert!(hit(&w, Rule::PmHandshake, "LPMA without LAU"), "{:?}", msgs(&w, Rule::PmHandshake));
    // the host requested, the device sends LPMA instead of LAU: the request is open on the other side, so this report is not the one made
    let mut w = W::new();
    w.to_u0();
    w.lc(0, Lc::GoU1);
    w.flush();
    w.lc(1, Lc::Lpma);
    w.flush();
    assert!(!hit(&w, Rule::PmHandshake, "LPMA without LAU"), "{:?}", msgs(&w, Rule::PmHandshake));
}

// ---------------------------------------------------------------- advertisement, acknowledgement

#[test]
fn advertisement_places() {
    // the first LGOOD after entering U0 carries the highest sequence number (7)
    for (n, bad) in [(7u8, false), (6, true), (0, true)] {
        let mut w = W::new();
        w.to_idle();
        w.lc(0, Lc::Good(n));
        w.flush();
        assert_eq!(hit(&w, Rule::Advertisement, "first LGOOD after entering U0"), bad, "first LGOOD_{n}");
    }
    // a credit before the LGOOD
    let mut w = W::new();
    w.to_idle();
    w.lc(0, Lc::Lcrd(0));
    w.flush();
    assert!(hit(&w, Rule::Advertisement, "before the LGOOD advertisement"), "{:?}", msgs(&w, Rule::Advertisement));
    let mut w = W::new();
    w.to_idle();
    w.lc(0, Lc::Good(7));
    w.lc(0, Lc::Lcrd(0));
    w.flush();
    assert!(!hit(&w, Rule::Advertisement, "before the LGOOD advertisement"));
}

/// LGOOD_n names the oldest unacknowledged packet and the one after the last LGOOD: either wrong is a violation, and so is each alone.
#[test]
fn ack_sequence_each_condition_alone() {
    // wrong against the expected number only: the partner's oldest unacknowledged packet is 0, the advertisement named 5 (so 6 is due), LGOOD_0 follows
    let mut w = W::new();
    w.to_idle();
    w.hp(0, ack_pkt());
    w.flush();
    w.lc(1, Lc::Good(5));
    w.flush();
    w.lc(1, Lc::Good(0));
    w.flush();
    assert!(hit(&w, Rule::AckSeq, "LGOOD_0"), "{:?}", msgs(&w, Rule::AckSeq));
    // wrong against the oldest only: the expected number is met but the packet it names is not the oldest
    let mut w = W::new();
    w.to_u0();
    w.hp(0, ack_pkt());
    w.hp(0, ack_pkt());
    w.flush();
    w.lc(1, Lc::Good(1));
    w.flush();
    assert!(hit(&w, Rule::AckSeq, "LGOOD_1"), "{:?}", msgs(&w, Rule::AckSeq));
    // right
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(0, ack_pkt());
    w.ack(0, s);
    w.flush();
    assert!(msgs(&w, Rule::AckSeq).is_empty());
}

/// LGOOD / LBAD within tDHPResponse of the header packet (1270 ticks = 2540 ns), measured from the start of the packet to the start of the command.
#[test]
fn ack_latency_edges() {
    for (lc, name) in [(Lc::Good(0), "LGOOD"), (Lc::Lbad, "LBAD")] {
        for (gap, bad) in [(1269u64, false), (1270, false), (1271, true), (1272, true)] {
            let mut w = W::new();
            w.to_u0();
            w.hp(0, ack_pkt());
            w.run(gap);
            w.lc(1, lc);
            w.flush();
            let got = w.c.v.iter().any(|x| x.rule == Rule::AckLatency && x.msg.starts_with(name) && x.msg.contains("ns after the header packet"));
            assert_eq!(got, bad, "{name} {gap} ticks after the header packet: {:?}", msgs(&w, Rule::AckLatency));
        }
    }
}

// ---------------------------------------------------------------- ITP, notification, directions

fn itp_gap(dt: u64) -> W {
    let mut w = W::new();
    w.to_u0();
    let a = w.t;
    w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
    w.flush();
    w.ack(0, 0);
    w.flush();
    let el = w.t - a;
    w.run(dt - el);
    assert_eq!(w.t - a, dt);
    w.hp(0, Pkt::Itp { ts: 2, corr: 0 });
    w.flush();
    w
}

/// ITPs every 125 us (62500 ticks) with 4000 ticks (8 us) either way.
#[test]
fn itp_interval_window() {
    for (dt, bad) in [(58499u64, true), (58500, false), (62500, false), (66500, false), (66501, true), (66502, true)] {
        let w = itp_gap(dt);
        assert_eq!(hit(&w, Rule::ItpInterval, "us after the previous one"), bad, "ITPs {dt} ticks apart: {:?}", msgs(&w, Rule::ItpInterval));
    }
}

#[test]
fn itp_from_a_device() {
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(1, Pkt::Itp { ts: 1, corr: 0 });
    w.ack(1, s);
    w.flush();
    assert!(hit(&w, Rule::TpDirection, "isochronous timestamp packet from a device"), "{:?}", msgs(&w, Rule::TpDirection));
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
    w.ack(0, s);
    w.flush();
    assert!(!hit(&w, Rule::TpDirection, "isochronous timestamp packet"));
}

#[test]
fn device_notification_types_and_payloads() {
    let note = |ntype: u8, dnp: u16| {
        let mut w = W::new();
        w.to_u0();
        let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: 1, ntype, dnp, ..Default::default() }));
        w.ack(1, s);
        w.flush();
        hit(&w, Rule::FunctionWake, "device notification type")
    };
    // the types FUNCTION_WAKE .. SUBLINK_SPEED are 1..=5
    for (t, bad) in [(0u8, true), (1, false), (2, false), (3, false), (4, false), (5, false), (6, true), (15, true)] {
        assert_eq!(note(t, 0), bad, "type {t}");
    }
    // the FUNCTION_WAKE payload is the interface number: eight bits; no other type has that restriction
    assert!(!note(NOTIF_FUNCTION_WAKE, 0x0ff) && !note(NOTIF_FUNCTION_WAKE, 0x080));
    assert!(note(NOTIF_FUNCTION_WAKE, 0x100) && note(NOTIF_FUNCTION_WAKE, 0x200) && note(NOTIF_FUNCTION_WAKE, 0xfff));
    for t in [NOTIF_LTM, NOTIF_BUS_INTERVAL_ADJUSTMENT, NOTIF_HOST_ROLE_REQUEST, NOTIF_SUBLINK_SPEED] {
        assert!(!note(t, 0x100) && !note(t, 0x300) && !note(t, 0xfff), "type {t} with a wide payload");
    }
    // without the Function Remote Wake enable a FUNCTION_WAKE is its own report
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: 1, ntype: NOTIF_FUNCTION_WAKE, dnp: 1, ..Default::default() }));
    w.ack(1, s);
    w.flush();
    assert!(hit(&w, Rule::FunctionWake, "FUNCTION_WAKE although function remote wake was not enabled"));
    assert!(!hit(&w, Rule::FunctionWake, "device notification type"));
}

#[test]
fn tp_directions_one_alone() {
    let run = |dir: usize, p: Pkt| {
        let mut w = W::new();
        w.to_u0();
        let s = w.hp(dir, p);
        w.ack(dir, s);
        w.flush();
        hit(&w, Rule::TpDirection, "TP sub-type")
    };
    // host-only sub-types from a device, device-only from the host (endpoint 1: the endpoint-0 clause is not what reports them)
    for sub in [SUB_STATUS, SUB_PING] {
        assert!(run(1, tp(sub, 1, true)), "sub-type {sub} from the device");
        assert!(!run(0, tp(sub, 1, true)), "sub-type {sub} from the host");
    }
    for sub in [SUB_NRDY, SUB_ERDY, SUB_STALL, SUB_PINGRESP] {
        assert!(run(0, tp(sub, 1, true)), "sub-type {sub} from the host");
        assert!(!run(1, tp(sub, 1, true)), "sub-type {sub} from the device");
    }
    // endpoint 0 has no IN direction for a handshake
    for sub in [SUB_ACK, SUB_STATUS, SUB_NRDY, SUB_ERDY, SUB_STALL] {
        assert!(run(if matches!(sub, SUB_STATUS) { 0 } else { 1 }, tp(sub, 0, true)), "sub-type {sub} on endpoint 0 with direction IN");
    }
    assert!(!run(1, tp(SUB_ACK, 0, false)));
}

#[test]
fn data_packet_setup_and_control_direction() {
    // a device cannot send a SETUP
    let mut w = W::new();
    w.to_u0();
    let s = w.dp(1, Dph { addr: 1, ep: 0, setup: true, seq: 0, len: 8, ..Default::default() }, &[0; 8]);
    w.ack(1, s);
    w.flush();
    assert!(hit(&w, Rule::TpDirection, "Setup bit set by a device"), "{:?}", msgs(&w, Rule::TpDirection));
    // the host's SETUP is not that
    let mut w = W::new();
    w.to_u0();
    let s = w.dp(0, Dph { addr: 1, ep: 0, setup: true, seq: 0, len: 8, ..Default::default() }, &[0; 8]);
    w.ack(0, s);
    w.flush();
    assert!(!hit(&w, Rule::TpDirection, "Setup bit set by a device"));
    assert!(msgs(&w, Rule::SetupPacket).is_empty(), "{:?}", msgs(&w, Rule::SetupPacket));
    // endpoint 0 data in the IN direction is not a control endpoint packet
    let mut w = W::new();
    w.to_u0();
    let s = w.dp(0, Dph { addr: 1, ep: 0, dir_in: true, seq: 0, len: 4, ..Default::default() }, &[1, 2, 3, 4]);
    w.ack(0, s);
    w.flush();
    assert!(hit(&w, Rule::TpDirection, "control endpoint packet with direction 1"), "{:?}", msgs(&w, Rule::TpDirection));
}

/// A SETUP data packet is endpoint 0, direction OUT, sequence 0, eight bytes; each field alone is enough.
#[test]
fn setup_packet_fields_each_alone() {
    let setup = |ep: u8, dir_in: bool, seq: u8, len: usize| {
        let mut w = W::new();
        w.to_u0();
        let s = w.dp(0, Dph { addr: 1, ep, dir_in, setup: true, seq, len: len as u16, ..Default::default() }, &vec![0; len]);
        w.ack(0, s);
        w.flush();
        hit(&w, Rule::SetupPacket, "SETUP data packet")
    };
    assert!(!setup(0, false, 0, 8));
    assert!(setup(1, false, 0, 8), "endpoint 1");
    assert!(setup(0, true, 0, 8), "direction IN");
    assert!(setup(0, false, 1, 8), "sequence 1");
    assert!(setup(0, false, 0, 4), "four bytes");
    assert!(setup(0, false, 0, 9), "nine bytes");
}

// ---------------------------------------------------------------- response time, Hot Reset address

/// A device data packet answered by the host's ACK TP within 3 us (1500 ticks) of the data packet's last symbol; a TP that is not an ACK is not that answer.
#[test]
fn host_ack_response_time() {
    let run = |gap: u64, p: Pkt| {
        let mut w = W::new();
        w.to_u0();
        let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, ..Default::default() }));
        w.ack(0, s);
        let dp = Dph { addr: 1, ep: 1, dir_in: true, seq: 0, eob: true, len: 4, ..Default::default() };
        w.dp(1, dp, &[1, 2, 3, 4]);
        w.flush();
        w.run(gap);
        w.hp(0, p);
        w.flush();
        hit(&w, Rule::ResponseTime, "host ACK")
    };
    let a = |seq: u8| Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq, ..Default::default() });
    for (gap, bad) in [(1498u64, false), (1499, false), (1500, true), (1501, true)] {
        assert_eq!(run(gap, a(1)), bad, "host ACK {gap} ticks after the data packet");
    }
    // a PING is not the ACK of the data packet, however late
    assert!(!run(3000, tp(SUB_PING, 1, true)));
    assert!(!run(3000, tp(SUB_STATUS, 0, false)));
    assert!(run(3000, a(1)));
}

fn after_hot_reset() -> W {
    let mut w = W::new();
    w.to_u0();
    for d in 0..2 {
        for _ in 0..18 {
            w.tx[d].ts(true, 1);
        }
        for _ in 0..6 {
            w.tx[d].ts(true, 0);
        }
        for _ in 0..24 {
            w.tx[d].idle();
        }
    }
    w.flush();
    w.seq = [0; 2];
    w.advertise();
    w
}

/// After a Hot Reset only address 0 is allowed until SET_ADDRESS: a device data packet or TP to another address is flagged, the host's are not.
#[test]
fn stale_address_after_a_hot_reset() {
    let dp_from = |dir: usize, addr: u8| {
        let mut w = after_hot_reset();
        let s = w.dp(dir, Dph { addr, ep: 1, dir_in: dir == 1, seq: 0, eob: true, len: 4, ..Default::default() }, &[1, 2, 3, 4]);
        w.ack(dir, s);
        w.flush();
        hit(&w, Rule::StaleAddress, "device data packet to address")
    };
    assert!(dp_from(1, 1) && dp_from(1, 5));
    assert!(!dp_from(1, 0));
    assert!(!dp_from(0, 1) && !dp_from(0, 5));
    let tp_from = |dir: usize, addr: u8| {
        let mut w = after_hot_reset();
        let s = w.hp(dir, Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: 1, dir_in: true, ..Default::default() }));
        w.ack(dir, s);
        w.flush();
        hit(&w, Rule::StaleAddress, "device packet to address")
    };
    assert!(tp_from(1, 1) && !tp_from(1, 0) && !tp_from(0, 1));
    // no Hot Reset: no restriction
    let mut w = W::new();
    w.to_u0();
    let s = w.dp(1, Dph { addr: 1, ep: 1, dir_in: true, seq: 0, eob: true, len: 4, ..Default::default() }, &[1, 2, 3, 4]);
    w.ack(1, s);
    w.flush();
    assert!(msgs(&w, Rule::StaleAddress).is_empty());
}

// ---------------------------------------------------------------- Port Capability LMP

#[test]
fn port_capability_buffers_are_four() {
    for (bufs, bad) in [(4u32, false), (5, true), (6, true), (7, true), (3, true), (0, true)] {
        let mut w = W::new();
        w.to_u0();
        let mut l = Lmp::port_cap(1, 0);
        l.dw1 = l.dw1 & !0x1ff | bufs;
        let s = w.hp(0, Pkt::Lmp(l));
        w.ack(0, s);
        w.flush();
        assert_eq!(hit(&w, Rule::LmpFormat, "Port Capability LMP"), bad, "buffers field {bufs:#x}");
    }
}

// ---------------------------------------------------------------- isochronous and stream endpoints

/// PING / PING_RESPONSE, then the isochronous ACK TP of the host for endpoint 3 with `nump` and `seq`.
fn iso_ack(w: &mut W, nump: u8, seq: u8, ping: bool) {
    if ping {
        let s = w.hp(0, tp(SUB_PING, 3, true));
        w.ack(0, s);
        let s = w.hp(1, tp(SUB_PINGRESP, 3, true));
        w.ack(1, s);
    }
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 3, dir_in: true, nump, seq, ..Default::default() }));
    w.ack(0, s);
}

#[test]
fn isochronous_ack_tp_rules() {
    // a PING first, NumP > 0, sequence 0: clean
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.to_u0();
    iso_ack(&mut w, 1, 0, true);
    w.flush();
    for r in [Rule::PingBeforeIso, Rule::IsoSeq, Rule::IsoLpf] {
        assert!(msgs(&w, r).is_empty(), "{r:?}: {:?}", msgs(&w, r));
    }
    // no PING before it
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.to_u0();
    iso_ack(&mut w, 1, 0, false);
    w.flush();
    assert!(hit(&w, Rule::PingBeforeIso, "without a PING and PING_RESPONSE"));
    // the same with NumP 0: that is not a request for data, nothing is checked
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.to_u0();
    iso_ack(&mut w, 0, 0, false);
    w.flush();
    assert!(msgs(&w, Rule::PingBeforeIso).is_empty() && msgs(&w, Rule::IsoSeq).is_empty() && msgs(&w, Rule::IsoLpf).is_empty());
    // a sequence number other than 0
    for seq in [1u8, 2, 31] {
        let mut w = W::new();
        iso_stream_cfg(&mut w);
        w.to_u0();
        iso_ack(&mut w, 1, seq, true);
        w.flush();
        assert!(hit(&w, Rule::IsoSeq, "isochronous ACK TP with sequence number"), "seq {seq}");
    }
    // the previous service interval is still open (its last data packet had LPF 0)
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.to_u0();
    iso_ack(&mut w, 1, 0, true);
    let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: 0, eob: false, len: 64, ..Default::default() }, &[0; 64]);
    w.ack(1, s);
    iso_ack(&mut w, 1, 0, true);
    w.flush();
    assert!(hit(&w, Rule::IsoLpf, "was not closed by a data packet with LPF 1"), "{:?}", msgs(&w, Rule::IsoLpf));
    // closed: clean
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.to_u0();
    iso_ack(&mut w, 1, 0, true);
    let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: 0, eob: true, len: 64, ..Default::default() }, &[0; 64]);
    w.ack(1, s);
    iso_ack(&mut w, 1, 0, true);
    w.flush();
    assert!(msgs(&w, Rule::IsoLpf).is_empty(), "{:?}", msgs(&w, Rule::IsoLpf));
}

#[test]
fn stream_id_on_an_endpoint_without_streams() {
    let erdy = |ep: u8, sid: u16| {
        let mut w = W::new();
        iso_stream_cfg(&mut w);
        w.to_u0();
        let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ERDY, addr: 1, ep, dir_in: true, nump: 1, sid, ..Default::default() }));
        w.ack(1, s);
        w.flush();
        hit(&w, Rule::StreamId, "an endpoint without streams")
    };
    assert!(erdy(1, 5) && erdy(1, 0x8000));
    assert!(!erdy(1, 0));
    assert!(!erdy(2, 5), "endpoint 2 has streams");
}

/// A payload that does not follow its header at once. Idle symbols between them end the header's expectation (the payload is then one without a header); only
/// symbol errors leave the expectation open (the receiver does not take them for an event of the stream), and the payload that arrives later is the gap.
#[test]
fn data_packet_payload_gap() {
    use usb3::sym::Sym;
    let case = |filler: &dyn Fn(&mut W)| {
        let mut w = W::new();
        w.to_u0();
        let b = hp_bytes(Pkt::Dp(Dph { addr: 1, ep: 1, seq: 0, len: 4, ..Default::default() }).to_dw(), Lcw::default());
        w.tx[0].hp(&b);
        filler(&mut w);
        w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), false);
        w.flush();
        w
    };
    // directly after the header: nothing
    let w = case(&|_| {});
    assert!(msgs(&w, Rule::DppFollowsDph).is_empty(), "{:?}", msgs(&w, Rule::DppFollowsDph));
    // idle symbols in between
    let w = case(&|w| {
        w.flush();
        w.run(5);
    });
    assert!(hit(&w, Rule::DppFollowsDph, "without its payload"), "{:?}", msgs(&w, Rule::DppFollowsDph));
    // a symbol that is not scrambled idle
    let w = case(&|w| w.tx[0].push_raw(Sym::d(0x55), true));
    assert!(hit(&w, Rule::DppFollowsDph, "gap between the data packet header and its payload"), "{:?}", msgs(&w, Rule::DppFollowsDph));
}
