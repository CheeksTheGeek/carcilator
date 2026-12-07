// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model Gen 2x1 link tests: 128b/132b training to U0 (SYNC, TSEQ, TS1/TS2, SDS), 4-bit header sequence numbers, Type 1 / Type 2 credits, data packets whose
//! payload contains framing byte values, retry, SKP scheduling, U1 / U2 entry and exit, Recovery, Hot Reset.

use usb3::hdr::*;
use usb3::mac::*;
use usb3::sim::Link;

fn fast() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

fn link() -> Link {
    Link::new(fast(), fast())
}

fn to_u0(l: &mut Link) {
    assert!(l.run_until(400_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent()), "did not reach U0: host {:?} dev {:?}", l.host.st, l.dev.st);
}

#[test]
fn g2_trains_to_u0_and_advertises() {
    let mut l = link();
    to_u0(&mut l);
    assert_eq!(l.host.stats.u0_entries, 1);
    assert_eq!(l.dev.stats.u0_entries, 1);
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
    assert!(l.host.stats.sync_tx > 0 && l.host.stats.sds_tx == 1 && l.dev.stats.sds_tx == 1);
    l.run(60_000);
    assert!(l.host.in_u0() && l.dev.in_u0());
    assert!(l.host.stats.lup_ldn_tx > 0 && l.dev.stats.lup_ldn_tx > 0);
    assert!(l.host.stats.skp_tx > 0, "SKP ordered sets are scheduled in a running Gen 2 link");
}

#[test]
fn g2_sequence_numbers_wrap_modulo_16_and_both_credit_types() {
    let mut l = link();
    to_u0(&mut l);
    let mut got = (0, 0);
    let tp = |i: u32| Tp { sub: SUB_ACK, addr: 3, ep: 1, nump: (i % 4) as u8, seq: (i % 32) as u8, ..Default::default() };
    for i in 0..60u32 {
        // a mixture of Type 1 (TP) and Type 2 (bulk data packet) header packets
        let pkt = if i % 3 == 2 { Pkt::Dp(Dph { addr: 3, ep: 1, len: 4, seq: (i % 32) as u8, pp: true, ..Default::default() }) } else { Pkt::Tp(tp(i)) };
        let payload = if matches!(pkt, Pkt::Dp(_)) { Some(vec![i as u8; 4]) } else { None };
        while !l.host.send(pkt, payload.clone()) {
            l.tick();
            while let Some(p) = l.dev.poll_rx() {
                if p.class == 1 {
                    got.1 += 1
                } else {
                    got.0 += 1
                }
            }
        }
    }
    for _ in 0..80_000 {
        l.tick();
        while let Some(p) = l.dev.poll_rx() {
            if p.class == 1 {
                assert!(matches!(p.pkt, Pkt::Dp(_)));
                got.1 += 1
            } else {
                got.0 += 1
            }
        }
    }
    assert_eq!(got, (40, 20));
    assert!(l.host.quiescent());
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
}

#[test]
fn g2_payload_with_framing_byte_values_and_retry() {
    let mut l = link();
    l.host.fault = Fault::BadCrc16(2);
    to_u0(&mut l);
    // the payload is full of Gen 2 framing symbol values: the receiver finds the end by the length field, not by END / EDB
    let evil = vec![0x65, 0x69, 0x96, 0x9a, 0x4b, 0x36, 0x95, 0x65, 0x65, 0x65, 0x36, 0x5a, 0x00, 0xff, 0xcc, 0x33];
    let d = Dph { addr: 2, ep: 1, len: evil.len() as u16, pp: true, ..Default::default() };
    for k in 0..3u8 {
        assert!(l.host.send(Pkt::Dp(Dph { seq: k, ..d }), Some(evil.clone())));
    }
    let mut got = Vec::new();
    for _ in 0..80_000 {
        l.tick();
        while let Some(p) = l.dev.poll_rx() {
            got.push(p);
        }
    }
    assert_eq!(got.len(), 3, "all three delivered after the retry");
    for p in &got {
        assert_eq!(p.dpp.as_ref().unwrap(), &(evil.clone(), false));
        assert!(matches!(p.pkt, Pkt::Dp(_)) && p.class == 1);
    }
    assert!(l.host.stats.retries + l.dev.stats.retries >= 1 && l.dev.stats.lbad_tx == 1);
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
}

#[test]
fn g2_u1_u2_entry_exit_and_recovery() {
    let mut l = link();
    to_u0(&mut l);
    for ux in [Ux::U1, Ux::U2] {
        l.host.request_ux(ux);
        assert!(l.run_until(200_000, |l| l.host.ux_state() == Some(ux) && l.dev.ux_state() == Some(ux)), "no {ux:?} entry");
        l.run(20_000);
        // wake from the host
        assert!(l.host.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, nump: 1, ..Default::default() }), None));
        let mut ok = false;
        for _ in 0..400_000 {
            l.tick();
            while l.dev.poll_rx().is_some() {}
            if l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent() {
                ok = true;
                break;
            }
        }
        assert!(ok, "no wake from {ux:?}: host {:?} dev {:?}", l.host.st, l.dev.st);
    }
    assert!(l.host.stats.ux_exits >= 2);
}

#[test]
fn g2_recovery_keeps_flow_control() {
    let mut l = link();
    to_u0(&mut l);
    l.host.request_recovery(false);
    assert!(l.run_until(400_000, |l| l.host.stats.u0_entries == 2 && l.dev.stats.u0_entries == 2 && l.host.quiescent() && l.dev.quiescent()));
    assert!(l.host.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, nump: 1, ..Default::default() }), None));
    l.run(20_000);
    assert!(l.dev.poll_rx().is_some());
}

#[test]
fn g2_hot_reset() {
    let mut l = link();
    to_u0(&mut l);
    l.host.request_recovery(true);
    assert!(l.run_until(800_000, |l| l.host.stats.u0_entries == 2 && l.dev.stats.u0_entries == 2 && l.host.quiescent() && l.dev.quiescent()), "host {:?} dev {:?}", l.host.st, l.dev.st);
}
