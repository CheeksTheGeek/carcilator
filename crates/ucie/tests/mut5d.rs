// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fourth batch of tests for the survivors of the round 5 source mutation: SBFE negotiation and the register compare (which reads are judged, which are volatile).

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{CI_ACM, CI_TEST_STATUS};
use ucie::pins::{Geometry, Level};
use ucie::rules::Rule;
use ucie::sb;
use ucie::seq_table::*;

fn id(r: Rule) -> &'static str {
    r.id()
}

/// 4.5.3.3.1.1: {MBINIT.PARAM SBFE req} follows only when SFES was negotiated: the partner's configuration response AND this module's own request carried SFES (both conjuncts).
#[test]
fn an_sbfe_request_needs_sfes_in_this_modules_request_and_in_the_partners_response() {
    const SFES: u64 = 1 << 14;
    // (module 0's request has SFES, module 1's response has SFES)
    for (req0, rsp1, bad) in [(false, false, true), (true, false, true), (false, true, true), (true, true, false)] {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_state(0, S_MBINIT_PARAM);
        c.assume_state(1, S_MBINIT_PARAM);
        c.inject(0, "MBINIT.PARAM configuration req", 0, if req0 { SFES } else { 0 });
        c.inject(1, "MBINIT.PARAM configuration resp", 0, if rsp1 { SFES } else { 0 });
        c.inject(0, "MBINIT.PARAM SBFE req", 0, 0);
        assert_eq!(c.rule_ids().contains(&id(Rule::SfesNeg)), bad, "request SFES {req0}, partner's response SFES {rsp1}: {:?}", c.v);
    }
}

/// A register read at `addr` (memory space when `mem`, else configuration space) from module 0, completed by module 1 with `data`.
fn read_value(mem: bool, addr: u32, data: u32) -> Vec<&'static str> {
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    let h = sb::reg_req_hdr(if mem { sb::OP_MEM_RD32 } else { sb::OP_CFG_RD32 }, sb::SRC_ADAPTER, 3, 0xf, addr, None);
    let cpl = sb::cpl_hdr(sb::OP_CPL32, 3, 0xf, sb::ST_SC, Some(u64::from(data)));
    s.pkt(100, 0, h, None).pkt(1500, 1, cpl, Some(u64::from(data)));
    s.run(4000)
}

fn any_rg(ids: &[&'static str]) -> bool {
    ids.iter().any(|i| i.starts_with("UC-RG"))
}

/// 9.5: an address that no register block covers is judged by nobody here: a successful completion with any data is no register rule violation (the checker cannot know the value).
#[test]
fn a_successful_read_completion_of_an_unmapped_address_is_not_compared() {
    let ids = read_value(true, 0x20_0000, 0x1234);
    assert!(!any_rg(&ids), "{ids:?}");
}

/// 9.5.4.4.3: the Adapter Test Status is driven by hardware: its read is not compared; the Adapter Compliance Control next to it is (a read of a value the checker never saw written is UC-RG1).
#[test]
fn the_adapter_test_status_is_volatile_and_its_neighbours_are_not() {
    let base = 0x10_0000u32;
    let ids = read_value(true, base + CI_TEST_STATUS, 0x5);
    assert!(!any_rg(&ids), "volatile status: {ids:?}");
    let ids = read_value(true, base + CI_ACM, 0x1);
    assert!(ids.contains(&id(Rule::RgRead)), "compliance control read back wrong: {ids:?}");
    // a read of a value that matches is quiet
    assert!(!any_rg(&read_value(true, base + CI_ACM, 0x0)));
}
