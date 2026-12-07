// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Adapter LSM power management (UCIe 4.0 3.5, 3.6): "Adapter LSM state transitions are coordinated with remote Link partner using {LinkMgmt.Adapter*} sideband messages", "All Adapter
//! LSMs ... must be in PM before RDI SM is transitioned to PM", "RDI SM must be in Active before Adapter LSM can begin negotiation to transition to Active", and the PM exit of step 3
//! ("the Adapter LSM PM exit is triggered from both sides"). Rules UC-PM6 and UC-PM7.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::link::Link;
use ucie::phy::{RDI_ACTIVE, RDI_L1, RDI_L2};
use ucie::pins::{Dir, Geometry, Level};
use ucie::sb;
use ucie::seq_table::*;

fn pair(total: u64, pa: &[u8], pb: &[u8]) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(total), Adapter::new(total));
    a.pm_plan = pa.to_vec();
    b.pm_plan = pb.to_vec();
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

fn run(l: &mut Link, ticks: u64, stop: impl Fn(&Link) -> bool) -> Checker {
    let mut chk = Checker::new(l.g, MS);
    let mut after = 0;
    let mut first_v = None;
    for _ in 0..ticks {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if first_v.is_none() && !chk.v.is_empty() {
            first_v = Some(l.t);
        }
        if first_v.is_some_and(|t0| l.t - t0 >= 3000) {
            break;
        }
        if after > 0 || stop(l) {
            after += 1;
            if after > 3000 {
                break;
            }
        }
    }
    chk
}

fn both_done(l: &Link) -> bool {
    l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done()
}

#[test]
fn the_adapters_negotiate_l1_and_l2_before_the_rdi_and_exit_l1_with_an_active_handshake() {
    let mut l = pair(60, &[RDI_L1, RDI_L2], &[RDI_L1, RDI_L2]);
    let chk = run(&mut l, 80_000_000, both_done);
    assert!(both_done(&l), "not done");
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.v);
    assert!(chk.pm_ad_rsp >= 2, "one Adapter response per PM round at least: {}", chk.pm_ad_rsp);
    assert_eq!(chk.pm_ad_nak, 0);
    assert_eq!(chk.pm_ad_exit, 2, "both Adapters answered the {{Req.Active}} of the one L1 exit");
    assert_eq!((chk.pm_l1_in, chk.pm_l2_in), (2, 2));
}

#[test]
fn a_partner_that_does_not_want_pm_answers_pmnak_and_the_rdi_never_asks() {
    // A wants L1, B has no PM plan: "Other Protocols are permitted to disable PM flows by always sending a PMNAK"
    let mut l = pair(60, &[RDI_L1], &[]);
    let chk = run(&mut l, 1_500_000, |_| false);
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.v);
    assert!(chk.pm_ad_nak >= 2, "the Adapter asks again after every PMNAK: {}", chk.pm_ad_nak);
    assert_eq!(chk.pm_l1_in, 0, "no RDI PM request follows a PMNAK");
    assert_eq!(l.ada.as_ref().unwrap().pm_stage, 0);
}

#[test]
fn an_rdi_pm_request_without_the_adapter_handshake_is_pm6_alone() {
    let mut l = pair(60, &[RDI_L1], &[RDI_L1]);
    l.ada.as_mut().unwrap().flt_pm_no_ad = true;
    let chk = run(&mut l, 80_000_000, both_done);
    assert_eq!(chk.rule_ids(), vec!["UC-PM6"], "{:?}", chk.v);
}

/// Module 1 asks {Adapter0.Req.L1} at tick 20 and sends {LinkMgmt.RDI.Req.L1} at tick 1100; module 0 answers {Adapter0.Rsp.L1} with the word starting at `t_rsp`.
fn pm6_at(t_rsp: u64) -> Vec<&'static str> {
    let mk = |n: &str| {
        let m = ucie::msg::by_name(n);
        sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
    };
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    s.pkt(20, 1, mk("LinkMgmt.Adapter0.Req.L1"), None);
    s.pkt(t_rsp, 0, mk("LinkMgmt.Adapter0.Rsp.L1"), None);
    s.pkt(1100, 1, mk("LinkMgmt.RDI.Req.L1"), None);
    s.run(t_rsp.max(1100) + 4000)
}

#[test]
fn the_rdi_request_is_ordered_after_the_adapter_response_to_the_tick() {
    // the checker decodes a word when its last bit is through: a response whose word starts later than the request word does is decoded after it (the boundary is calibrated, the
    // point is that it is a single tick)
    let first_bad = (1000..1200).find(|t| pm6_at(*t).contains(&"UC-PM6")).expect("a response that starts late enough must be reported");
    assert!(pm6_at(first_bad - 1).iter().all(|r| *r != "UC-PM6"), "one tick earlier the response is in time");
    assert!((1090..=1110).contains(&first_bad), "the boundary is the start of the request word: {first_bad}");
    assert!(pm6_at(400).iter().all(|r| *r != "UC-PM6"), "a response long before the request");
}

#[test]
fn an_adapter_active_request_outside_active_is_pm7_alone_and_the_boundary_is_one_tick() {
    let mk = || {
        let m = ucie::msg::by_name("LinkMgmt.Adapter0.Req.Active");
        sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
    };
    let run_at = |state_t: u64| {
        let mut s = Syn::new();
        s.state(5, 1, S_MBTRAIN_SPEEDIDLE, true).state(5, 0, S_MBTRAIN_SPEEDIDLE, true);
        s.state(state_t, 0, S_ACTIVE, true);
        s.tweak(|_, _, d| d.trk = Level::Lo);
        s.pkt(100, 0, mk(), None);
        s.run(3000)
    };
    // the request word is decoded about 640 ticks after it starts: the module must be in ACTIVE by then; the boundary is a single tick
    let t = (600..900).find(|t| run_at(*t).contains(&"UC-PM7")).expect("a module that enters ACTIVE late is reported");
    assert!(!run_at(t - 1).contains(&"UC-PM7"), "one tick earlier the module is in ACTIVE when the word is decoded");
    assert_eq!(run_at(t - 1), Vec::<&str>::new(), "and nothing else is reported");
    assert!((700..=780).contains(&t), "the boundary is the decode tick of the word: {t}");
    assert_eq!(run_at(900), vec!["UC-PM7"], "a module that is not in ACTIVE at all reports UC-PM7 alone");
    assert_eq!(run_at(10_000), vec!["UC-PM7"]);
}

#[test]
fn the_checker_state_is_clean_for_idle_pins() {
    // sanity of the harness used above: an idle Syn without packets reports nothing of the new rules
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d: &mut Dir| d.trk = Level::Lo);
    let ids = s.run(2000);
    assert!(!ids.contains(&"UC-PM6") && !ids.contains(&"UC-PM7"));
}
