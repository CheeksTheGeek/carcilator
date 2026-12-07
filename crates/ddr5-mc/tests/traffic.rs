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
