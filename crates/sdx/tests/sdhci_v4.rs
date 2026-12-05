// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Host Controller Version 4 mode and ADMA3 (SDHC 4.00 / 4.10 / 4.20): the clean programs of every version, every one-step fault caught by exactly its
//! rule, the limits of the descriptor formats and the block count rules, the ADMA3 state machine and the response error check.

use sdx::fault::HFault;
use sdx::phys::{PhysCfg, PhysDev};
use sdx::sdhci::v4::ErrDev;
use sdx::sdhci::*;

pub fn run4(f: HFault, ver: HcVer, cap_a64: bool) -> (Vec<String>, Vec<&'static str>, SyncRegIf<ErrDev<PhysDev>>) {
    let mut b = SyncRegIf::new(Sdhci::new(f).with_version(ver).with_caps(cap_a64, ver >= HcVer::V410), ErrDev { inner: PhysDev::new(PhysCfg::sdhc()) });
    let errs = Driver::new(&mut b, f).run_v4(ver);
    for v in &b.hc.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    let ids = b.hc.ids();
    (errs, ids, b)
}

#[test]
fn clean_programs_of_every_version() {
    for ver in [HcVer::V400, HcVer::V410, HcVer::V420] {
        let (errs, ids, _) = run4(HFault::None, ver, true);
        assert!(errs.is_empty(), "{}: driver {errs:?}", ver.name());
        assert!(ids.is_empty(), "{}: rules {ids:?}", ver.name());
    }
}

#[test]
fn every_v4_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    let mut n = 0;
    for &f in HFault::ALL {
        let Some(v) = f.v4_version() else { continue };
        n += 1;
        let (_, ids, _) = run4(f, HcVer::parse(v).unwrap(), f.cap_a64());
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{} on {v}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert_eq!(n, 26);
    assert!(bad.is_empty(), "{bad:#?}");
}
