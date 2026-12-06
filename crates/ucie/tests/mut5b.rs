// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Second batch of tests for the survivors of the round 5 source mutation (register completions, PM request quiet condition).

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::pins::{Dir, Geometry, Level};
use ucie::rules::Rule;
use ucie::sb;
use ucie::seq_table::*;

fn id(r: Rule) -> &'static str {
    r.id()
}

/// A register read at `cfg 0x10` (UCIe Link Control: no bit set at reset) from module 0 and the completion `cpl` from module 1.
fn read_then(cpl: u64, cpl_data: Option<u64>) -> Vec<&'static str> {
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    let h = sb::reg_req_hdr(sb::OP_CFG_RD32, sb::SRC_ADAPTER, 3, 0xf, 0x10, None);
    s.pkt(100, 0, h, None).pkt(1500, 1, cpl, cpl_data);
    s.run(4000)
}

/// 7.1.2.1, Table 7-7: a completion is judged on its status AND on its form; either alone is UC-SB12 (mutant `&&`).
#[test]
fn a_completion_with_a_bad_status_or_a_bad_form_alone_is_sb12() {
    let ok = sb::cpl_hdr(sb::OP_CPL32, 3, 0xf, sb::ST_SC, Some(0));
    assert!(!read_then(ok, Some(0)).contains(&id(Rule::SbCpl)), "a good completion");
    // a reserved status with the opcode of a read completion with data
    let bad_status = sb::cpl_hdr(sb::OP_CPL32, 3, 0xf, 3, Some(0));
    assert!(read_then(bad_status, Some(0)).contains(&id(Rule::SbCpl)), "reserved status");
    // a good status with the opcode of a completion without data (a read needs the 32-bit form)
    let bad_form = sb::cpl_hdr(sb::OP_CPL, 3, 0xf, sb::ST_SC, None);
    assert!(read_then(bad_form, None).contains(&id(Rule::SbCpl)), "form of a write completion for a read");
}

/// A read completion that carries no data word reads as 0: against a register that reads 0 it is not a register defect.
#[test]
fn a_read_completion_without_a_data_word_is_compared_as_zero() {
    let cpl = sb::cpl_hdr(sb::OP_CPL32, 3, 0xf, sb::ST_SC, None);
    let ids = read_then(cpl, None);
    assert!(!ids.iter().any(|i| i.starts_with("UC-RG")), "{ids:?}");
}

/// 10.1.7: a PM request needs no unacknowledged flit of either module: this module's AND the partner's (mutant `&&` -> `||` of the quiet condition).
#[test]
fn a_pm_request_is_quiet_only_when_both_modules_flits_are_acknowledged() {
    let g = Geometry::STD16;
    let req = |busy: Option<usize>| {
        let mut c = Checker::new(g, MS);
        c.assume_state(0, S_ACTIVE);
        c.assume_state(1, S_ACTIVE);
        if let Some(m) = busy {
            // module `m` sent flit 1 that nobody acknowledged
            c.feed_flit(m, &ucie::d2d::build(&[1, 2, 3], ucie::d2d::Hdr { pid: 1, stack: false, dlp_kind: false, ftype: 0, an: ucie::d2d::AN_EXPLICIT, seq: 1 }));
        }
        c.assume_pm_adapter(0, ucie::phy::RDI_L1);
        c.inject(0, "LinkMgmt.RDI.Req.L1", 0, 0);
        c.rule_ids()
    };
    assert!(!req(None).contains(&id(Rule::PmRequest)), "quiet link");
    assert!(req(Some(0)).contains(&id(Rule::PmRequest)), "the requester has an unacknowledged flit");
    assert!(req(Some(1)).contains(&id(Rule::PmRequest)), "the partner has an unacknowledged flit");
    let _ = Dir::reset(g);
}
