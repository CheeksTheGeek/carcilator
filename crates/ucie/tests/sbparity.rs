// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sideband parity errors (UCIe 4.0 7.1.3.1, 7.1.3.2): "Receivers of sideband packets must check for Data or Control parity errors, and any of these errors is mapped to a fatal UIE" and
//! "must be mapped to Uncorrectable Internal Errors (UIE) and transition RDI to LinkError state". Rule UC-SB16: the receiving module goes to TRAINERROR (within 8 ms, defined here).

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::{Dir, Geometry};
use ucie::sb;
use ucie::seq_table::*;

/// Two Rust modules trained to ACTIVE, then A sends `pkt` (a line error: the checker is told); returns (checker ids, B's UIE count, A's UIE count, TRAINERRORs of B, B back in ACTIVE).
fn run(pkt: (u64, Option<u64>), tune: impl FnOnce(&mut Link)) -> (Vec<&'static str>, u64, u64, u32, bool) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    tune(&mut l);
    let mut chk = Checker::new(l.g, MS);
    let mut sent = false;
    let mut at = 0;
    let mut back = false;
    for _ in 0..2_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !sent && l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            l.a.push_sideband(pkt.0, pkt.1);
            chk.declare_line_error(0);
            sent = true;
            at = l.t;
        }
        if sent && l.t > at + 10_000 && l.b.stats.trainerrors >= 1 && l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            back = true;
            break;
        }
    }
    (chk.rule_ids(), l.b.stats.sb_uie, l.a.stats.sb_uie, l.b.stats.trainerrors, back)
}

fn cfg_wr() -> (u64, Option<u64>) {
    let h = sb::reg_req_hdr(sb::OP_CFG_WR32, sb::SRC_ADAPTER, 30, 0xf, 0, Some(0x1234));
    (h, Some(0x1234))
}

#[test]
fn a_wrong_control_parity_is_a_uie_the_link_goes_to_trainerror_and_comes_back() {
    let (h, d) = cfg_wr();
    let (ids, b_uie, a_uie, te, back) = run((h ^ (1 << 62), d), |_| {});
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!((b_uie, a_uie), (1, 0), "only the receiver counts the UIE");
    assert!(te >= 1 && back, "TRAINERROR {te}, back {back}");
}

#[test]
fn a_wrong_data_parity_is_a_uie_the_link_goes_to_trainerror_and_comes_back() {
    let (h, d) = cfg_wr();
    let (ids, b_uie, _, te, back) = run((h ^ (1 << 63), d), |_| {});
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(b_uie, 1);
    assert!(te >= 1 && back);
}

#[test]
fn a_header_only_message_with_a_wrong_control_parity_is_a_uie() {
    let m = ucie::msg::by_name("LinkMgmt.RDI.Req.Active");
    let h = sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, None);
    let (ids, b_uie, _, te, back) = run((h ^ (1 << 62), None), |_| {});
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(b_uie, 1);
    assert!(te >= 1 && back);
}

#[test]
fn a_correct_packet_is_no_uie() {
    let (h, d) = cfg_wr();
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let r = run_checked(&mut l, 2_000_000, 20_000);
    assert!(r.reached && r.ids.is_empty());
    l.a.push_sideband(h, d);
    for _ in 0..4000 {
        l.step();
    }
    assert_eq!((l.a.stats.sb_uie, l.b.stats.sb_uie, l.b.stats.trainerrors), (0, 0, 0));
}

#[test]
fn a_receiver_that_ignores_the_parity_error_is_sb16_alone() {
    let (h, d) = cfg_wr();
    for flip in [1u64 << 62, 1 << 63] {
        let (ids, b_uie, _, te, _) = run((h ^ flip, d), |l| l.b.flt_no_uie = true);
        assert_eq!(ids, vec!["UC-SB16"], "flip {flip:x}");
        assert_eq!((b_uie, te), (0, 0));
    }
}

/// UC-SB16 at its limit: TRAINERROR exactly 8 ms (`sb_uie_ms`) after the packet is a pass, one tick later is reported.
fn limit(extra: u64) -> Vec<&'static str> {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.declare_line_error(0);
    c.inject_parity_error(0);
    let idle = Dir::reset(g);
    for _ in 0..(8 * MS + extra) {
        c.tick(&idle, &idle, S_ACTIVE, S_ACTIVE);
    }
    c.tick(&idle, &idle, S_ACTIVE, S_TRAINERROR);
    for _ in 0..40 {
        c.tick(&idle, &idle, S_ACTIVE, S_TRAINERROR);
    }
    c.rule_ids()
}

#[test]
fn the_8_ms_limit_is_tick_exact() {
    // (the bare idle pins and the unhandshaken TRAINERROR of this timeline raise other rules; only UC-SB16 is judged here)
    assert!(!limit(0).contains(&"UC-SB16"), "{:?}", limit(0));
    assert!(limit(1).contains(&"UC-SB16"), "{:?}", limit(1));
}

#[test]
fn a_receiver_in_reset_has_no_sideband_and_owes_nothing() {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.inject_parity_error(0);
    let idle = Dir::reset(g);
    for _ in 0..(9 * MS) {
        c.tick(&idle, &idle, S_ACTIVE, S_RESET);
    }
    assert!(!c.rule_ids().contains(&"UC-SB16"));
}
