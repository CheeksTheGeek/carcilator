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
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in HFault::ALL {
        let (_, ids) = run(f);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
