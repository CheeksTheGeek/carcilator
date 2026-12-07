// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller against the DDR5 device model: the device checker and the DFI checker must stay clean and every read must return the data
//! last written to its address, over random traffic and 20 seeds.

mod common;
use common::*;
use ddr5::Config;
use ddr5_mc::RefreshMode;

fn check_clean(rig: &Rig, what: &str) {
    for v in rig.phy.device_violations().iter().take(3) {
        eprintln!("{what}: DEVICE {v}");
    }
    for v in rig.chk.violations().iter().take(3) {
        eprintln!("{what}: DFI {v}");
    }
    assert_eq!(rig.device_rules().len(), 0, "{what}: device rules {:?}", rig.device_rules());
    assert!(rig.dfi_rules().is_empty(), "{what}: DFI rules {:?}", rig.dfi_rules());
    assert_eq!(rig.reads_bad, 0, "{what}: read data mismatches");
    assert_eq!(rig.outstanding_reads(), 0, "{what}: reads never answered");
    assert_eq!(rig.phy.dropped_writes, 0, "{what}: writes dropped by the PHY");
}

#[test]
fn init_programs_the_device_over_the_dfi() {
    let mut rig = Rig::new(&Spec::default());
    for _ in 0..40_000 {
        rig.step();
        if rig.mc.init_done {
            break;
        }
    }
    assert!(rig.mc.init_done, "initialization did not finish");
    for _ in 0..50 {
        rig.step();
    }
    check_clean(&rig, "init");
    assert_eq!(rig.mc.stats.mode_cmds, 9);
    let p = &rig.mc.p;
    assert_eq!(rig.phy.bench.dev.mr.r[0], p.mr0_value);
    assert_eq!(rig.phy.bench.dev.mr.r[6], p.mr6_value());
    assert_eq!(rig.phy.bench.dev.mr.r[13], p.mr13_code);
}

#[test]
fn random_traffic_is_clean_20_seeds_all_bank_refresh() {
    let spec = Spec::default();
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut total_reads = 0;
    let mut total_ref = 0;
    for seed in 1..=20u64 {
        let mut rig = Rig::new(&spec);
        let mut tr = Traffic::new(seed * 7919, spec.width, &cfg);
        tr.write_pct = 30 + (seed * 3) % 40;
        tr.rows = 1 + seed % 4;
        run_traffic(&mut rig, &mut tr, 4000, 4_000_000);
        check_clean(&rig, &format!("seed {seed}"));
        assert!(rig.reads_ok > 50, "seed {seed}: only {} reads checked", rig.reads_ok);
        total_reads += rig.reads_ok;
        total_ref += rig.mc.stats.refabs;
    }
    eprintln!("20 seeds: {total_reads} reads checked, {total_ref} REFab");
    assert!(total_ref >= 20);
}

#[test]
fn random_traffic_is_clean_20_seeds_same_bank_refresh() {
    let spec = Spec { refresh: RefreshMode::SameBank, ..Spec::default() };
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut total_sb = 0;
    for seed in 1..=20u64 {
        let mut rig = Rig::new(&spec);
        let mut tr = Traffic::new(seed * 104729, spec.width, &cfg);
        tr.rows = 1 + seed % 3;
        run_traffic(&mut rig, &mut tr, 4000, 4_000_000);
        check_clean(&rig, &format!("sb seed {seed}"));
        total_sb += rig.mc.stats.refsbs;
    }
    eprintln!("20 seeds: {total_sb} REFsb");
    assert!(total_sb >= 80);
}

/// Row thrash on a few banks: every access is a row conflict, so the RAA counts climb past RAAIMT within a refresh interval and the controller has to
/// issue RFM (JESD79-5 4.41) to keep every bank below RAAMMT.
#[test]
fn row_thrash_needs_rfm_and_the_controller_issues_it() {
    for rf in [RefreshMode::AllBank, RefreshMode::SameBank] {
        let spec = Spec { refresh: rf, ..Spec::default() };
        let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
        let mut rig = Rig::new(&spec);
        let mut tr = Traffic::new(0xa11, spec.width, &cfg);
        tr.only_bg = Some(0);
        tr.rows = 40;
        tr.cols = 2;
        run_traffic(&mut rig, &mut tr, 6000, 8_000_000);
        check_clean(&rig, &format!("thrash {rf:?}"));
        let s = rig.mc.stats;
        eprintln!("{rf:?}: {s:?}");
        assert!(s.rfmabs + s.rfmsbs > 0, "{rf:?}: no RFM issued");
    }
}

#[test]
fn without_rfm_management_the_thrash_exceeds_raammt() {
    let spec = Spec { rfm: false, ..Spec::default() };
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut rig = Rig::new(&spec);
    let mut tr = Traffic::new(0xa11, spec.width, &cfg);
    tr.only_bg = Some(0);
    tr.rows = 40;
    tr.cols = 2;
    run_traffic(&mut rig, &mut tr, 6000, 8_000_000);
    assert_eq!(rig.device_rules().into_iter().collect::<Vec<_>>(), vec!["RAAMMT".to_string()]);
}

#[test]
fn long_run_many_refreshes_x4_x16_and_other_grades() {
    for (w, g, b) in [(ddr5::Width::X4, 3200u32, 'A'), (ddr5::Width::X16, 5600, 'B'), (ddr5::Width::X8, 6400, 'C')] {
        let spec = Spec { width: w, grade: g, bin: b, ..Spec::default() };
        let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
        let mut rig = Rig::new(&spec);
        let mut tr = Traffic::new(g as u64, spec.width, &cfg);
        tr.write_pct = 40;
        run_traffic(&mut rig, &mut tr, 20_000, 20_000_000);
        check_clean(&rig, &format!("{w:?} {g}{b}"));
        assert!(rig.mc.stats.refabs >= 10, "{w:?} {g}: only {} refreshes", rig.mc.stats.refabs);
    }
}

#[test]
fn phy_initiated_update_pauses_the_command_stream_without_a_violation() {
    let spec = Spec::default();
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut rig = Rig::new(&spec);
    let mut tr = Traffic::new(5, spec.width, &cfg);
    rig.phy.phyupd_at = Some(3000);
    let mut sent = 0;
    let mut pending = None;
    while sent < 1500 {
        let (r, e) = pending.take().unwrap_or_else(|| tr.next());
        match rig.mc.submit(r) {
            Ok(()) => {
                if let Some(d) = e {
                    rig.expect_read(r.id, d);
                }
                sent += 1;
            }
            Err(r) => pending = Some((r, e)),
        }
        rig.step();
    }
    rig.drain(200_000);
    check_clean(&rig, "phyupd");
}
