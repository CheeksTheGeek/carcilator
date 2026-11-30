// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI rule registry (DFI 4.0): stable IDs, the obeying side and the rule text. `docs/ref/dfi/rules.md` carries the same IDs with
//! the section / table citations; `tests/catalogue.rs` keeps the two identical and requires a negative test per rule.

/// Who must obey a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Controller,
    Phy,
}

pub struct RuleInfo {
    pub id: &'static str,
    pub side: Side,
    /// DFI versions whose text carries the rule (docs/ref/dfi/versions.md); `*` = reworded or with a changed clause.
    pub vers: &'static str,
    pub text: &'static str,
}

use Side::{Controller as C, Phy as P};

/// Every rule, in catalogue order.
pub const RULES: &[RuleInfo] = &[
    RuleInfo { id: "DFI-INIT-2", side: C, vers: "3.1-4.0", text: "dfi_init_start dropped before initialization completed" },
    RuleInfo { id: "DFI-INIT-3", side: C, vers: "2.0-6.0.1*", text: "DRAM command or data enable while dfi_init_complete is low" },
    RuleInfo { id: "DFI-INIT-4", side: P, vers: "2.1.1-5.2*", text: "dfi_init_complete fell without a frequency change request" },
    RuleInfo { id: "DFI-INIT-5", side: P, vers: "2.1.1-5.2", text: "dfi_init_complete fell tinit_start or more clocks after the request" },
    RuleInfo { id: "DFI-INIT-6", side: P, vers: "2.1.1-5.2", text: "dfi_init_complete rose while dfi_init_start is still asserted after a frequency change" },
    RuleInfo { id: "DFI-INIT-7", side: P, vers: "2.1.1-6.0.1", text: "dfi_init_complete later than tinit_complete after dfi_init_start de-asserted" },
    RuleInfo { id: "DFI-INIT-8", side: C, vers: "2.1.1-5.2", text: "unacknowledged frequency change request shorter than tinit_start" },
    RuleInfo { id: "DFI-INIT-9", side: C, vers: "3.0-4.0", text: "DRAM command before dfi_init_start and dfi_init_complete were both asserted" },
    RuleInfo { id: "DFI-INIT-10", side: C, vers: "4.0-6.0.1", text: "dfi_frequency changed while dfi_init_start is asserted" },
    RuleInfo { id: "DFI-FRQ-1", side: C, vers: "2.1.1-5.1", text: "dfi_freq_ratio does not encode the link ratio" },
    RuleInfo { id: "DFI-FRQ-2", side: C, vers: "2.1.1-5.1", text: "dfi_freq_ratio changed after initialization" },
    RuleInfo { id: "DFI-CMD-1", side: C, vers: "3.0-5.2", text: "DRAM command while dfi_reset_n is low" },
    RuleInfo { id: "DFI-CMD-2", side: C, vers: "3.0-5.2", text: "reserved RAS_n/CAS_n/WE_n encoding L/H/H" },
    RuleInfo { id: "DFI-PAR-1", side: C, vers: "3.0-5.2", text: "dfi_parity_in wrong for the command" },
    RuleInfo { id: "DFI-ALERT-1", side: P, vers: "3.0-5.2", text: "dfi_alert_n asserted with no CA parity or CRC cause inside the latency window" },
    RuleInfo { id: "DFI-WR-1", side: C, vers: "2.0-6.0.1*", text: "dfi_wrdata_en not exactly tphy_wrlat after the WRITE command" },
    RuleInfo { id: "DFI-WR-2", side: C, vers: "2.0-6.0.1", text: "dfi_wrdata_en without a pending WRITE command" },
    RuleInfo { id: "DFI-WR-3", side: C, vers: "3.0-6.0.1", text: "dfi_wrdata_en does not last dfirw_length clocks" },
    RuleInfo { id: "DFI-WR-4", side: C, vers: "3.0-6.0.1", text: "dfi_wrdata_cs selects no rank during dfi_wrdata_en" },
    RuleInfo { id: "DFI-WR-5", side: C, vers: "3.0-6.0.1", text: "dfi_wrdata_cs does not select the rank of the WRITE" },
    RuleInfo { id: "DFI-RD-1", side: C, vers: "2.0-6.0.1*", text: "dfi_rddata_en not exactly trddata_en after the READ command" },
    RuleInfo { id: "DFI-RD-2", side: C, vers: "2.0-6.0.1", text: "dfi_rddata_en without a pending READ command" },
    RuleInfo { id: "DFI-RD-3", side: C, vers: "3.0-6.0.1", text: "dfi_rddata_en does not last dfirw_length clocks" },
    RuleInfo { id: "DFI-RD-4", side: P, vers: "2.0-6.0.1*", text: "dfi_rddata_valid later than tphy_rdlat after dfi_rddata_en" },
    RuleInfo { id: "DFI-RD-5", side: P, vers: "2.0-6.0.1", text: "dfi_rddata_valid without a matching dfi_rddata_en" },
    RuleInfo { id: "DFI-RD-6", side: C, vers: "3.0-6.0.1", text: "dfi_rddata_cs does not select the rank of the READ" },
    RuleInfo { id: "DFI-RD-7", side: P, vers: "2.1.1-6.0.1", text: "read data words not returned in rolling order" },
    RuleInfo { id: "DFI-UPD-1", side: C, vers: "3.0-6.0.1", text: "dfi_ctrlupd_req dropped while dfi_ctrlupd_ack is asserted" },
    RuleInfo { id: "DFI-UPD-2", side: P, vers: "2.0-6.0.1", text: "dfi_ctrlupd_ack without dfi_ctrlupd_req" },
    RuleInfo { id: "DFI-UPD-3", side: C, vers: "2.0-6.0.1", text: "dfi_ctrlupd_req asserted for less than tctrlupd_min" },
    RuleInfo { id: "DFI-UPD-4", side: C, vers: "2.1.1-6.0.1*", text: "dfi_phyupd_ack later than tphyupd_resp after dfi_phyupd_req" },
    RuleInfo { id: "DFI-UPD-5", side: C, vers: "3.0-6.0.1", text: "DRAM command or data enable while dfi_phyupd_ack is asserted" },
    RuleInfo { id: "DFI-UPD-6", side: C, vers: "2.0-6.0.1", text: "dfi_ctrlupd_req asserted longer than tctrlupd_max" },
    RuleInfo { id: "DFI-UPD-7", side: P, vers: "2.0-6.0.1", text: "dfi_ctrlupd_ack asserted after tctrlupd_min" },
    RuleInfo { id: "DFI-UPD-8", side: P, vers: "2.0-6.0.1*", text: "dfi_ctrlupd_ack still asserted when tctrlupd_max expires" },
    RuleInfo { id: "DFI-UPD-9", side: C, vers: "2.0-6.0.1", text: "DRAM command or data enable while dfi_ctrlupd_ack is asserted" },
    RuleInfo { id: "DFI-UPD-10", side: C, vers: "3.0-4.0", text: "dfi_ctrlupd_req and dfi_phyupd_ack asserted together" },
    RuleInfo { id: "DFI-UPD-11", side: P, vers: "2.0-6.0.1*", text: "dfi_phyupd_req dropped before dfi_phyupd_ack" },
    RuleInfo { id: "DFI-UPD-12", side: P, vers: "2.0-6.0.1", text: "dfi_phyupd_req asserted longer than tphyupd_typeX after the acknowledge" },
    RuleInfo { id: "DFI-UPD-13", side: P, vers: "2.0-6.0.1", text: "dfi_phyupd_type changed while dfi_phyupd_req is asserted" },
    RuleInfo { id: "DFI-UPD-15", side: C, vers: "2.0-6.0.1*", text: "dfi_phyupd_ack still asserted after dfi_phyupd_req de-asserted" },
    RuleInfo { id: "DFI-UPD-16", side: C, vers: "3.0-6.0.1", text: "update window opened while the DFI bus is not idle" },
    RuleInfo { id: "DFI-LP-1", side: P, vers: "3.1-4.0", text: "dfi_lp_ack asserted without a request" },
    RuleInfo { id: "DFI-LP-2", side: C, vers: "2.1.1-4.0*", text: "low power request de-asserted before the acknowledge and before tlp_resp" },
    RuleInfo { id: "DFI-LP-3", side: P, vers: "3.1-4.0", text: "dfi_lp_ack later than tlp_resp after the request" },
    RuleInfo { id: "DFI-LP-4", side: C, vers: "3.1-4.0", text: "DRAM command while dfi_lp_ctrl_req is asserted" },
    RuleInfo { id: "DFI-LP-5", side: C, vers: "3.1-4.0", text: "READ or WRITE command while dfi_lp_data_req is asserted" },
    RuleInfo { id: "DFI-LP-6", side: C, vers: "2.1.1-4.0*", text: "dfi_lp_wakeup changed before the acknowledge" },
    RuleInfo { id: "DFI-LP-7", side: C, vers: "2.1.1-4.0*", text: "dfi_lp_wakeup decreased after the acknowledge" },
    RuleInfo { id: "DFI-LP-8", side: C, vers: "3.1-4.0", text: "only one of two asserted low power requests de-asserted" },
    RuleInfo { id: "DFI-LP-10", side: P, vers: "3.1-4.0", text: "dfi_lp_ack de-asserted while the request is asserted" },
    RuleInfo { id: "DFI-TRN-1", side: C, vers: "2.0-4.0", text: "leveling enable before dfi_init_complete" },
    RuleInfo { id: "DFI-TRN-2", side: P, vers: "2.0-4.0", text: "dfi_wrlvl_resp set while dfi_wrlvl_en is low" },
    RuleInfo { id: "DFI-TRN-3", side: P, vers: "2.0-4.0", text: "dfi_rdlvl_resp set while no read leveling enable is high" },
    RuleInfo { id: "DFI-TRN-6", side: C, vers: "2.0-4.0", text: "leveling enable de-asserted before the response" },
    RuleInfo { id: "DFI-TRN-7", side: P, vers: "2.0-4.0", text: "no leveling response within the maximum wait" },
    RuleInfo { id: "DFI-TRN-8", side: C, vers: "2.0-4.0", text: "dfi_wrlvl_strobe while dfi_wrlvl_en is low" },
    RuleInfo { id: "DFI-TRN-9", side: C, vers: "2.0-4.0", text: "dfi_wrlvl_strobe sooner than twrlvl_en after dfi_wrlvl_en" },
    RuleInfo { id: "DFI-TRN-11", side: C, vers: "2.0-4.0", text: "READ sooner than trdlvl_en after a read leveling enable" },
    RuleInfo { id: "DFI-TRN-12", side: C, vers: "2.0-4.0", text: "READs closer than trdlvl_rr during read leveling" },
    RuleInfo { id: "DFI-TRN-13", side: C, vers: "3.0-4.0", text: "dfi_lvl_pattern changed while a read leveling enable is asserted" },
    RuleInfo { id: "DFI-ERR-1", side: P, vers: "3.0-5.2", text: "dfi_error_info is a reserved code" },
    RuleInfo { id: "DFI-X-1", side: C, vers: "model", text: "unknown (X or Z) bit on a DFI control signal" },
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
