// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reset and clock behaviour of the shell (PG194 v3.0 Table 3, "Clocking", "Resets"): pure functions used by the foreign module and by `conformance`.

use crate::fault::{self, Fault};

/// `axi_ctl_aresetn` deasserts "after two axi_ctl_aclk (or axi_aclk ...) cycles after sys_rst_n deasserts": the number of the `axi_aclk`
/// edge (edge 0 = the first one that samples `sys_rst_n` high) at which it is first sampled high. Defined here: two full cycles of delay, edge 3.
pub fn ctl_reset_edge() -> u32 {
    if fault::current() == Fault::RstCtlEarly { 2 } else { 3 }
}

/// `axi_aresetn` waits for `axi_ctl_aresetn` (the configuration path is up first) and for the function to be enabled.
pub fn axi_reset_waits_for_ctl() -> bool {
    fault::current() != Fault::RstAxiEarly
}

/// Half period of `axi_aclk` in ps for `mhz` (the period is two halves; a configuration whose half period is not a whole number of ps is rejected by the generator).
pub fn half_period_ps(mhz: f64) -> Option<u64> {
    let h = 1e6 / (2.0 * mhz);
    ((h - h.round()).abs() < 1e-9).then(|| h.round() as u64 + u64::from(fault::current() == Fault::ClkPeriod))
}
