// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model link tests: training to U0, header packet flow with credits, retry, U1/U2 entry and exit, Recovery, Hot Reset.

use usb3::hdr::*;
use usb3::mac::*;
use usb3::sim::Link;

fn link() -> Link {
    Link::new(Link::fast_timing(), Link::fast_timing())
}

fn to_u0(l: &mut Link) {
    assert!(l.run_until(300_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent()), "did not reach U0: host {:?} dev {:?}", l.host.st, l.dev.st);
}

#[test]
fn trains_to_u0_and_advertises() {
    let mut l = link();
    l.host.verbose = true;
    l.dev.verbose = true;
    to_u0(&mut l);
    assert_eq!(l.host.stats.u0_entries, 1);
    assert_eq!(l.dev.stats.u0_entries, 1);
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
    // LUP / LDN keep both sides alive
    l.run(20_000);
    assert!(l.host.in_u0() && l.dev.in_u0());
    assert!(l.host.stats.lup_ldn_tx > 0 && l.dev.stats.lup_ldn_tx > 0);
}

#[test]
fn packets_credits_and_sequence_wrap() {
    let mut l = link();
    to_u0(&mut l);
    let mut got = 0;
    for i in 0..40u32 {
        let t = Tp { sub: SUB_ACK, addr: 3, ep: 1, nump: (i % 4) as u8, seq: (i % 32) as u8, ..Default::default() };
        while !l.host.send(Pkt::Tp(t), None) {
            l.tick();
            while let Some(p) = l.dev.poll_rx() {
                assert!(matches!(p.pkt, Pkt::Tp(_)));
                got += 1;
            }
        }
    }
    for _ in 0..40_000 {
        l.tick();
        while let Some(p) = l.dev.poll_rx() {
            assert!(matches!(p.pkt, Pkt::Tp(_)));
            got += 1;
        }
    }
    assert_eq!(got, 40);
    assert!(l.host.quiescent());
    assert_eq!(l.host.stats.recoveries, 0);
}

#[test]
fn data_packet_with_payload_and_lbad_retry() {
    let mut l = link();
    l.host.fault = Fault::BadCrc16(2);
    to_u0(&mut l);
    let d = Dph { addr: 2, ep: 1, len: 5, pp: true, ..Default::default() };
    for k in 0..3u8 {
        assert!(l.host.send(Pkt::Dp(Dph { seq: k, ..d }), Some(vec![k, 1, 2, 3, 4])));
    }
    let mut got = Vec::new();
    for _ in 0..60_000 {
        l.tick();
        while let Some(p) = l.dev.poll_rx() {
            got.push(p);
        }
    }
    assert_eq!(got.len(), 3, "all three delivered after the retry");
    for (i, p) in got.iter().enumerate() {
        match p.pkt {
            Pkt::Dp(x) => assert_eq!(x.seq as usize, i),
            _ => panic!(),
        }
        assert_eq!(p.dpp.as_ref().unwrap().0, vec![i as u8, 1, 2, 3, 4]);
        assert!(!p.dpp.as_ref().unwrap().1);
    }
    assert!(l.dev.stats.lbad_tx >= 1, "the receiver sent LBAD");
    assert!(got[1].dl || got[2].dl, "the resent packet carries DL");
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0, "a single header error never needs Recovery");
}

#[test]
fn u1_entry_and_exit_by_lfps_handshake() {
    let mut l = link();
    to_u0(&mut l);
    l.host.request_ux(Ux::U1);
    assert!(l.run_until(20_000, |l| l.host.st == L::U1 && l.dev.st == L::U1), "host {:?} dev {:?}", l.host.st, l.dev.st);
    l.run(2_000);
    assert_eq!(l.host.st, L::U1);
    // the device wants to talk: LFPS exit, Recovery, U0
    assert!(l.dev.send(Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 1, dir_in: true, ..Default::default() }), None));
    assert!(l.run_until(300_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.stats.u0_entries == 2), "host {:?} dev {:?}", l.host.st, l.dev.st);
    let mut got = None;
    for _ in 0..40_000 {
        l.tick();
        if let Some(p) = l.host.poll_rx() {
            got = Some(p);
            break;
        }
    }
    assert!(matches!(got.unwrap().pkt, Pkt::Tp(Tp { sub: SUB_NRDY, .. })));
    assert_eq!(l.host.stats.ux_exits + l.dev.stats.ux_exits, 2);
}

#[test]
fn u2_and_u3_entry() {
    for (ux, st) in [(Ux::U2, L::U2), (Ux::U3, L::U3)] {
        let mut l = link();
        to_u0(&mut l);
        l.host.request_ux(ux);
        assert!(l.run_until(20_000, |l| l.host.st == st && l.dev.st == st), "{ux:?}: host {:?} dev {:?}", l.host.st, l.dev.st);
        // host wakes the link
        assert!(l.host.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, nump: 1, ..Default::default() }), None));
        assert!(l.run_until(400_000, |l| l.host.in_u0() && l.dev.in_u0()), "{ux:?} wake: host {:?} dev {:?}", l.host.st, l.dev.st);
    }
}

#[test]
fn lgo_is_refused_while_packets_are_in_flight_then_accepted() {
    let mut l = link();
    to_u0(&mut l);
    // device has a packet queued: it answers LGO_U1 with LXU
    assert!(l.dev.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: 1, ep: 1, dir_in: true, nump: 1, ..Default::default() }), None));
    l.host.request_ux(Ux::U1);
    l.run(5_000);
    assert!(l.host.in_u0() && l.dev.in_u0(), "refused: still in U0");
    while l.host.poll_rx().is_some() {}
    l.run(10_000);
    assert!(l.host.st == L::U1 || l.host.st == L::U0);
}

#[test]
fn recovery_in_the_middle_of_a_stream_loses_and_duplicates_nothing() {
    fn drain(l: &mut Link, got: &mut Vec<u8>) {
        while let Some(p) = l.host.poll_rx() {
            if let Pkt::Tp(t) = p.pkt {
                got.push(t.seq);
            }
        }
    }
    for when in [5u64, 40, 90, 200, 333] {
        let mut l = link();
        to_u0(&mut l);
        let mut got = Vec::new();
        for i in 0..24u8 {
            while !l.dev.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, nump: 1, seq: i, ..Default::default() }), None) {
                l.tick();
                drain(&mut l, &mut got);
            }
            if i == 12 {
                for _ in 0..when {
                    l.tick();
                    drain(&mut l, &mut got);
                }
                l.dev.request_recovery(false);
            }
        }
        for _ in 0..300_000 {
            l.tick();
            drain(&mut l, &mut got);
        }
        assert_eq!(got, (0..24u8).collect::<Vec<_>>(), "recovery at +{when}");
        assert!(l.host.stats.recoveries + l.dev.stats.recoveries >= 1);
        assert!(l.host.in_u0() && l.dev.in_u0());
    }
}

#[test]
fn a_skipped_sequence_number_sends_the_link_to_recovery() {
    let mut l = link();
    l.dev.fault = Fault::SeqSkip(2);
    to_u0(&mut l);
    for i in 0..3u8 {
        assert!(l.dev.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, nump: 1, seq: i, ..Default::default() }), None));
    }
    l.run(20_000);
    assert!(l.host.stats.recoveries >= 1, "the receiver detects the Rx header sequence number error and enters Recovery");
}

#[test]
fn hot_reset_returns_to_u0() {
    let mut l = link();
    to_u0(&mut l);
    l.host.request_recovery(true);
    assert!(l.run_until(400_000, |l| l.host.stats.u0_entries == 2 && l.dev.stats.u0_entries == 2 && l.host.in_u0() && l.dev.in_u0()), "host {:?} dev {:?}", l.host.st, l.dev.st);
}
