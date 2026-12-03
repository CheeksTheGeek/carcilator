// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SDIO 3.00 rules end to end on the synchronous bench: the clean scenario reports nothing, and every one-step fault of
//! `sdx::fault::SFault` is reported by exactly its own rule and no other.

use sdx::fault::SFault;
use sdx::link::SyncLink;
use sdx::sdio::{SdioCfg, SdioDev};
use sdx::sdio_chk::SdioChecker;
use sdx::sdio_scen::SdioSc;

fn run(f: SFault) -> (Vec<String>, Vec<&'static str>) {
    let cfg = SdioCfg { fault: f, ..SdioCfg::default() };
    let mut l = SyncLink::new(SdioDev::new(cfg), SdioChecker::new(), 20_000);
    let errs = SdioSc::new(&mut l, f).run();
    let ids = l.mon.ids();
    for v in &l.mon.v {
        eprintln!("  {} t={} {}", v.rule.id(), v.t, v.msg);
    }
    (errs, ids)
}

#[test]
fn clean_scenario() {
    let (errs, ids) = run(SFault::None);
    assert!(errs.is_empty(), "scoreboard: {errs:?}");
    assert!(ids.is_empty(), "rules: {ids:?}");
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in SFault::ALL {
        let (_, ids) = run(f);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
