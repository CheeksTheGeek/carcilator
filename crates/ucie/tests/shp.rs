// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Sequence Number Handshake Phase (UCIe 4.0 3.8, 10.2.8; PCIe Base 6.0 4.2.3.4.2.1.2): the Adapters run it at every FDI Active entry and the checker (UC-SH1 .. SH3) judges the
//! flits of the phase; the boundary cases of its limits (9 Explicit flits, 3 Ack flits, 128 flits, no two Explicit flits in a row) are pinned here on a synthetic flit sequence.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{self, AN_ACK, AN_EXPLICIT, AN_NAK, Adapter, Hdr, ShpFlt};
use ucie::link::Link;
use ucie::pins::Geometry;
use ucie::seq_table::S_ACTIVE;

/// Both modules in ACTIVE with Streaming, Retry and the Standard 256B End Header format negotiated.
fn chk() -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::FIN_STD_END;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    c
}

/// An Explicit Sequence Number Flit: a NOP (`nop`) or a payload flit; an Ack / Nak Flit.
fn flit(an: u8, seq: u8, nop: bool) -> [u8; d2d::FLIT] {
    d2d::build(&[], Hdr { pid: if nop { d2d::PID_NOP } else { d2d::PID_STREAM }, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an, seq })
}

fn e(c: &mut Checker, i: usize) {
    c.feed_flit(i, &flit(AN_EXPLICIT, 255, true));
}

fn a(c: &mut Checker, i: usize, seq: u8) {
    c.feed_flit(i, &flit(AN_ACK, seq, true));
}

fn ids(c: &Checker) -> Vec<&'static str> {
    c.rule_ids()
}

#[test]
fn a_phase_of_alternating_flits_is_clean_and_ends_after_9_explicit_and_3_ack_flits() {
    // module 1 sends its Explicit flit first, then module 0 runs E A E A .. : 9 Explicit flits (255 = no payload sent yet), 8 Acks; then anything may follow
    let mut c = chk();
    e(&mut c, 1);
    for _ in 0..8 {
        e(&mut c, 0);
        a(&mut c, 0, 255);
    }
    e(&mut c, 0);
    assert!(ids(&c).is_empty(), "{:?}", ids(&c));
    // the phase is over: two Explicit flits in a row are allowed now (UCIe 3.8: "permitted to send consecutive Explicit Sequence number Flits")
    e(&mut c, 0);
    e(&mut c, 0);
    assert!(ids(&c).is_empty(), "{:?}", ids(&c));
}

#[test]
fn the_phase_lasts_until_the_ninth_explicit_flit() {
    // 8 Explicit flits (and 7 Acks): the phase goes on, a ninth Explicit flit directly after the eighth is a violation
    let mut c = chk();
    e(&mut c, 1);
    for _ in 0..7 {
        e(&mut c, 0);
        a(&mut c, 0, 255);
    }
    e(&mut c, 0);
    e(&mut c, 0);
    assert_eq!(ids(&c), vec!["UC-SH1"]);
}

#[test]
fn only_acks_sent_after_the_partners_explicit_flit_count_and_three_end_the_phase() {
    // module 0 sends 9 Explicit flits and 8 Acks before module 1 sends anything: no Ack counts yet. Then module 1's Explicit flit arrives and 3 Acks end the phase.
    let prelude = |c: &mut Checker| {
        for _ in 0..8 {
            e(c, 0);
            a(c, 0, 255);
        }
        e(c, 0);
        e(c, 1);
    };
    // exactly 3 counted Acks: afterwards E E is fine
    let mut c = chk();
    prelude(&mut c);
    for _ in 0..2 {
        a(&mut c, 0, 255);
        e(&mut c, 0);
    }
    a(&mut c, 0, 255);
    e(&mut c, 0);
    e(&mut c, 0);
    assert!(ids(&c).is_empty(), "{:?}", ids(&c));
    // only 2 counted Acks: the phase is not over, E E is a violation
    let mut c = chk();
    prelude(&mut c);
    a(&mut c, 0, 255);
    e(&mut c, 0);
    a(&mut c, 0, 255);
    e(&mut c, 0);
    e(&mut c, 0);
    assert_eq!(ids(&c), vec!["UC-SH1"]);
}

#[test]
fn an_ack_with_sequence_number_zero_does_not_count_and_is_not_an_error() {
    // Table 3-5: "Sequence number 0 is reserved and if present, it implies no Ack or Nak is sent"
    let mut c = chk();
    e(&mut c, 1);
    for _ in 0..20 {
        e(&mut c, 0);
        a(&mut c, 0, 0);
    }
    assert!(ids(&c).is_empty(), "{:?}", ids(&c));
}

#[test]
fn a_phase_that_does_not_end_may_last_128_flits_and_no_longer() {
    let run = |n: usize| {
        let mut c = chk();
        e(&mut c, 1);
        for k in 0..n {
            if k % 2 == 0 {
                e(&mut c, 0);
            } else {
                a(&mut c, 0, 0);
            }
        }
        ids(&c)
    };
    assert!(run(128).is_empty(), "{:?}", run(128));
    assert_eq!(run(129), vec!["UC-SH3"]);
}

#[test]
fn the_first_flit_of_the_phase_is_an_explicit_flit_and_acks_do_not_come_twice() {
    let mut c = chk();
    a(&mut c, 0, 255);
    assert_eq!(ids(&c), vec!["UC-SH1"]);
    let mut c = chk();
    e(&mut c, 0);
    a(&mut c, 0, 255);
    c.feed_flit(0, &flit(AN_NAK, 255, true));
    assert_eq!(ids(&c), vec!["UC-SH1"]);
}

#[test]
fn a_nop_explicit_flit_carries_the_number_of_the_last_payload_flit_sent() {
    let mut c = chk();
    c.feed_flit(0, &flit(AN_EXPLICIT, 1, true));
    assert_eq!(ids(&c), vec!["UC-SH2"], "255 before the first payload flit");
    let mut c = chk();
    e(&mut c, 0);
    a(&mut c, 0, 255);
    // a payload flit with number 1, then a NOP Explicit flit with NEXT_TX_FLIT_SEQ_NUM - 1 = 1
    c.feed_flit(0, &flit(AN_EXPLICIT, 1, false));
    a(&mut c, 0, 255);
    c.feed_flit(0, &flit(AN_EXPLICIT, 1, true));
    assert!(ids(&c).is_empty(), "{:?}", ids(&c));
    let _ = AN_NAK;
}

fn run_link(aa: Adapter, ab: Adapter, max: u64) -> (Link, Run) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(aa);
    l.adb = Some(ab);
    let r = run_checked_ad(&mut l, max, 200);
    (l, r)
}

#[test]
fn both_adapters_run_the_phase_once_in_every_format_and_the_checker_agrees() {
    for fmt in [3u8, 2] {
        let (l, r) = run_link(Adapter::with_format(200, fmt), Adapter::with_format(200, fmt), 4_000_000);
        assert!(r.reached && r.ids.is_empty(), "format {fmt}: {:?}\n{}", r.ids, r.text);
        for ad in [l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap()] {
            assert_eq!((ad.shp_exits, ad.shp_timeouts), (1, 0), "format {fmt}");
            assert!(!ad.shp.on);
        }
    }
    // Raw Format has no Retry and no phase
    let (l, r) = run_link(Adapter::with_format(200, 1), Adapter::with_format(200, 1), 4_000_000);
    assert!(r.reached && r.ids.is_empty());
    assert_eq!(l.ada.as_ref().unwrap().shp_exits, 0);
}

#[test]
fn skipping_the_phase_is_reported() {
    let mut aa = Adapter::new(200);
    aa.flt_shp = Some(ShpFlt::NoPhase);
    let (_, r) = run_link(aa, Adapter::new(200), 4_000_000);
    assert!(r.ids.contains(&"UC-SH1"), "{:?}", r.ids);
}

#[test]
fn a_phase_without_a_partner_times_out_after_128_flits_and_requests_retrain() {
    let mut mute = Adapter::new(200);
    mute.flt_shp = Some(ShpFlt::Mute);
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(mute);
    l.adb = Some(Adapter::new(200));
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    let mut flits_at_timeout = None;
    for _ in 0..2_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let b = l.adb.as_ref().unwrap();
        if b.shp_timeouts > 0 && flits_at_timeout.is_none() {
            flits_at_timeout = Some(b.cnt.flits_tx);
        }
        if l.b.stats.retrains > 0 {
            break;
        }
    }
    assert_eq!(flits_at_timeout, Some(128), "the Adapter stops after 128 flits of the phase");
    assert!(l.b.stats.retrains > 0, "the Adapter requested Retrain");
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}

#[test]
fn after_the_timeout_retrain_the_next_phase_completes() {
    let mut mute = Adapter::new(200);
    mute.flt_shp = Some(ShpFlt::MuteOnce);
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(mute);
    l.adb = Some(Adapter::new(200));
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    for _ in 0..4_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        if a.shp_exits > 0 && b.shp_exits > 0 {
            break;
        }
    }
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert!(a.shp_exits > 0 && b.shp_exits > 0, "exits {} {} timeouts {} {} retrains {}", a.shp_exits, b.shp_exits, a.shp_timeouts, b.shp_timeouts, l.b.stats.retrains);
    assert_eq!((a.shp_timeouts, b.shp_timeouts), (0, 1));
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}
