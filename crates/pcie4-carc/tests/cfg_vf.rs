// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The configuration-space rules apply the Power Management rule (CS-PM-01) to Physical Functions that have the capability, and to nothing else
//! (mutation run, docs/ref/pcie-tl/mutation-report.md: `!vf && i.has(PM_CAP)` turned into `!vf || i.has(PM_CAP)` was not caught). A Virtual Function's
//! configuration space carries no Power Management capability (the rule's own scope, `cfgrules.rs`: "PM (PFs)"): the rule must not look at one, and a PF without the capability has no word to read.

use pcie4_carc::cfg::{BarCfg, CoreCfg, MultiCfg};
use pcie4_carc::cfgrules::{check, FnKind};
use pcie4_carc::cfgspace::{image_pf, image_vf, PM_CAP};

fn multi() -> CoreCfg {
    let mut c = CoreCfg { msix_enabled: true, msix_table_size: 16, msix_table_off: 0xe000, msix_pba_off: 0xf800, dsn_enabled: true, intx_pin: 1, link_gen: 4, link_width: 8, ..Default::default() };
    c.bars[0].size = 0x10000;
    let mut vf_bars = [BarCfg::default(); 6];
    vf_bars[0] = BarCfg { size: 0x8000, is64: true, ..Default::default() };
    c.multi = Some(MultiCfg { pfs: 2, vfs: [3, 0, 0, 0], vfs_hi: [0; 4], vf_device_id: 0xa03f, vf_bars, vf_msix_table_size: 4, vf_msix_table_off: 0, vf_msix_pba_off: 0x800 });
    c
}

fn pm_rule(v: &[pcie4_carc::cfgrules::Violation]) -> bool {
    v.iter().any(|x| x.rule == "CS-PM-01")
}

#[test]
fn a_vf_image_is_never_held_to_the_pm_rule() {
    let m = multi();
    let vf = image_vf(&m, 4, 0, 0x800);
    assert!(!vf.iter().any(|w| w.0 == PM_CAP), "the seeded VF image has no PM capability word");
    assert!(check(&vf, FnKind::Vf, &m).is_empty());
    // even if a word sits where the PM capability would be, whatever it holds (here a PM capability the rule would reject), a VF has no such rule
    let mut with_pm = vf.clone();
    with_pm.push((PM_CAP, 0x0000_0001, !0));
    with_pm.push((PM_CAP + 4, 0, !0));
    assert!(!pm_rule(&check(&with_pm, FnKind::Vf, &m)));
    // the same words in a PF are judged: PMC version 0 is not 011b
    let mut pf = image_pf(&m, 0);
    pf.retain(|w| w.0 != PM_CAP);
    pf.push((PM_CAP, 0x0000_0001, !0));
    assert!(pm_rule(&check(&pf, FnKind::Pf(0), &m)));
}

#[test]
fn a_pf_without_the_pm_capability_has_no_pm_verdict() {
    let m = multi();
    let mut pf = image_pf(&m, 0);
    pf.retain(|w| w.0 != PM_CAP && w.0 != PM_CAP + 4);
    assert!(!pm_rule(&check(&pf, FnKind::Pf(0), &m)));
    // and with it, the seeded image conforms
    assert!(!pm_rule(&check(&image_pf(&m, 0), FnKind::Pf(0), &m)));
}
