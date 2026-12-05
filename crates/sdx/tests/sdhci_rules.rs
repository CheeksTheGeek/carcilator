// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD Host Controller model against the SD card model with the driver program: the clean run moves the data and reports nothing, every
//! one-step fault is reported by exactly its own rule.

use sdx::fault::HFault;
use sdx::phys::{PhysCfg, PhysDev};
use sdx::sdhci::{Driver, Sdhci, SyncRegIf};

fn run(f: HFault) -> (Vec<String>, Vec<&'static str>) {
    let mut b = SyncRegIf::new(Sdhci::new(f), PhysDev::new(PhysCfg::sdhc()));
    let errs = Driver::new(&mut b, f).run();
    for v in &b.hc.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    (errs, b.hc.ids())
}

#[test]
fn clean_run() {
    let (errs, ids) = run(HFault::None);
    assert!(errs.is_empty(), "driver: {errs:?}");
    assert!(ids.is_empty(), "rules: {ids:?}");
}

#[test]
fn pio_only_program_runs_clean_on_the_model() {
    // the program the open RTL (tools/oss/sdhci_nbdd.sh) runs: init, 4-bit bus, PIO writes (CMD24, CMD25 + Auto CMD12, CMD23 + CMD25) and read-backs
    let mut b = SyncRegIf::new(Sdhci::new(HFault::None), PhysDev::new(PhysCfg::sdhc()));
    let errs = Driver::new(&mut b, HFault::None).run_pio();
    assert!(errs.is_empty(), "driver: {errs:?}");
    assert!(b.hc.ids().is_empty(), "rules: {:?}", b.hc.ids());
}

#[test]
fn identification_clock_program_runs_clean_on_the_model() {
    // the program of the RTL bench: identification at SDCLK Frequency Select 32, then the transfer rate (the model's SD clock is fixed: the divider is accepted)
    let mut b = SyncRegIf::new(Sdhci::new(HFault::None), PhysDev::new(PhysCfg::sdhc()));
    let errs = Driver::new(&mut b, HFault::None).with_id_clock(32).run_pio();
    assert!(errs.is_empty(), "driver: {errs:?}");
    assert!(b.hc.ids().is_empty(), "rules: {:?}", b.hc.ids());
}

#[test]
fn seeds_move_the_end_time_and_stay_clean() {
    use sdx::seed::SeedDev;
    let mut ends = std::collections::BTreeSet::new();
    for seed in 0..6u64 {
        let mut b = SyncRegIf::new(Sdhci::new(HFault::None).with_seed(seed), SeedDev::new(PhysDev::new(PhysCfg::sdhc()), seed));
        let errs = Driver::new(&mut b, HFault::None).with_seed(seed).run();
        assert!(errs.is_empty(), "seed {seed}: {errs:?}");
        assert!(b.hc.ids().is_empty(), "seed {seed}: {:?}", b.hc.ids());
        ends.insert(b.t);
    }
    assert!(ends.len() >= 5, "the seeds must perturb the run: {ends:?}");
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in HFault::ALL {
        if f.v4_version().is_some() {
            continue; // the Version 4 faults run in tests/sdhci_v4.rs on the V4 program
        }
        let (_, ids) = run(f);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
