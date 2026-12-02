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

fn rtr_wr(w: &mut W, t: Ps, path: &[u8], addr: u16, data: Vec<u32>, sn: u8) {
    let route = Route::to_router(path);
    let size = data.len() as u8;
    w.c.hi(t, Dir::Down, &Ctrl { route, body: Body::WriteReq { addr, size, adp: 0, cs: Cs::Router, sn, data } }.to_tlp().to_dws());
    w.c.hi(t + 1, Dir::Up, &Ctrl { route: route.response(), body: Body::WriteResp { addr, size, adp: 0, cs: Cs::Router, sn } }.to_tlp().to_dws());
}

/// A Read Request at `t - 1` and its Response with `data` at `t`.
fn rtr_rd(w: &mut W, t: Ps, path: &[u8], addr: u16, data: Vec<u32>, sn: u8) {
    let route = Route::to_router(path);
    let size = data.len() as u8;
    w.c.hi(t - 1, Dir::Down, &Ctrl { route, body: Body::ReadReq { addr, size, adp: 0, cs: Cs::Router, sn } }.to_tlp().to_dws());
    w.c.hi(t, Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr, size, adp: 1, cs: Cs::Router, sn, data } }.to_tlp().to_dws());
}

/// LocalTime DWs for `ns` nanoseconds.
fn local_time_dws(ns: u64) -> Vec<u32> {
    vec![(ns << 16) as u32, (ns >> 16) as u32, (ns >> 48) as u32]
}

/// A Domain with an enumerated Device Router at route [1]; returns the time the Connection Manager is idle from.
fn posting_setup() -> (W, Ps) {
    let mut w = W::new();
    w.enumerate(&[], 9, 12);
    w.unlock(&[], 1);
    w.enumerate(&[1], 9, 12);
    let t = w.t + 100 * US;
    (w, t)
}

#[test]
fn time_posting_is_late_2_s_after_the_host_router_time_reached_the_post_time() {
    use usb4::cfg::{rtr, tmur};
    let b = rtr::TMU_CAP;
    for (extra, bad) in [(50 * US, false), (50 * US + 1, true)] {
        let (mut w, t0) = posting_setup();
        rtr_rd(&mut w, t0, &[], (b + tmur::LOCAL_LOW) as u16, local_time_dws(5_000_000), 5);
        rtr_wr(&mut w, t0 + US, &[1], (b + tmur::CS_0) as u16, vec![tmur::TD], 6);
        rtr_wr(&mut w, t0 + 2 * US, &[1], (b + tmur::POST_LOCAL_LOW) as u16, vec![1_000_000, 0], 7);
        let ta = t0 + 10 * US;
        // the Host Router Time at the activation is 5 010 000 ns: the Post Time is 1 us ahead
        rtr_wr(&mut w, ta, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![5_011_000, 0], 8);
        let due = ta + 1_000_000 + 2_000 * MS;
        rtr_rd(&mut w, due + extra, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![5_011_000, 0], 9);
        assert_eq!(rules(&w) == vec![Rule::PostLate], bad, "extra {extra}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn local_time_after_time_posting_is_within_100_ms_of_the_post_local_time_plus_the_time_since() {
    use usb4::cfg::{rtr, tmur};
    let b = rtr::TMU_CAP;
    for (ns_over, bad) in [(0u64, false), (1, true)] {
        let (mut w, t0) = posting_setup();
        rtr_wr(&mut w, t0, &[1], (b + tmur::CS_0) as u16, vec![tmur::TD], 6);
        rtr_wr(&mut w, t0 + 2 * US, &[1], (b + tmur::POST_LOCAL_LOW) as u16, vec![1_000_000, 0], 7);
        let ta = t0 + 10 * US;
        rtr_wr(&mut w, ta, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![1, 0], 8);
        rtr_rd(&mut w, ta + 20 * US, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![0, 0], 9);
        let tr = ta + 5 * MS;
        let ns = 1_000_000 + (tr - ta) / 1000 + 100_000_000 + ns_over;
        rtr_rd(&mut w, tr, &[1], (b + tmur::LOCAL_LOW) as u16, local_time_dws(ns), 10);
        assert_eq!(rules(&w) == vec![Rule::PostValue], bad, "over {ns_over}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn time_posting_applied_before_the_host_router_time_is_early_beyond_the_observation_skew() {
    use usb4::cfg::{rtr, tmur};
    let b = rtr::TMU_CAP;
    for (ahead, bad) in [(50_000u64, false), (50_001, true)] {
        let (mut w, t0) = posting_setup();
        rtr_rd(&mut w, t0, &[], (b + tmur::LOCAL_LOW) as u16, local_time_dws(5_000_000), 5);
        rtr_wr(&mut w, t0 + US, &[1], (b + tmur::CS_0) as u16, vec![tmur::TD], 6);
        rtr_wr(&mut w, t0 + 2 * US, &[1], (b + tmur::POST_LOCAL_LOW) as u16, vec![1_000_000, 0], 7);
        let ta = t0 + 10 * US;
        let tr = ta + 20 * US;
        // the Host Router Time at the read is 5 030 000 ns
        rtr_wr(&mut w, ta, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![(5_030_000 + ahead) as u32, 0], 8);
        rtr_rd(&mut w, tr, &[1], (b + tmur::POST_TIME_LOW) as u16, vec![0, 0], 9);
        assert_eq!(rules(&w) == vec![Rule::PostArm], bad, "ahead {ahead}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn dp_bw_and_pcie_wake_notifications_are_due_within_tcpresponse_plus_the_observation_skew() {
    use usb4::cfg::rtr;
    use usb4::chk_ext::DptxEvent;
    for (after, bad) in [(2 * MS + 50 * US, false), (2 * MS + 50 * US + 1, true)] {
        let mut w = W::new();
        w.c.dptx_event(10 * MS, 0, 6, DptxEvent::Request(5));
        w.c.advance(10 * MS + after);
        assert_eq!(rules(&w) == vec![Rule::DpBwNotify], bad, "DP after {after}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
        let mut w = W::new();
        w.enumerate(&[], 9, 12);
        w.write_router(&[], rtr::CS_5 as u16, vec![0x10], 5);
        let t0 = w.t + US;
        w.c.wake_event(t0, 0);
        w.c.advance(t0 + after);
        assert_eq!(rules(&w) == vec![Rule::WakeSent], bad, "wake after {after}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn host_router_reset_bit_clears_within_500_ms() {
    use usb4::nhi_regs as nr;
    for (after, bad) in [(500 * MS, false), (500 * MS + 1, true)] {
        let mut w = W::new();
        w.c.nhi_declare(8, true);
        w.c.nhi_bar(10 * MS, true, nr::HRR, 1);
        w.c.nhi_bar(10 * MS + after, false, nr::HRR, 1);
        assert_eq!(rules(&w) == vec![Rule::NhiReset], bad, "after {after}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn host_interface_reset_bit_clears_within_10_ms() {
    use usb4::nhi_regs as nr;
    for (after, bad) in [(10 * MS, false), (10 * MS + 1, true)] {
        let mut w = W::new();
        w.c.nhi_declare(8, true);
        w.c.nhi_bar(10 * MS, true, nr::HIR, 1);
        w.c.nhi_bar(10 * MS + after, false, nr::HIR, 1);
        assert_eq!(rules(&w) == vec![Rule::NhiReset], bad, "after {after}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn an_unmasked_pending_cause_is_served_within_10_us() {
    use usb4::nhi_regs as nr;
    for (after, bad) in [(10 * US, false), (10 * US + 1, true)] {
        let mut w = W::new();
        w.c.nhi_declare(8, true);
        w.c.nhi_bar(10 * MS, true, nr::IMS, 1);
        w.c.nhi_bar(10 * MS, true, nr::ISS, 1);
        w.c.advance(10 * MS + after);
        assert_eq!(rules(&w) == vec![Rule::NhiIrq], bad, "after {after}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn interrupts_of_a_vector_are_interval_times_256_ns_apart() {
    use usb4::nhi_regs as nr;
    for (gap, bad) in [(10 * 256_000u64, false), (10 * 256_000 - 1, true)] {
        let mut w = W::new();
        w.c.nhi_declare(8, true);
        w.c.nhi_bar(10 * MS, true, nr::ITR, 10);
        w.c.nhi_bar(10 * MS, true, nr::IMS, 1);
        w.c.nhi_bar(10 * MS, true, nr::ISS, 1);
        w.c.nhi_irq(10 * MS, 0);
        w.c.nhi_irq(10 * MS + gap, 0);
        assert_eq!(rules(&w) == vec![Rule::NhiThrottle], bad, "gap {gap}: {:?}", rules(&w));
        assert!(bad || rules(&w).is_empty());
    }
}

#[test]
fn the_vacancy_status_is_judged_against_indexes_read_within_5_us() {
    use usb4::nhi_regs as nr;
    for (gap, bad) in [(5 * US, true), (5 * US + 1, false)] {
        let mut w = W::new();
        w.c.nhi_declare(8, true);
        w.c.nhi_bar(10 * MS, true, nr::RX_BASE + 12, 16);
        w.c.nhi_bar(10 * MS, true, nr::RRVC, 1);
        // 8 descriptors unused (Consumer 8, Producer 0), threshold j = 1: 1 unused: not vacant; the status read says vacant
        w.c.nhi_bar(10 * MS, true, nr::RX_BASE + 8, 8);
        w.c.nhi_bar(10 * MS, false, nr::RX_BASE + 8, 8);
        w.c.nhi_bar(10 * MS + gap, false, nr::RRVS, 1);
        assert_eq!(rules(&w) == vec![Rule::NhiVacancy], bad, "gap {gap}: {:?}", rules(&w));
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
