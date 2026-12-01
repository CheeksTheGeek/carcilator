// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh management (JESD239F §6.13, Tables 94-102): the RAA counts the host is held to (ACT +1, REF / RFM decrements, RAAMMT), adaptive RFM levels, the
//! reset after tRAASRF in self refresh, directed RFM (the DRFM sample of PREpb, DRFMpb, tDRFM, the 1024 per row limit) and the Info Read registers 4 - 7.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::mgmt::Feat;
use gddr7::*;

fn up(feat: Feat, extra: &[(u8, u16)]) -> (Bench, Lats) {
    let mut cfg = Config::new(250, Density::Gb16).unwrap();
    cfg.options.feat = feat;
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, extra);
    b.take_violations();
    (b, l)
}

/// ACT, wait tRAS, PRE (the DRFM bit as given: false = sample the row when DRFM is enabled), wait tRP. Returns the next free cycle.
fn act_pre(b: &mut Bench, bank: u8, row: u32, drfm_bit: bool) {
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank, row });
    let c2 = c + tm.tras_min.max(20) + 4;
    b.row(c2, RowCmd::Prepb { bank, drfm: drfm_bit });
    b.idle_to(c2 + tm.trp + 4);
}

fn rules(b: &mut Bench) -> Vec<Rule> {
    b.take_violations().iter().map(|v| v.rule).collect()
}

#[test]
fn raa_count_follows_act_ref_rfm_and_never_exceeds_raammt() {
    let (mut b, _) = up(Feat::default(), &[]);
    // the generic device: RAAIMT 16, RAAMMT 6 x 16 = 96, RAADEC 1.0 x
    for i in 0..96 {
        act_pre(&mut b, 3, i, true);
    }
    assert_eq!(b.dev.raa()[3], 96);
    assert!(rules(&mut b).is_empty(), "96 ACTs reach RAAMMT without exceeding it");
    act_pre(&mut b, 3, 200, true);
    assert_eq!(rules(&mut b), vec![Rule::RAAMMT], "the 97th ACT would exceed RAAMMT");
    assert_eq!(b.dev.raa()[3], 96, "the count stays at RAAMMT");
    // REFpb of bank 3 decrements by RAADEC x RAAIMT = 16; other banks are not touched
    act_pre(&mut b, 4, 1, true);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refpb { bank: 3 });
    b.idle_to(c + b.dev.timings().trfcpb + 4);
    assert_eq!((b.dev.raa()[3], b.dev.raa()[4]), (80, 1));
    // RFMpb decrements by RAAIMT = 16 in its bank, down to 0 and not below
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmpb { bank: 4, drfm: true });
    b.idle_to(c + b.dev.timings().trfmpb + 4);
    assert_eq!(b.dev.raa()[4], 0, "no negative RAA count");
    // RFMab: all banks
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmab);
    b.idle_to(c + b.dev.timings().trfmab + 4);
    assert_eq!(b.dev.raa()[3], 64);
    // REFab: all banks by RAADEC x RAAIMT
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refab { tr: true });
    b.idle_to(c + b.dev.timings().trfcab + 4);
    assert_eq!(b.dev.raa()[3], 48);
    assert!(rules(&mut b).is_empty());
}

#[test]
fn half_raadec_halves_the_ref_credit() {
    let f = Feat::parse("rfm=1:1:1:1").unwrap(); // RAAIMT 20, RAAMMT 8 x 20 = 160, RAADEC 0.5 x -> 10 per REF
    let (mut b, _) = up(f, &[]);
    for i in 0..12 {
        act_pre(&mut b, 0, i, true);
    }
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refab { tr: true });
    b.idle_to(c + b.dev.timings().trfcab + 4);
    assert_eq!(b.dev.raa()[0], 2);
    assert_eq!(b.dev.ird_byte(4), 0b0110_1001, "RFM required, RAADEC 1B, RAAMMT 01B, RAAIMT 001B");
}

#[test]
fn a_device_that_does_not_require_rfm_ignores_rfm_commands() {
    let (mut b, _) = up(Feat::parse("rfm=0:0:0:0").unwrap(), &[]);
    for i in 0..120 {
        act_pre(&mut b, 1, i, true);
    }
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmab);
    b.row(c + 4, RowCmd::Act { bank: 2, row: 1 }); // RNOP: no tRFMab against the ACT
    b.idle_to(c + 40);
    assert!(rules(&mut b).iter().all(|r| *r != Rule::RAAMMT && *r != Rule::tRFMab), "no RAA bookkeeping and no tRFMab");
    assert_eq!(b.dev.ird_byte(4) & 0x40, 0, "IRA 4 DQ6 = 0B");
}

#[test]
fn adaptive_rfm_levels_and_the_level_change_rule() {
    let f = Feat::parse("arfm=0:0:0+3:1:1+6:3:0").unwrap();
    let (mut b, _) = up(f, &[]);
    assert_eq!(b.dev.ird_byte(4) & 0x80, 0x80, "ARFM supported");
    assert_eq!(b.dev.ird_byte(5), 0b1100_0000);
    assert_eq!(b.dev.ird_byte(6), 0b1110_1011);
    assert_eq!(b.dev.ird_byte(7), 0b1101_1110);
    act_pre(&mut b, 0, 1, true);
    // level B with RAA > 0
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 2 });
    b.idle_to(c + 40);
    assert_eq!(rules(&mut b), vec![Rule::RAA_arfm]);
    // with the counts at 0 the level may change; level B: RAAIMT 28, RAAMMT 8 x 28 = 224, RAADEC 0.5 x
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 0 });
    b.idle_to(c + 40);
    b.take_violations();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmab);
    b.idle_to(c + b.dev.timings().trfmab + 4);
    assert_eq!(b.dev.raa()[0], 0);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 2 });
    b.idle_to(c + 40);
    assert!(rules(&mut b).is_empty());
    for i in 0..224 {
        act_pre(&mut b, 5, i, true);
    }
    assert!(rules(&mut b).is_empty());
    act_pre(&mut b, 5, 999, true);
    assert_eq!(rules(&mut b), vec![Rule::RAAMMT], "RAAMMT of level B");
}

#[test]
fn a_device_without_arfm_rejects_a_level() {
    let (mut b, _) = up(Feat::default(), &[]);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 1 });
    b.idle_to(c + 40);
    assert!(rules(&mut b).contains(&Rule::mr_combination));
}

#[test]
fn self_refresh_resets_the_raa_count_only_after_traasrf() {
    let mut cfg = Config::new(250, Density::Gb16).unwrap();
    cfg.profile.traasrf = 1000.0; // tRAASRF is a vendor cell (defined here); 1 us so that a legal self refresh of tSR can be shorter
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    for i in 0..5 {
        act_pre(&mut b, 2, i, true);
    }
    // a short self refresh: no change (entering and leaving give no credit)
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: true });
    let tsr = b.dev.timings().tsr;
    b.row(t0 + tsr + 2, RowCmd::PdxSrx);
    b.idle_to(t0 + tsr + 2 + b.dev.timings().trfcab + 6);
    assert_eq!(b.dev.raa()[2], 5);
    // held for tRAASRF = 100 ns and more: the counts may be reset
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: true });
    let hold = (b.dev.config().profile.traasrf * 1000.0) as i64 / b.dev.timings().tck4_ps as i64 + 4;
    b.row(t0 + hold + 2, RowCmd::PdxSrx);
    b.idle_to(t0 + hold + 2 + b.dev.timings().trfcab + 6);
    assert_eq!(b.dev.raa()[2], 0);
}

#[test]
fn drfm_samples_the_precharged_row_and_a_drfmpb_services_it() {
    let (mut b, _) = up(Feat::default(), &[]);
    let tm = b.dev.timings().clone();
    // DRFM disabled: the DRFM bit is a don't care
    act_pre(&mut b, 6, 0x40, false);
    assert_eq!(b.dev.drfm_sample(6), None);
    // MR8 OP2 = DRFM on
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 4 });
    b.idle_to(c + tm.tmod + 4);
    act_pre(&mut b, 6, 0x41, true);
    assert_eq!(b.dev.drfm_sample(6), None, "DRFM bit 1B: a normal PRE");
    act_pre(&mut b, 6, 0x42, false);
    assert_eq!(b.dev.drfm_sample(6), Some(0x42));
    act_pre(&mut b, 6, 0x43, false);
    assert_eq!(b.dev.drfm_sample(6), Some(0x43), "the last sample is kept");
    // a bank holding a sample gets no RAA credit from REF / RFM (§6.13.2)
    let before = b.dev.raa()[6];
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmpb { bank: 6, drfm: true });
    b.idle_to(c + tm.trfmpb + 4);
    assert_eq!(b.dev.raa()[6], before);
    assert_eq!(b.dev.drfm_sample(6), Some(0x43), "a plain RFMpb does not use the sample");
    // DRFMpb: services the sample, no RAA credit, tDRFM = 2 x BRC x tRRF = 4 x 60 ns
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmpb { bank: 6, drfm: false });
    assert_eq!(tm.tdrfm_per_brc * 2, 4 * ((60_000 + tm.tck4_ps as i64 - 1) / tm.tck4_ps as i64));
    b.row(c + tm.tdrfm_per_brc * 2 - 1, RowCmd::Act { bank: 1, row: 1 });
    b.idle_to(c + tm.tdrfm_per_brc * 2 + 8);
    assert_eq!(rules(&mut b), vec![Rule::tDRFM], "an ACT to another bank tDRFM - 1 after the DRFMpb");
    assert_eq!(b.dev.drfm_sample(6), None, "the sample is cleared");
    assert_eq!(b.dev.raa()[6], before, "no RAA credit for a DRFMpb");
    // without a sample a DRFMpb is a regular RFMpb: it gives RAA credit
    b.row(b.cyc + 3, RowCmd::Prepb { bank: 1, drfm: true });
    b.idle_to(b.cyc + 40);
    b.take_violations();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmpb { bank: 6, drfm: false });
    b.idle_to(c + tm.tdrfm_per_brc * 2 + 8);
    assert_eq!(b.dev.raa()[6], before.saturating_sub(16));
    // disabling DRFM drops the samples
    act_pre(&mut b, 6, 0x50, false);
    assert!(b.dev.drfm_sample(6).is_some());
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 0 });
    b.idle_to(c + tm.tmod + 4);
    assert_eq!(b.dev.drfm_sample(6), None);
}

#[test]
fn feat_option_strings() {
    assert!(Feat::parse("rfm=1:7:0:0").is_err());
    assert!(Feat::parse("arfm=0:0:0+0:0:0").is_err());
    let f = Feat::parse("rfm=0:2:1:1,arfm=1:1:0+2:2:1+3:3:0").unwrap();
    assert!(!f.rfm_required);
    assert_eq!(f.raa, (2, 1, true));
    assert_eq!(f.arfm.unwrap()[2], (3, 3, false));
}
