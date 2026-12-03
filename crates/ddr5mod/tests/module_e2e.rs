// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Module integration: RDIMM (RCD + DRAMs + SPD hub + PMIC + TS) and CUDIMM (CKD) end to end with the data checked.

use ddr5mod::module::{ModReport, run_cudimm, run_rdimm};
use ddr5mod::rcd::Gen;

fn clean(r: &ModReport, what: &str) {
    assert!(r.spd_rules.is_empty(), "{what}: SPD rules {:?}", r.spd_rules);
    assert!(r.pwr_good, "{what}: PWR_GOOD");
    assert_eq!(r.pmic_status & 0x2c, 0x2c, "{what}: PMIC status {:#x}", r.pmic_status);
    assert!(r.ts_c >= 38.0 && r.ts_c <= 40.0, "{what}: sensed temperature {}", r.ts_c);
    assert!(r.rcd_findings.is_empty(), "{what}: RCD / CKD findings {:?}", r.rcd_findings);
    assert!(r.dram_violations.is_empty(), "{what}: DRAM violations {:?}", &r.dram_violations[..r.dram_violations.len().min(3)]);
    assert!(r.data_errors.is_empty(), "{what}: data {:?}", r.data_errors);
}

#[test]
fn rdimm_spd_pmic_rcd_dram_traffic() {
    let r = run_rdimm(Gen::R01, 1);
    clean(&r, "RDIMM");
    assert_eq!(r.spd_type, 1);
    assert_eq!(r.writes, 4, "four (channel, rank) writes reached the DRAMs");
    assert_eq!(r.reads_checked, 4, "one read per (channel, rank) DRAM, each judged by that DRAM's own bench");
}

#[test]
fn rdimm_every_generation_and_seeds() {
    for (g, s) in [(Gen::R02, 2u64), (Gen::R03, 3), (Gen::R04, 4), (Gen::R05, 5), (Gen::R06, 6)] {
        let r = run_rdimm(g, s);
        clean(&r, g.name());
    }
}

#[test]
fn rcd_defects_surface_at_the_module_level() {
    use ddr5mod::module::run_rdimm_fault;
    use ddr5mod::rcd::RcdFault;
    // each defect must be seen by the RCD monitor (its rule) and must disturb the DRAM side (violation or data error), except the pure
    // timing / alert ones which only the monitor sees
    for (f, rule, dram_sees) in [(RcdFault::SwapHalves, "RCD-O1", true), (RcdFault::NoInvert, "RCD-O4", true), (RcdFault::CsDropped, "RCD-O5", true), (RcdFault::SlowPdm, "RCD-O11", false)] {
        let r = run_rdimm_fault(Gen::R01, 1, Some(f));
        assert!(r.rcd_findings.iter().any(|x| x == rule), "{f:?}: monitor findings {:?}", &r.rcd_findings[..r.rcd_findings.len().min(4)]);
        if dram_sees {
            assert!(!r.dram_violations.is_empty() || !r.data_errors.is_empty() || r.writes < 4 || r.reads_checked < 4, "{f:?}: the DRAM side saw nothing");
        } else {
            assert!(r.dram_violations.is_empty() && r.data_errors.is_empty(), "{f:?}: a pure delay defect disturbed the slot-aligned DRAM side");
        }
    }
}

#[test]
fn cudimm_ckd_spd_pmic_dram_traffic() {
    let r = run_cudimm(1);
    clean(&r, "CUDIMM");
    assert_eq!(r.spd_type, 5);
    assert!(r.ckd_locked, "the CKD output must be unknown during tSTAB and follow the input after it");
    assert_eq!(r.reads_checked, 4);
}
