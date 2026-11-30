// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-DDR5: behaviour of the refresh management, MPSM, on-die ECC / ECS, PPR, ODT and DFE features at the pins that is not a timing rule
//! (the rules are in chk.rs / chk_cases). Names of the sources: JESD79-5 (2020 Jul) 4.12 (MPSM), 4.29 (PPR), 4.35-4.36 (ECC, ECS), 4.41 (RFM), 5.x (ODT).
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command as c;
use ddr5::Options;

fn open_bank(b: &mut Bench) {
    b.act(bank(0, 0), 5);
    b.idle(b.dev.nck("tRCD") + 2);
}

fn pat(base: u16) -> Vec<u16> {
    (0..16).map(|i| base + i as u16).collect()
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

// ---------------------------------------------------------------------------------------------------------------- MPSM (4.12)
const MPSM_ON: u8 = 0x1c;
const MPSM_OFF: u8 = 0x14;

#[test]
fn mpsm_idle_ignores_everything_but_mrw_pde_sre() {
    let mut b = ready(x8());
    b.mrw(2, MPSM_ON);
    b.idle(80);
    assert!(b.dev.in_mpsm());
    // commands that would be violations (a read of a bank that is not open, a PRE, a REF, MPC) are ignored silently, ACT does not open the bank
    b.act(bank(0, 0), 5);
    b.idle(60);
    b.rd(bank(0, 0), 0, false, false);
    b.idle(60);
    b.cmd1(c::enc_refab(false, true));
    b.idle(60);
    b.mpc(ddr5::command::mpc::ZQ_LATCH);
    b.idle(60);
    assert!(b.dev.banks().iter().all(|x| !x.open), "ACT was ignored");
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
    // MRW is executed: leave MPSM, then the ACT is no longer ignored
    b.mrw(2, MPSM_OFF);
    b.idle(b.dev.nck("tMRD") + 2);
    assert!(!b.dev.in_mpsm());
    b.act(bank(0, 0), 5);
    b.idle(20);
    assert!(b.dev.banks()[0].open);
    assert!(finish(b).is_empty());
}

#[test]
fn mpsm_power_down_and_deep_power_down_return_to_mpsm_idle() {
    let mut b = ready(x8());
    b.mrw(2, MPSM_ON);
    b.idle(80);
    // MPSM power down: PDE / PDX, tXP, still in MPSM
    b.cmd1(c::enc_pde(false));
    b.idle(b.dev.nck("tPD") + 4);
    b.cmd1(c::enc_nop());
    b.idle(b.dev.nck("tXP") + 2);
    assert!(b.dev.in_mpsm());
    // MPSM deep power down: SRE / SRX (tXS), still in MPSM, and MRW exits
    b.multi(c::enc_sre(), b.dev.nck("tCSL"));
    b.idle(40);
    for _ in 0..3 {
        b.cycle(true, Some(c::enc_nop()));
    }
    b.idle(b.dev.nck("tXS") + 2);
    assert!(b.dev.in_mpsm());
    b.mrw(2, MPSM_OFF);
    b.idle(b.dev.nck("tMRD") + 2);
    assert!(!b.dev.in_mpsm());
    let v = finish(b);
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn mpsm_suspends_the_refresh_obligation_and_loses_the_array() {
    // 4.12: refresh need not be issued in MPSM, data retention is not guaranteed (the array reads unknown after it, defined here), MRs are kept
    let mut b = ready(x8());
    b.mrw(10, 0x33);
    b.idle(60);
    open_bank(&mut b);
    b.wr(bank(0, 0), 0, false, false, false, &pat(0x10), None);
    b.idle(150);
    b.pre(bank(0, 0));
    b.idle(b.dev.nck("tRP") + 2);
    b.cmd1(c::enc_refab(false, true));
    b.idle(b.dev.nck("tRFC1") + 2);
    b.mrw(2, MPSM_ON);
    b.idle(80);
    b.idle(20 * 3_900_000 / b.tck);
    b.mrw(2, MPSM_OFF);
    b.idle(b.dev.nck("tMRD") + 2);
    open_bank(&mut b);
    let u = read_uis(&mut b, bank(0, 0), 0, false, 16);
    assert!(u.iter().all(|&(_, x, _)| x == 0xff), "data is lost: {u:?}");
    b.pre(bank(0, 0));
    b.idle(b.dev.nck("tRP") + 2);
    assert_eq!(mr_read(&mut b, 10), 0x33, "mode registers are preserved");
    let v = finish(b);
    assert!(v.is_empty(), "no tREFI violation for the time in MPSM: {}", dump(&v));
    // control: the same idle time outside MPSM is a refresh violation
    let mut b = ready(x8());
    b.cmd1(c::enc_refab(false, true));
    b.idle(b.dev.nck("tRFC1") + 2);
    b.idle(20 * 3_900_000 / b.tck);
    b.act(bank(0, 0), 5);
    let v = finish(b);
    assert!(v.iter().any(|x| x.rule == ddr5::Rule::tREFI_postpone), "{}", dump(&v));
}

#[test]
fn mpsm_device_15_bit_needs_pda_enumerate_id_15() {
    // Table 276: MR2 OP[5] enters MPSM only on the device whose MR1 Enumerate ID is 1111
    let mut b = ready(x8());
    b.mpc(ddr5::command::mpc::ENTER_PDA_ENUM);
    b.idle(60);
    b.mpc(ddr5::command::mpc::PDA_ENUM_ID | 3);
    b.idle(60);
    b.mpc(ddr5::command::mpc::EXIT_PDA_ENUM);
    b.idle(60);
    b.mrw(2, 0x34);
    b.idle(80);
    assert!(!b.dev.in_mpsm(), "enumerate ID 3");
    b.mrw(2, 0x14);
    b.idle(80);
    let mut b = ready(x8());
    b.mrw(2, 0x34);
    b.idle(80);
    assert!(b.dev.in_mpsm(), "enumerate ID 15 (default)");
}

// ---------------------------------------------------------------------------------------------------------------- DFE registers (3.5.74-3.5.79)
#[test]
fn dfe_registers_store_and_read_back_and_reject_reserved_codes() {
    let mut b = ready(x8());
    // MR111 global enables, per pin gain (MA 0x80 DQL0) and taps 1..4 (0x81..0x84): the largest legal steps
    for (ma, op) in [(111u8, 0x1fu8), (0x80, 0x0b), (0x81, 0xe8), (0x82, 0xcf), (0x83, 0xcc), (0x84, 0x89), (0x70, 0x03), (0xb8, 0x02)] {
        b.mrw(ma, op);
        b.idle(60);
        assert_eq!(mr_read(&mut b, ma), op, "MR{ma}");
    }
    assert!(b.dev.take_violations().is_empty());
    // reserved: gain step 4, tap steps beyond 40 / 15 / 12 / 9, RFU bits, the unused addresses MA[2:0] = 5..7, MR111 OP[7:5]
    for (ma, op) in [(0x80u8, 0x04u8), (0x81, 41), (0x82, 16), (0x83, 13), (0x84, 10), (0x80, 0x10), (0x85, 0x01), (0x87, 0x00), (111, 0x20)] {
        b.mrw(ma, op);
        b.idle(60);
        let v = b.dev.take_violations();
        assert!(v.len() == 1 && v[0].rule == ddr5::Rule::mr_reserved, "MR{ma:#x} {op:#x}: {}", dump(&v));
    }
    assert_eq!(mr_read(&mut b, 0x81), 0xe8, "a rejected MRW keeps the old value");
    // the registers of pins the component does not have: x8 has DML and DQL0-7 only (no DMU = 0x78, no DQU = 0xc0..)
    for ma in [0x78u8, 0xc0, 0xf8] {
        b.mrw(ma, 0);
        b.idle(60);
        let v = b.dev.take_violations();
        assert!(v.len() == 1 && v[0].rule == ddr5::Rule::mr_reserved, "MR{ma:#x}: {}", dump(&v));
    }
    // x4: DQL0-3 only; x16: everything
    let mut b = ready(cfg(ddr5::Width::X4, 4800, 'B'));
    b.mrw(0x98, 0x00); // DQL3
    b.idle(60);
    b.mrw(0xa0, 0x00); // DQL4
    b.idle(60);
    b.mrw(0x70, 0x00); // DML
    b.idle(60);
    assert_eq!(b.dev.take_violations().len(), 2);
    let mut b = ready(cfg(ddr5::Width::X16, 4800, 'B'));
    b.mrw(0xf8, 0x03);
    b.idle(60);
    b.mrw(0x78, 0x03);
    b.idle(60);
    assert!(b.dev.take_violations().is_empty());
}
