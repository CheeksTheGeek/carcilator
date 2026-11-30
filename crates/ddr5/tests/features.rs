// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-DDR5: behaviour of the refresh management, MPSM, on-die ECC / ECS, PPR, ODT and DFE features at the pins that is not a timing rule
//! (the rules are in chk.rs / chk_cases). Names of the sources: JESD79-5 (2020 Jul) 4.12 (MPSM), 4.29 (PPR), 4.35-4.36 (ECC, ECS), 4.41 (RFM), 5.x (ODT).
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command as c;
use ddr5::Options;

/// MRR of register `ma`: the register byte from UI 8..15 of DQ0.
fn mr_read(b: &mut Bench, ma: u8) -> u8 {
    let t = b.mrr(ma);
    b.idle(100);
    let u = uis_at(b, t, 16);
    (8..16).fold(0u8, |a, k| a | (((u[k].0 & 1) as u8) << (k - 8)))
}

// ---------------------------------------------------------------------------------------------------------------- RFM (4.41)
#[test]
fn rfm_mr58_mr59_read_back_and_are_read_only() {
    let mut b = ready(x8());
    assert_eq!(mr_read(&mut b, 58), 0x69);
    assert_eq!(mr_read(&mut b, 59), 0x00);
    // MR58 / MR59 are read-only registers (Tables 136 / 138): an MRW is a violation and changes nothing
    b.mrw(58, 0);
    b.idle(60);
    let v = b.dev.take_violations();
    assert!(v.iter().all(|x| x.rule == ddr5::Rule::mr_reserved) && v.len() == 1, "{}", dump(&v));
    assert_eq!(mr_read(&mut b, 58), 0x69);
}

#[test]
fn rfm_threshold_decode_tables() {
    // Tables 376 / 379: RAAIMT 32..80 (half in FGR), RAAMMT 3x..6x (FGR 6x..12x)
    for (code, imt) in [(4u8, 32u32), (5, 40), (6, 48), (7, 56), (8, 64), (9, 72), (10, 80)] {
        for (mmt_code, mult) in [(3u8, 3u32), (4, 4), (5, 5), (6, 6)] {
            let mr58 = 1 | (code << 1) | (mmt_code << 5);
            let mut b = ready_opt(x8(), Options { mr58, ..Options::default() });
            assert_eq!((b.dev.raa_imt(), b.dev.raa_mmt()), (imt, mult * imt), "normal {mr58:#x}");
            b.mrw(4, 0x11);
            b.idle(60);
            assert_eq!((b.dev.raa_imt(), b.dev.raa_mmt()), (imt / 2, 2 * mult * (imt / 2)), "FGR {mr58:#x}");
        }
    }
    // RFU codes give 0 (the device does not enforce a threshold it cannot decode)
    let b = ready_opt(x8(), Options { mr58: 1 | (3 << 1) | (3 << 5), ..Options::default() });
    assert_eq!(b.dev.raa_imt(), 0);
}

#[test]
fn rfm_not_required_makes_rfm_a_plain_refresh() {
    // Table 241 note 27: with MR58 OP[0] = 0, CA9 is only required to be valid: the RFMab encoding executes as REFab
    let mut b = ready_opt(x8(), Options { mr58: 0, ..Options::default() });
    let c0 = b.cyc;
    b.cmd1(c::enc_rfmab());
    let k = b.dev.nck("tRFC1");
    gap(&mut b, c0, k - 1);
    b.act(bank(0, 0), 5);
    let v = finish(b);
    assert!(v.len() == 1 && v[0].rule == ddr5::Rule::tRFC1, "{}", dump(&v));
    // and no RAA enforcement: 200 ACTs to one bank
    let mut b = ready_opt(x8(), Options { mr58: 0, ..Options::default() });
    hammer(&mut b, bank(0, 0), 200);
    assert!(b.dev.take_violations().is_empty());
}

#[test]
fn raa_counter_tracks_acts_refs_and_self_refresh_keeps_it() {
    let mut b = ready(x8());
    hammer(&mut b, bank(1, 2), 40);
    let flat = 4 + 2;
    assert_eq!(b.dev.raa(flat), 40);
    b.cmd1(c::enc_refab(false, true));
    b.idle(b.dev.nck("tRFC1") + 2);
    assert_eq!(b.dev.raa(flat), 8, "REFab decrements by RAAIMT (32)");
    b.cmd1(c::enc_rfmab());
    b.idle(b.dev.nck("tRFC1") + 2);
    assert_eq!(b.dev.raa(flat), 0, "never below 0 (no pull-in)");
    hammer(&mut b, bank(1, 2), 10);
    b.multi(c::enc_sre(), b.dev.nck("tCSL"));
    b.idle(40);
    for _ in 0..3 {
        b.cycle(true, Some(c::enc_nop()));
    }
    b.idle(20);
    assert_eq!(b.dev.raa(flat), 10, "self refresh entry / exit does not change the RAA count (4.41)");
    assert!(b.dev.take_violations().is_empty());
}
