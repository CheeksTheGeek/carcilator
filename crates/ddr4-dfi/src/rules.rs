// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI rule registry: stable IDs, the obeying side and the rule text. `docs/ref/dfi/rules.md` carries the same IDs with
//! the citations; `tests/catalogue.rs` keeps the two identical and requires a negative test per rule.

/// Who must obey a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Controller,
    Phy,
}

pub struct RuleInfo {
    pub id: &'static str,
    pub side: Side,
    pub text: &'static str,
}

use Side::{Controller as C, Phy as P};

/// Every rule, in catalogue order.
pub const RULES: &[RuleInfo] = &[
    RuleInfo { id: "DFI-INIT-1", side: P, text: "dfi_init_complete asserted before dfi_init_start" },
    RuleInfo { id: "DFI-INIT-2", side: C, text: "dfi_init_start dropped before dfi_init_complete" },
    RuleInfo { id: "DFI-INIT-3", side: C, text: "DRAM command before dfi_init_complete" },
    RuleInfo { id: "DFI-INIT-4", side: P, text: "dfi_init_complete dropped while dfi_init_start is asserted" },
    RuleInfo { id: "DFI-CMD-1", side: C, text: "DRAM command while dfi_reset_n is low" },
    RuleInfo { id: "DFI-CMD-2", side: C, text: "reserved RAS_n/CAS_n/WE_n encoding L/H/H" },
    RuleInfo { id: "DFI-CMD-3", side: C, text: "DRAM command while dfi_dram_clk_disable is asserted" },
    RuleInfo { id: "DFI-WR-1", side: C, text: "dfi_wrdata_en not exactly tphy_wrlat after the WRITE command" },
    RuleInfo { id: "DFI-WR-2", side: C, text: "dfi_wrdata_en without a pending WRITE command" },
    RuleInfo { id: "DFI-WR-3", side: C, text: "dfi_wrdata_en does not last BL/2 memory clocks" },
    RuleInfo { id: "DFI-WR-4", side: C, text: "dfi_wrdata_cs_n selects no rank during dfi_wrdata_en" },
    RuleInfo { id: "DFI-WR-5", side: C, text: "dfi_wrdata_cs_n does not select the rank of the WRITE (more than one rank)" },
    RuleInfo { id: "DFI-RD-1", side: C, text: "dfi_rddata_en not exactly trddata_en after the READ command" },
    RuleInfo { id: "DFI-RD-2", side: C, text: "dfi_rddata_en without a pending READ command" },
    RuleInfo { id: "DFI-RD-3", side: C, text: "dfi_rddata_en does not last BL/2 memory clocks" },
    RuleInfo { id: "DFI-RD-4", side: P, text: "dfi_rddata_valid later than tphy_rdlat after dfi_rddata_en" },
    RuleInfo { id: "DFI-RD-5", side: P, text: "dfi_rddata_valid without a matching dfi_rddata_en" },
    RuleInfo { id: "DFI-RD-6", side: C, text: "dfi_rddata_cs_n does not select the rank of the READ" },
    RuleInfo { id: "DFI-UPD-1", side: C, text: "dfi_ctrlupd_req dropped before dfi_ctrlupd_ack" },
    RuleInfo { id: "DFI-UPD-2", side: P, text: "dfi_ctrlupd_ack without dfi_ctrlupd_req" },
    RuleInfo { id: "DFI-UPD-3", side: C, text: "dfi_ctrlupd_req asserted for less than tctrlupd_min" },
    RuleInfo { id: "DFI-UPD-4", side: C, text: "dfi_phyupd_ack later than tphyupd_resp after dfi_phyupd_req" },
    RuleInfo { id: "DFI-UPD-5", side: C, text: "DRAM command or data enable while dfi_phyupd_ack is asserted" },
    RuleInfo { id: "DFI-LP-1", side: P, text: "dfi_lp_ack without dfi_lp_ctrl_req" },
    RuleInfo { id: "DFI-LP-2", side: C, text: "dfi_lp_ctrl_req dropped before dfi_lp_ack" },
    RuleInfo { id: "DFI-LP-3", side: P, text: "dfi_lp_ack later than tlp_resp after dfi_lp_ctrl_req" },
    RuleInfo { id: "DFI-LP-4", side: C, text: "DRAM command or data enable while dfi_lp_ack is asserted" },
    RuleInfo { id: "DFI-TRN-1", side: C, text: "leveling enable before dfi_init_complete" },
    RuleInfo { id: "DFI-TRN-2", side: P, text: "dfi_wrlvl_resp set while dfi_wrlvl_en is low" },
    RuleInfo { id: "DFI-TRN-3", side: P, text: "dfi_rdlvl_resp set while no read leveling enable is high" },
    RuleInfo { id: "DFI-TRN-4", side: C, text: "data enable while a leveling enable is asserted" },
    RuleInfo { id: "DFI-TRN-5", side: C, text: "more than one leveling enable asserted" },
    RuleInfo { id: "DFI-X-1", side: C, text: "unknown (X or Z) bit on a DFI control signal" },
];

/// Is `id` a registered rule?
pub fn known(id: &str) -> bool {
    RULES.iter().any(|r| r.id == id)
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    /// DFI cycle.
    pub cycle: u64,
    /// Phase within the cycle (0 when the rule is not phase-specific).
    pub phase: usize,
    pub detail: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} violated at DFI cycle {} phase {}: {}", self.rule, self.cycle, self.phase, self.detail)
    }
}
