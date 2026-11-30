// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry of the generic checker (DFI 6.0.1): stable IDs, the obeying side and the rule text. `docs/ref/dfi/rules-dfi6.md` carries
//! the same IDs with section / table citations; `tests/catalogue.rs` keeps the two identical and requires a negative test per rule.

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

macro_rules! r {
    ($id:expr, $s:ident, $v:expr, $t:expr) => {
        RuleInfo { id: $id, side: $s, vers: $v, text: $t }
    };
}

/// Every rule, in catalogue order.
pub const RULES: &[RuleInfo] = &[
    r!("DFI6-INIT-1", C, "2.0-6.0.1*", "command or data enable while dfi_init_complete is low"),
    r!("DFI6-INIT-2", C, "5.2-6.0.1", "dfi_cmd_freq_ratio / dfi_data_freq_ratio reserved or not the ratio of the link while dfi_init_start is asserted"),
    r!("DFI6-INIT-3", P, "2.1.1-6.0.1*", "dfi_init_complete still asserted tinit_start (tsleep_start) clocks after a frequency change (sleep) request"),
    r!("DFI6-INIT-4", P, "2.1.1-6.0.1*", "dfi_init_complete fell with no frequency change or sleep request"),
    r!("DFI6-INIT-5", P, "2.1.1-6.0.1", "dfi_init_complete re-asserted while dfi_init_start is still asserted"),
    r!("DFI6-INIT-6", P, "2.1.1-6.0.1*", "dfi_init_complete later than tinit_complete (tsleep_complete) after dfi_init_start de-asserted"),
    r!("DFI6-INIT-7", C, "4.0-6.0.1", "dfi_frequency, dfi_freq_fsp or a frequency ratio changed while dfi_init_start is asserted"),
    r!("DFI6-INIT-8", C, "5.2-6.0.1", "command or data enable while dfi_init_start is asserted with dfi_init_complete (the MC did not de-assert dfi_init_start)"),
    r!("DFI6-CA-1", C, "6.0.1", "dfi_cs inside the clocks of a command: DDR5 asserts it in the first clock only, LPDDR6 in every clock of the command"),
    r!("DFI6-CA-2", C, "6.0.1", "DDR5 2N mode without RCD: command / address not held for the second clock"),
    r!("DFI6-CA-3", C, "6.0.1", "DDR5 2N mode with RCD: dfi_cmdaddr[13:7] is not a replica of dfi_cmdaddr[6:0]"),
    r!("DFI6-CMDEN-1", C, "6.0.1", "command clock without dfi_cmd_en tphy_cmd_en command clocks earlier"),
    r!("DFI6-WR-1", C, "5.2-6.0.1", "dfi_wrdata_en not exactly tphy_wrlat data clocks after the WRITE command"),
    r!("DFI6-WR-2", C, "5.2-6.0.1", "dfi_wrdata_en without a pending WRITE command"),
    r!("DFI6-WR-3", C, "5.2-6.0.1", "dfi_wrdata_en does not last dfirw_length data clocks"),
    r!("DFI6-WR-4", C, "5.2-6.0.1", "dfi_wrdata_cs does not select the rank of the WRITE during dfi_wrdata_en"),
    r!("DFI6-RD-1", C, "5.2-6.0.1", "dfi_rddata_en not exactly trddata_en data clocks after the READ command"),
    r!("DFI6-RD-2", C, "5.2-6.0.1", "dfi_rddata_en without a pending READ command"),
    r!("DFI6-RD-3", C, "5.2-6.0.1", "dfi_rddata_en does not last dfirw_length data clocks"),
    r!("DFI6-RD-4", P, "5.2-6.0.1", "dfi_rddata_valid later than tphy_rdlat data clocks after dfi_rddata_en"),
    r!("DFI6-RD-5", P, "5.2-6.0.1", "dfi_rddata_valid without a matching dfi_rddata_en"),
    r!("DFI6-RD-6", C, "5.2-6.0.1", "dfi_rddata_cs does not select the rank of the READ during dfi_rddata_en"),
    r!("DFI6-RD-7", P, "5.2-6.0.1", "valid read data words of a clock are not the cyclic run that starts at the word pointer"),
    r!("DFI6-WCK-1", C, "5.0-6.0.1", "dfi_wck_en asserted on a memory type without WCK"),
    r!("DFI6-WCK-2", C, "6.0.1", "dfi_wck_en asserted while the DFI changes ownership (initialization, update)"),
    r!("DFI6-WCK-3", C, "6.0.1", "no dfi_wck_en in the data clock in which enabled data is at the pins"),
    r!("DFI6-LPC-1", P, "5.0-6.0.1*", "dfi_lp_ctrl_ack asserted without dfi_lp_ctrl_req"),
    r!("DFI6-LPC-2", C, "5.0-6.0.1*", "dfi_lp_ctrl_req de-asserted before the acknowledge and before tlp_resp"),
    r!("DFI6-LPC-3", P, "5.0-6.0.1*", "dfi_lp_ctrl_ack later than tlp_resp after the request"),
    r!("DFI6-LPC-4", P, "5.0-6.0.1*", "dfi_lp_ctrl_ack de-asserted while dfi_lp_ctrl_req is asserted"),
    r!("DFI6-LPC-5", P, "5.0-6.0.1*", "dfi_lp_ctrl_ack still asserted tlp_ctrl_wakeup after dfi_lp_ctrl_req de-asserted"),
    r!("DFI6-LPC-6", C, "5.0-6.0.1*", "dfi_lp_ctrl_wakeup changed before the acknowledge"),
    r!("DFI6-LPC-7", C, "5.0-6.0.1*", "dfi_lp_ctrl_wakeup decreased after the acknowledge"),
    r!("DFI6-LPC-8", C, "5.0-6.0.1*", "command while dfi_lp_ctrl_req is asserted"),
    r!("DFI6-LPD-1", P, "5.0-6.0.1*", "dfi_lp_data_ack asserted without dfi_lp_data_req"),
    r!("DFI6-LPD-2", C, "5.0-6.0.1*", "dfi_lp_data_req de-asserted before the acknowledge and before tlp_resp"),
    r!("DFI6-LPD-3", P, "5.0-6.0.1*", "dfi_lp_data_ack later than tlp_resp after the request"),
    r!("DFI6-LPD-4", P, "5.0-6.0.1*", "dfi_lp_data_ack de-asserted while dfi_lp_data_req is asserted"),
    r!("DFI6-LPD-5", P, "5.0-6.0.1*", "dfi_lp_data_ack still asserted tlp_data_wakeup after dfi_lp_data_req de-asserted"),
    r!("DFI6-LPD-6", C, "5.0-6.0.1*", "dfi_lp_data_wakeup changed before the acknowledge"),
    r!("DFI6-LPD-7", C, "5.0-6.0.1*", "dfi_lp_data_wakeup decreased after the acknowledge"),
    r!("DFI6-LPD-8", C, "5.0-6.0.1*", "data enable while dfi_lp_data_req is asserted"),
    r!("DFI6-UPD-1", P, "5.0-6.0.1*", "dfi_ctrlupd_ack asserted without dfi_ctrlupd_req"),
    r!("DFI6-UPD-2", C, "5.0-6.0.1*", "command or data enable while dfi_ctrlupd_ack is asserted"),
    r!("DFI6-UPD-3", C, "5.0-6.0.1*", "dfi_ctrlupd_req asserted for less than tctrlupd_min"),
    r!("DFI6-UPD-4", C, "5.0-6.0.1*", "dfi_ctrlupd_req asserted longer than tctrlupd_max"),
    r!("DFI6-UPD-5", C, "5.0-6.0.1*", "dfi_phyupd_ack later than tphyupd_resp after dfi_phyupd_req"),
    r!("DFI6-UPD-6", C, "5.0-6.0.1*", "command or data enable while dfi_phyupd_ack is asserted"),
    r!("DFI6-PHM-1", C, "5.2-6.0.1*", "dfi_phymngd_ack later than tphymngd_resp after dfi_phymngd_req"),
    r!("DFI6-PHM-2", P, "5.2-6.0.1", "dfi_phymngd_type, state_sel or cs_state changed while dfi_phymngd_req is asserted"),
    r!("DFI6-PHM-3", P, "5.2-6.0.1", "dfi_phymngd_req still asserted tphymngd_typeX clocks after dfi_phymngd_ack"),
    r!("DFI6-PHM-4", C, "5.2-6.0.1", "command other than refresh or data enable while dfi_phymngd_ack is asserted"),
    r!("DFI6-MSG-1", P, "5.0-6.0.1", "dfi_ctrlmsg_ack later than tctrlmsg_resp after dfi_ctrlmsg_req"),
    r!("DFI6-MSG-2", C, "5.0-6.0.1", "dfi_ctrlmsg_req withdrawn while dfi_ctrlmsg_ack is asserted"),
    r!("DFI6-MSG-3", P, "5.0-6.0.1", "dfi_ctrlmsg_ack asserted longer than tctrlmsg_max"),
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
    pub detail: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} violated at DFI cycle {}: {}", self.rule, self.cycle, self.detail)
    }
}
