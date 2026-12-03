// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 20-seed sweep of the module runs: every seed draws other data, rows and a different sensed temperature; the RDIMM rotates through the six
//! RCD generations, the CUDIMM runs on every seed; each run must be clean and must actually have written and read back.

use ddr5mod::module::{run_cudimm, run_rdimm};
use ddr5mod::rcd::Gen;

#[test]
fn twenty_seeds_rdimm_and_cudimm() {
    let mut errs = Vec::new();
    for seed in 1..=20u64 {
        let g = Gen::ALL[(seed as usize) % 6];
        let r = run_rdimm(g, seed);
        let ok = r.spd_rules.is_empty() && r.pwr_good && r.rcd_findings.is_empty() && r.dram_violations.is_empty() && r.data_errors.is_empty() && r.writes == 4 && r.reads_checked == 4;
        if !ok {
            errs.push(format!("RDIMM seed {seed} {}: {r:?}", g.name()));
        }
        let c = run_cudimm(seed);
        let ok = c.spd_rules.is_empty() && c.pwr_good && c.ckd_locked && c.dram_violations.is_empty() && c.data_errors.is_empty() && c.writes == 4 && c.reads_checked == 4;
        if !ok {
            errs.push(format!("CUDIMM seed {seed}: {c:?}"));
        }
    }
    assert!(errs.is_empty(), "{}", errs.iter().take(3).cloned().collect::<Vec<_>>().join("\n"));
}
