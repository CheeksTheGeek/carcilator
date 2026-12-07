// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests added for the survivors of the round 5 source mutation of `chk.rs` (the mutant ids are in `docs/ref/ucie/mutation-report.md`): each pins one condition of a rule at its
//! boundary or with one of two conjuncts only.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::msg;
use ucie::pins::{Dir, Geometry, Level};
use ucie::rules::Rule;
use ucie::sb;
use ucie::seq_table::*;

fn phy_req(name: &str) -> u64 {
    let m = msg::by_name(name);
    sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, None)
}

fn adapter_req(name: &str) -> u64 {
    let m = msg::by_name(name);
    sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
}

fn id(r: Rule) -> &'static str {
    r.id()
}

/// 4.5.3.1: RESET lasts at least 4 ms. A RESET the checker joins at tick 1 (not at tick 0, the power-up RESET) is judged: st_t0 > 0 (mutant `> 1`).
#[test]
fn a_reset_entered_at_tick_1_still_lasts_4_ms() {
    let mut s = Syn::new();
    s.state(1, 0, S_RESET, true).state(100, 0, S_SBINIT, false);
    assert!(s.run(400).contains(&id(Rule::LtResetDwell)));
    // the power-up RESET (entered at tick 0) is not judged
    let mut s = Syn::new();
    s.state(100, 0, S_SBINIT, false);
    assert!(!s.run(400).contains(&id(Rule::LtResetDwell)));
}

/// 4.5.3.3: a state is left only after the final handshake in both directions: this module's request answered AND the partner's request answered by this module; one conjunct alone is
/// not enough (mutant `||`).
#[test]
fn leaving_a_state_after_the_final_handshake_of_one_direction_only_is_lt_exit() {
    let (rq, rs) = (phy_req("MBINIT.CAL Done req"), phy_req("MBINIT.CAL Done resp"));
    for asker in [0usize, 1] {
        let mut s = Syn::new();
        s.state(5, 0, S_MBINIT_CAL, true).state(5, 1, S_MBINIT_CAL, true);
        s.pkt(100, asker, rq, None).pkt(1500, 1 - asker, rs, None);
        s.state(4000, 0, S_MBINIT_REPAIRCLK, false);
        assert!(s.run(5000).contains(&id(Rule::LtExit)), "only module {asker}'s request was answered");
    }
    // both directions: no report of this rule
    let mut s = Syn::new();
    s.state(5, 0, S_MBINIT_CAL, true).state(5, 1, S_MBINIT_CAL, true);
    s.pkt(100, 0, rq, None).pkt(100, 1, rq, None).pkt(1500, 1, rs, None).pkt(1500, 0, rs, None).state(4000, 0, S_MBINIT_REPAIRCLK, false);
    assert!(!s.run(5000).contains(&id(Rule::LtExit)));
}

/// 7.1.2: a sideband request that is never answered is UC-SB14 after 12 ms (the 8 ms timeout plus 50 %), for messages as well as register accesses.
#[test]
fn an_unanswered_link_management_request_is_reported_after_12_ms() {
    let limit = 8 * MS * 3 / 2;
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    s.pkt(100, 0, adapter_req("LinkMgmt.Adapter0.Req.Active"), None);
    assert!(!s.run(100 + limit - 2_000).contains(&id(Rule::SbTimeout)), "before the limit");
    assert!(s.run(100 + limit + 4_000).contains(&id(Rule::SbTimeout)), "after the limit");
}

/// 4.1.5: a sideband pin that is X is UC-PN2.
#[test]
fn a_sideband_pin_at_x_is_pn2() {
    for data in [true, false] {
        let mut s = Syn::new();
        s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
        s.tweak(move |t, i, d| {
            d.trk = Level::Lo;
            if t == 500 && i == 0 {
                if data {
                    d.sb_d = Level::X;
                } else {
                    d.sb_ck = Level::X;
                }
            }
        });
        assert!(s.run(2_000).contains(&id(Rule::PnX)), "data pin X: {data}");
    }
}

/// 10.1.7: PM entry needs both responses: this module's own and the partner's (mutant `||`).
#[test]
fn pm_entry_with_one_response_only_is_pm3() {
    let g = Geometry::STD16;
    for first in [0usize, 1] {
        let mut c = Checker::new(g, MS);
        c.assume_state(0, S_ACTIVE);
        c.assume_state(1, S_ACTIVE);
        c.inject(first, "LinkMgmt.RDI.Rsp.L1", 0, 0);
        let idle = Dir::reset(g);
        let (a, b) = if first == 0 { (S_L1, S_ACTIVE) } else { (S_ACTIVE, S_L1) };
        c.tick(&idle, &idle, a, b);
        assert!(c.rule_ids().contains(&id(Rule::PmEntry)), "only module {first} sent a response: {:?}", c.v);
    }
    // both responses: no report of this rule
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.inject(0, "LinkMgmt.RDI.Rsp.L1", 0, 0);
    c.inject(1, "LinkMgmt.RDI.Rsp.L1", 0, 0);
    let idle = Dir::reset(g);
    c.tick(&idle, &idle, S_L1, S_L1);
    assert!(!c.rule_ids().contains(&id(Rule::PmEntry)), "{:?}", c.v);
}
