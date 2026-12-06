// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Adapter Compliance Mode and Link State Injection (UCIe 4.0 9.5.4.4.1, 9.5.4.4.3 .. 9.5.4.4.5, 11.2) between two Rust dies.

mod common;
use common::*;
use ucie::d2d::{CI_ACM, CI_FLIT_TX, CI_TEST_STATUS};
use ucie::phy::RDI_ACTIVE;

fn status(l: &ucie::link::Link, i: usize) -> u32 {
    let a = if i == 0 { l.ada.as_ref() } else { l.adb.as_ref() }.unwrap();
    a.regs.read(2, CI_TEST_STATUS)
}

#[test]
fn a_register_write_takes_effect_at_the_next_retrain_entry() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    assert_eq!(l.ada.as_ref().unwrap().acm, 0);
    creg(&mut l, &mut chk, 0, CI_ACM, 2);
    comp_steps(&mut l, &mut chk, 20_000);
    assert_eq!(l.ada.as_ref().unwrap().acm, 0, "no Retrain entry yet: the write has no effect");
    assert_eq!(status(&l, 0) & 1, 0);
    comp_enter(&mut l, &mut chk, 2, 2);
    assert_eq!((l.ada.as_ref().unwrap().acm, l.adb.as_ref().unwrap().acm), (2, 2));
    assert_eq!((status(&l, 0) & 1, status(&l, 1) & 1), (1, 1), "Compliance Status");
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn reserved_mode_11b_means_normal() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    creg(&mut l, &mut chk, 0, CI_ACM, 3);
    creg(&mut l, &mut chk, 1, CI_ACM, 3);
    l.ada.as_mut().unwrap().request_retrain();
    comp_steps(&mut l, &mut chk, 80_000);
    assert!(l.a.stats.retrains + l.b.stats.retrains >= 1);
    assert_eq!((l.ada.as_ref().unwrap().acm, l.adb.as_ref().unwrap().acm), (0, 0));
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}

#[test]
fn adapter_compliance_stops_protocol_traffic_and_the_handshake_phase() {
    let (mut l, mut chk) = comp_start(5000, 2_000);
    let before = l.ada.as_ref().unwrap().cnt.payload_tx;
    assert!(before > 20 && before < 4000, "traffic is in progress ({before})");
    comp_enter(&mut l, &mut chk, 2, 2);
    let at = (l.ada.as_ref().unwrap().cnt.payload_tx, l.adb.as_ref().unwrap().cnt.payload_tx);
    comp_steps(&mut l, &mut chk, 60_000);
    let now = (l.ada.as_ref().unwrap().cnt.payload_tx, l.adb.as_ref().unwrap().cnt.payload_tx);
    assert_eq!(at, now, "no new protocol flit in Adapter Compliance Mode");
    assert_eq!(l.ada.as_ref().unwrap().fdi_sample().sts, ucie::ifc::RESET, "FDI stays in Reset");
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn phy_only_mode_injects_nothing_and_adapter_compliance_injects_test_flits() {
    // 01b: Flit Tx Injection enabled but no Test flit goes out
    let (mut l, mut chk) = comp_start(1000, 100_000);
    comp_enter(&mut l, &mut chk, 1, 1);
    creg(&mut l, &mut chk, 0, CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 10 << 6);
    comp_steps(&mut l, &mut chk, 30_000);
    assert_eq!(l.ada.as_ref().unwrap().ci.inj_test, 0);
    // 10b: the same register injects
    let (mut l, mut chk) = comp_start(1000, 100_000);
    comp_enter(&mut l, &mut chk, 2, 2);
    creg(&mut l, &mut chk, 0, CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 10 << 6);
    comp_steps(&mut l, &mut chk, 30_000);
    assert_eq!(l.ada.as_ref().unwrap().ci.inj_test, 10);
    assert_eq!(l.adb.as_ref().unwrap().ci.test_rx, 10);
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn a_link_state_request_is_injected_and_answered_by_a_response_injection() {
    for (req, rsp) in [(1u32, 1u32), (4, 4), (8, 8), (9, 9), (0xC, 0xC), (4, 2)] {
        let (mut l, mut chk) = comp_start(300, 1_000);
        comp_enter(&mut l, &mut chk, 2, 2);
        // die B answers the request with the Link Response, die A injects the request
        creg(&mut l, &mut chk, 1, LSI[0], lsi_val(true, 1, req, rsp));
        creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, req, 0));
        comp_steps(&mut l, &mut chk, 30_000);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert_eq!((a.lsi[0].inj_req, b.lsi[0].inj_rsp), (1, 1), "request {req:x} response {rsp:x}");
        assert_eq!(status(&l, 0) >> 5 & 1, 1, "request injection status");
        assert_eq!(status(&l, 1) >> 6 & 1, 1, "response injection status");
        assert_eq!(a.lsi[0].discarded, u64::from(req != rsp), "an unexpected response is discarded");
        assert!(chk.rule_ids().is_empty(), "request {req:x} response {rsp:x}: {:?} {:?}", chk.rule_ids(), chk.v);
    }
}

#[test]
fn the_enable_transition_clears_the_status_and_a_missing_response_times_out_after_8_ms() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    comp_enter(&mut l, &mut chk, 2, 2);
    creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, 1, 0));
    comp_steps(&mut l, &mut chk, 10_000);
    assert_eq!(status(&l, 0) >> 5 & 1, 1);
    assert_eq!(l.ada.as_ref().unwrap().lsi[0].timeouts, 0, "within the window");
    comp_steps(&mut l, &mut chk, 8 * MS);
    assert_eq!(l.ada.as_ref().unwrap().lsi[0].timeouts, 1, "no response for 8 ms");
    // disable and enable again: the status is cleared by the 0b -> 1b transition, a second request goes out
    creg(&mut l, &mut chk, 0, LSI[0], 0);
    comp_steps(&mut l, &mut chk, 100);
    creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, 4, 0));
    comp_steps(&mut l, &mut chk, 10);
    assert_eq!(l.ada.as_ref().unwrap().lsi[0].inj_req, 2);
}

#[test]
fn link_state_injection_has_no_effect_outside_adapter_compliance_mode() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, 1, 0));
    comp_steps(&mut l, &mut chk, 20_000);
    assert_eq!(l.ada.as_ref().unwrap().lsi[0].inj_req, 0);
    assert_eq!(status(&l, 0) >> 5 & 1, 0);
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}

#[test]
fn force_link_reset_takes_the_link_through_trainerror_and_a_compliance_mode_survives_it() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    comp_enter(&mut l, &mut chk, 2, 2);
    creg(&mut l, &mut chk, 0, CI_ACM, 2 | 4);
    comp_steps(&mut l, &mut chk, 300_000);
    assert!(chk.trainerrors >= 1, "the Link went through TRAINERROR");
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.acm, b.acm), (2, 2), "the compliance mode and the registers are kept");
    assert_eq!(a.regs.read(2, CI_ACM) & 3, 2);
    assert!(l.a.rdi_sts == RDI_ACTIVE && l.b.rdi_sts == RDI_ACTIVE);
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

// ---- the rules at their limits, on a bare checker --------------------------------------------------------------------------------------------------------------------------------

use ucie::chk::Checker;
use ucie::pins::Geometry;

fn bare(mode_a: u8, mode_b: u8) -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, ucie::seq_table::S_ACTIVE);
    c.assume_state(1, ucie::seq_table::S_ACTIVE);
    c.assume_acm(0, mode_a);
    c.assume_acm(1, mode_b);
    c
}

#[test]
fn exactly_one_request_per_enable_is_legal_a_second_is_not_until_the_enable_is_written_again() {
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI0, lsi_val(true, 0, 4, 0));
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP3"], "the second request of one enable");
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI0, lsi_val(true, 0, 4, 0));
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    c.local_write(0, ucie::d2d::CI_LSI0, 0);
    c.local_write(0, ucie::d2d::CI_LSI0, lsi_val(true, 0, 4, 0));
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    assert!(c.rule_ids().is_empty(), "a new 0b -> 1b transition allows one more: {:?}", c.rule_ids());
}

#[test]
fn a_request_that_is_not_the_link_request_field_or_not_enabled_is_reported() {
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI0, lsi_val(true, 0, 4, 0));
    c.inject(0, "LinkMgmt.Adapter0.Req.L2", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP3"]);
    let mut c = bare(2, 2);
    c.inject(0, "LinkMgmt.Adapter0.Req.Active", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP3"], "no enable");
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI0, lsi_val(true, 1, 1, 1));
    c.inject(0, "LinkMgmt.Adapter0.Req.Active", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP3"], "Injection Type 1b injects no request");
}

#[test]
fn one_response_for_each_matching_request_and_no_more() {
    let mut c = bare(0, 2);
    c.local_write(1, ucie::d2d::CI_LSI0, lsi_val(true, 1, 4, 4));
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    c.inject(0, "LinkMgmt.Adapter0.Req.L2", 0, 0);
    c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
    c.inject(1, "LinkMgmt.Adapter0.Rsp.L1", 0, 0);
    c.inject(1, "LinkMgmt.Adapter0.Rsp.L1", 0, 0);
    assert!(c.rule_ids().is_empty(), "two matching requests, two responses: {:?}", c.rule_ids());
    c.inject(1, "LinkMgmt.Adapter0.Rsp.L1", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP4"], "a third response");
    let mut c = bare(0, 2);
    c.local_write(1, ucie::d2d::CI_LSI0, lsi_val(true, 1, 4, 4));
    c.inject(1, "LinkMgmt.Adapter0.Rsp.L1", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP4"], "a response before any request");
}

#[test]
fn stack_1_registers_govern_the_stack_1_messages() {
    // (the bare checker has no multiplexed stacks, so UC-ST2 also names the Stack 1 message; UC-CP3 is judged on the Stack 1 register)
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI1, lsi_val(true, 0, 8, 0));
    c.inject(0, "LinkMgmt.Adapter1.Req.L2", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-ST2"]);
    let mut c = bare(2, 2);
    c.local_write(0, ucie::d2d::CI_LSI1, lsi_val(true, 0, 8, 0));
    c.inject(0, "LinkMgmt.Adapter0.Req.L2", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-CP3"], "stack 0 is not enabled");
}

#[test]
fn an_unsolicited_response_and_parameter_exchange_in_a_compliance_mode_are_reported_by_their_own_rules() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    l.ada.as_mut().unwrap().flt_comp = Some(ucie::d2d::CompFlt::UnsolicitedResponse);
    comp_enter(&mut l, &mut chk, 2, 2);
    creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, 1, 0));
    comp_steps(&mut l, &mut chk, 30_000);
    assert_eq!(chk.rule_ids(), vec!["UC-CP4"]);
}

#[test]
fn nop_retrain_and_reserved_encodings_name_no_message() {
    for enc in [0u32, 2, 3, 5, 0xB, 0xD, 0xF] {
        let (mut l, mut chk) = comp_start(300, 1_000);
        comp_enter(&mut l, &mut chk, 2, 2);
        creg(&mut l, &mut chk, 0, LSI[0], lsi_val(true, 0, enc, 0));
        comp_steps(&mut l, &mut chk, 2_000);
        assert_eq!(l.ada.as_ref().unwrap().lsi[0].inj_req, 0, "encoding {enc:x}");
        assert!(chk.rule_ids().is_empty());
    }
}
