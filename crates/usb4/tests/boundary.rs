// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The numeric limits of the rule checker, each tested at the exact boundary (the last good value reports nothing, the first bad value reports the rule): these are the tests that
//! kill the +1 / -1 mutants of `usb4::mutation::lim` (tools/usb4/mutate.sh).

mod common;

use common::W;
use usb4::Rule;
use usb4::ctrl::{Body, Cs, Ctrl, Route, ev};
use usb4::net::Dir;
use usb4::router::{MS, Ps, US};
use usb4::tlp::{self, GrantRec};

fn rules(w: &W) -> Vec<Rule> {
    w.c.rules().into_iter().collect()
}

fn grant(w: &mut W, t: Ps) {
    w.t = t;
    w.c.pkt(t, 0, Dir::Up, &tlp::credit_grant(&[GrantRec::path(9, 4)]).to_dws());
}

#[test]
fn credit_grant_interval_is_200_us() {
    for (gap, bad) in [(200 * US, false), (200 * US + 1, true)] {
        let mut w = W::new();
        grant(&mut w, 10 * MS);
        grant(&mut w, 10 * MS + gap);
        assert_eq!(rules(&w) == vec![Rule::GrantInterval], bad, "gap {gap}");
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn credit_grant_silence_is_judged_after_tcredits_plus_the_observation_skew() {
    for (after, bad) in [(250 * US, false), (250 * US + 1, true)] {
        let mut w = W::new();
        grant(&mut w, 10 * MS);
        w.c.advance(10 * MS + after);
        assert_eq!(rules(&w) == vec![Rule::GrantInterval], bad, "after {after}");
    }
}

#[test]
fn credit_sync_interval_is_64_ms() {
    for (gap, bad) in [(64 * MS, false), (64 * MS + 1, true)] {
        let mut w = W::new();
        let mut t = 10 * MS;
        grant(&mut w, t);
        w.c.pkt(t, 0, Dir::Down, &tlp::path_credit_sync(9, 0).to_dws());
        let end = t + gap;
        while t + 150 * US < end {
            t += 150 * US;
            grant(&mut w, t);
        }
        t = end;
        grant(&mut w, t);
        w.c.pkt(t, 0, Dir::Down, &tlp::path_credit_sync(9, 0).to_dws());
        let r: Vec<Rule> = rules(&w).into_iter().filter(|r| *r == Rule::SyncInterval).collect();
        assert_eq!(!r.is_empty(), bad, "gap {gap}");
    }
}

#[test]
fn credit_sync_silence_is_judged_after_tsync_plus_the_observation_skew() {
    for (after, bad) in [(64 * MS + 50 * US, false), (64 * MS + 50 * US + 1, true)] {
        let mut w = W::new();
        let mut t = 10 * MS;
        grant(&mut w, t);
        w.c.pkt(t, 0, Dir::Down, &tlp::path_credit_sync(9, 0).to_dws());
        let end = t + after;
        while t + 150 * US < end {
            t += 150 * US;
            grant(&mut w, t);
        }
        // the grants stop 150 us before the end: keep them inside tCredits up to `end`
        grant(&mut w, end - 1);
        w.c.advance(end);
        let r: Vec<Rule> = rules(&w).into_iter().filter(|r| *r == Rule::SyncInterval).collect();
        assert_eq!(!r.is_empty(), bad, "after {after}");
    }
}

fn read_exchange(path: &[u8], dt: Ps) -> Vec<Rule> {
    let mut w = W::new();
    w.c.dut_is_router = true;
    let route = Route::to_router(path);
    if !path.is_empty() {
        w.enumerate(&[], 9, 12);
        w.unlock(&[], path[0]);
    }
    let t0 = w.t;
    w.c.hi(t0, Dir::Down, &Ctrl { route, body: Body::ReadReq { addr: 0, size: 1, adp: 0, cs: Cs::Router, sn: 1 } }.to_tlp().to_dws());
    w.c.hi(t0 + dt, Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr: 0, size: 1, adp: 1, cs: Cs::Router, sn: 1, data: vec![0] } }.to_tlp().to_dws());
    rules(&w)
}

#[test]
fn response_time_is_tcpresponse_plus_tcpforward_per_link() {
    // the host: no Link crossed; the Router behind one Link: 2 ms + 2 x 500 us; 50 us of observation skew on top
    for (path, base) in [(vec![], 2 * MS), (vec![3u8], 2 * MS + 2 * 500 * US)] {
        let lim = base + 50 * US;
        assert!(read_exchange(&path, lim).is_empty(), "{path:?} at the limit");
        assert_eq!(read_exchange(&path, lim + 1), vec![Rule::RespTime], "{path:?} past the limit");
    }
}

fn notif_gap(gap: Ps) -> Vec<Rule> {
    let mut w = W::new();
    let c = Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::Notif { code: ev::ERR_LINK, info: 1, sq: false, pg: 0 } };
    w.c.hi(10 * MS, Dir::Up, &c.to_tlp().to_dws());
    w.c.hi(10 * MS + gap, Dir::Up, &c.to_tlp().to_dws());
    rules(&w)
}

#[test]
fn notification_retransmission_window_is_the_timeout_within_skew_and_slack() {
    let to = 10 * MS;
    // early: more than the 50 us observation skew before the timeout
    assert!(notif_gap(to - 50 * US).is_empty());
    assert_eq!(notif_gap(to - 50 * US - 1), vec![Rule::RetransmitEarly]);
    // late: more than 1 ms after the timeout
    assert!(notif_gap(to + MS).is_empty());
    assert_eq!(notif_gap(to + MS + 1), vec![Rule::RetransmitLate]);
}

fn hp_gap(gap: Ps) -> Vec<Rule> {
    let mut w = W::new();
    let c = Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::HotPlug { adp: 3, unplug: false } };
    w.c.hi(10 * MS, Dir::Up, &c.to_tlp().to_dws());
    w.c.hi(10 * MS + gap, Dir::Up, &c.to_tlp().to_dws());
    rules(&w)
}

#[test]
fn hot_plug_retransmission_window_is_the_timeout_within_skew_and_slack() {
    let to = 10 * MS;
    assert!(hp_gap(to - 50 * US).is_empty());
    assert_eq!(hp_gap(to - 50 * US - 1), vec![Rule::RetransmitEarly]);
    assert!(hp_gap(to + MS).is_empty());
    assert_eq!(hp_gap(to + MS + 1), vec![Rule::RetransmitLate]);
}

#[test]
fn an_unacknowledged_event_is_expected_again_within_the_timeout_plus_slack_plus_skew() {
    for (after, bad) in [(to_ps() + MS + 50 * US, false), (to_ps() + MS + 50 * US + 1, true)] {
        let mut w = W::new();
        let c = Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::Notif { code: ev::ERR_LINK, info: 1, sq: false, pg: 0 } };
        w.c.hi(10 * MS, Dir::Up, &c.to_tlp().to_dws());
        w.c.advance(10 * MS + after);
        assert_eq!(rules(&w) == vec![Rule::RetransmitLate], bad, "after {after}");
    }
}

fn to_ps() -> Ps {
    10 * MS
}

#[test]
fn a_router_operation_may_take_100_ms() {
    for (after, bad) in [(100 * MS, false), (100 * MS + 1, true)] {
        let mut w = W::new();
        w.enumerate(&[], 9, 12);
        let t0 = w.t;
        w.op(&[], 0x31, 0, 0, 3);
        w.c.advance(t0 + US + after);
        assert_eq!(rules(&w) == vec![Rule::OpComplete], bad, "after {after}");
    }
}

/// A Request at `t` and its Response `after` later (both at the Connection Manager boundary of the Host Router).
fn xact(w: &mut W, t: Ps, after: Ps, body_req: Body, body_resp: Body) {
    let host = Route::to_router(&[]);
    w.c.hi(t, Dir::Down, &Ctrl { route: host, body: body_req }.to_tlp().to_dws());
    w.c.hi(t + after, Dir::Up, &Ctrl { route: host.response(), body: body_resp }.to_tlp().to_dws());
}

#[test]
fn host_controller_ack_is_due_within_tsethca_plus_the_observation_skew() {
    use usb4::cfg::{Kind, adp, usb3};
    let cs1 = (adp::CAPS + usb3::CS_1) as u16;
    let cs2 = (adp::CAPS + usb3::CS_2) as u16;
    for (wait, bad) in [(100 * MS + 50 * US, false), (100 * MS + 50 * US + 1, true)] {
        let mut w = W::new();
        xact(&mut w, 10 * MS, 1, Body::ReadReq { addr: 2, size: 1, adp: 5, cs: Cs::Adapter, sn: 1 }, Body::ReadResp { addr: 2, size: 1, adp: 5, cs: Cs::Adapter, sn: 1, data: vec![Kind::Usb3GxDown.type_reg()] });
        let t0 = 11 * MS;
        xact(&mut w, t0, 1, Body::WriteReq { addr: cs2, size: 1, adp: 5, cs: Cs::Adapter, sn: 2, data: vec![usb3::CMR] }, Body::WriteResp { addr: cs2, size: 1, adp: 5, cs: Cs::Adapter, sn: 2 });
        xact(&mut w, t0 + wait, 0, Body::ReadReq { addr: cs1, size: 1, adp: 5, cs: Cs::Adapter, sn: 3 }, Body::ReadResp { addr: cs1, size: 1, adp: 5, cs: Cs::Adapter, sn: 3, data: vec![0] });
        assert_eq!(rules(&w) == vec![Rule::HcaTime], bad, "wait {wait}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn itp_packets_are_125_us_plus_or_minus_1_us_apart() {
    use usb4::chk::Proto;
    for (gap, bad) in [(124_000u64, false), (123_999, true), (126_000, false), (126_001, true)] {
        let mut w = W::new();
        w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
        for (i, cap) in [5_000_000u64, 5_000_000 + gap].iter().enumerate() {
            let p = usb4::usb3::itp_packet(9, false, i as u32, 0, ::usb3::hdr::Lcw::default(), *cap);
            w.c.pkt(10 * MS + i as u64 * US, 0, Dir::Down, &p.to_dws());
        }
        assert_eq!(rules(&w) == vec![Rule::ItpInterval], bad, "gap {gap}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}
