// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Physical Layer 9.10 rules end to end on the synchronous bench: the clean scenario reports nothing (SDHC and SDUC card), and every
//! one-step fault of `sdx::fault::PFault` is reported by exactly its own rule and no other.

use sdx::chk::PhysChecker;
use sdx::fault::PFault;
use sdx::link::SyncLink;
use sdx::phys::{PhysCfg, PhysDev};
use sdx::scen::Sc;

fn run(sduc: bool, f: PFault) -> (Vec<String>, Vec<&'static str>) {
    let mut cfg = if sduc { PhysCfg::sduc() } else { PhysCfg::sdhc() };
    cfg.fault = f;
    let mut l = SyncLink::new(PhysDev::new(cfg), PhysChecker::new(), 20_000);
    let errs = Sc::new(&mut l, sduc, f).run();
    let ids = l.mon.ids();
    for v in &l.mon.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    (errs, ids)
}

#[test]
fn clean_sdhc_and_sduc() {
    for sduc in [false, true] {
        let (errs, ids) = run(sduc, PFault::None);
        assert!(errs.is_empty(), "sduc={sduc} scoreboard: {errs:?}");
        assert!(ids.is_empty(), "sduc={sduc} rules: {ids:?}");
    }
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in PFault::ALL {
        let (_, ids) = run(true, f);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
