// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD212C.01 source, and every
//! `timing.toml` parameter names the rule that enforces it (`rule` column, see [`classify_param`]) or is a device-output /
//! not-checked parameter. Values of rows marked `defined` in timing.toml are DEFINED HERE (the standard leaves them to vendors).

use std::fmt;

macro_rules! rules {
    ($($id:ident => ($name:expr, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            /// The printed parameter name or the rule label.
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            /// JESD212C.01 citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
            /// The identifier (the `rule` column of timing.toml and the mutation hook use it).
            pub fn ident(self) -> &'static str { match self { $(Rule::$id => stringify!($id)),* } }
            pub fn by_ident(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.ident() == n) }
        }
    };
}

rules! {
    // ---- clocks and pins
    tCK => ("tCK", "JESD212C.01 8.2 Table 54 (p.118); 7.20 (fCK min 50 MHz)"),
    tCH => ("tCH", "JESD212C.01 8.2 Table 54 (p.118)"),
    tCL => ("tCL", "JESD212C.01 8.2 Table 54 (p.118)"),
    tCMDS => ("tCMDS", "JESD212C.01 8.2 Table 54 (p.118); 7.2 Fig 39"),
    tCMDH => ("tCMDH", "JESD212C.01 8.2 Table 54 (p.118); 7.2 Fig 39"),
    tAS => ("tAS", "JESD212C.01 8.2 Table 54 (p.118); 7.2 Fig 39"),
    tAH => ("tAH", "JESD212C.01 8.2 Table 54 (p.118); 7.2 Fig 39"),
    x_pin => ("x_pin", "JESD212C.01 2.3 (pins are driven High or Low, never floating); 7.1 Table 17 note 1 (V = valid signal, H or L, but not floating)"),
    // ---- initialization
    tINIT1 => ("tINIT1", "JESD212C.01 3.1 Fig 3 steps 5-6 (RESET_n low a minimum of 200 us)"),
    tINIT2 => ("tINIT2", "JESD212C.01 3.1 Fig 3 step 10 (wait at least 200 us referenced from the beginning of tATS)"),
    tRES => ("tRES", "JESD212C.01 3.2 Fig 5 step 2 (RESET_n low minimum 100 ns)"),
    tATS => ("tATS", "JESD212C.01 3.1 Fig 3 step 8, Fig 4 (tATS before RESET_n high)"),
    tATH => ("tATH", "JESD212C.01 3.1 Fig 3 steps 8-9, Fig 4 (tATH after RESET_n high)"),
    init_cmd => ("init(command)", "JESD212C.01 3.1 Fig 3 steps 9-12 (CKE_n low after tATH, at least two NOP, then PRECHARGE ALL)"),
    cfg_strap => ("cfg(strap)", "JESD212C.01 9.5 Table 70 (x32 / x16 detected on EDC1 / EDC2 with RESET_n rising); 3.2 step 3 (functionality is not guaranteed if the width changed)"),
    mr_unset => ("MR(unset)", "JESD212C.01 3.1 (the mode registers have no reset default except ABI_n, ADD/CMD termination and the EDC hold pattern); 6 (users must fully initialize all mode registers)"),
    mr_reserved => ("MR(reserved)", "JESD212C.01 6 (reserved states should not be used; RFU bits must be programmed to 0); 6.1 - 6.9 (ranges)"),
    // ---- bank / command sequencing
    state_act_open => ("state(ACT to open bank)", "JESD212C.01 7.5 (a row must be closed before another ACTIVE to the bank); 7.19 Table 33"),
    state_rw_closed => ("state(RD/WR to closed bank)", "JESD212C.01 7.5 (a row in the bank must be opened before READ or WRITE); 7.19 Table 33"),
    state_ref_open => ("state(REF with open bank)", "JESD212C.01 7.15 (all banks must be precharged prior to the REFRESH command); 7.19 Table 33 note 8"),
    state_mrs_busy => ("state(MRS with open bank)", "JESD212C.01 6 (mode registers must be loaded when all banks are idle and no bursts are in progress); 7.4"),
    state_pd_busy => ("state(PDE/SRE with burst)", "JESD212C.01 7.18 (CKE_n low at all times an access is in progress); 7.16 (SELF REFRESH ENTRY only with all banks precharged)"),
    cke_cmd => ("CKE(command)", "JESD212C.01 7.19 Table 32 (CKE_n rising only with NOP/DES (PDE) or REFRESH (SRE))"),
    adt_cmd => ("ADT(command)", "JESD212C.01 5.2 (the only commands allowed during address training mode are the special READ, MRS and NOP / DESELECT)"),
    dm_cycle => ("DM(cycle command)", "JESD212C.01 7.8 (the DM is sent over the address during the NOP / DESELECT commands after the WRITE command)"),
    // ---- core timings
    tRC => ("tRC", "JESD212C.01 8.2 Table 54 (p.119); 7.5"),
    tRAS => ("tRAS", "JESD212C.01 8.2 Table 54 (p.119); 7.5"),
    tRAS_max => ("tRAS(max)", "JESD212C.01 8.2 Table 54 (p.119) (tRAS max = 9 x tREFI)"),
    tRCDRD => ("tRCDRD", "JESD212C.01 8.2 Table 54 (p.119); 7.5 Fig 44"),
    tRCDWR => ("tRCDWR", "JESD212C.01 8.2 Table 54 (p.119); 7.5 Fig 44"),
    tRCDRTR => ("tRCDRTR", "JESD212C.01 5.4 Table 14, 5.5 Table 15; 8.2 Table 54 (p.119)"),
    tRCDWTR => ("tRCDWTR", "JESD212C.01 5.5 Table 15; 8.2 Table 54 (p.119)"),
    tRCDLTR => ("tRCDLTR", "JESD212C.01 5.4 Table 14; 8.2 Table 54 (p.120)"),
    tRP => ("tRP", "JESD212C.01 8.2 Table 54 (p.120); 7.13"),
    tRRDS => ("tRRDS", "JESD212C.01 4.3 Table 9; 8.2 Table 54 (p.120); 7.5 Fig 45"),
    tRRDL => ("tRRDL", "JESD212C.01 4.3 Table 9; 8.2 Table 54 (p.120); 7.5 Fig 45"),
    tFAW => ("tFAW", "JESD212C.01 7.5 (no more than 4 banks activated in a rolling tFAW window) Fig 45; 8.2 Table 54 note 36"),
    t32AW => ("t32AW", "JESD212C.01 7.5 (no more than 32 banks in a rolling t32AW window) Fig 46; 8.2 Table 54 note 37"),
    tCCDS => ("tCCDS", "JESD212C.01 4.3 Table 9, Fig 9; 8.2 Table 54 notes 41-42; 7.19 Table 35"),
    tCCDL => ("tCCDL", "JESD212C.01 4.3 Table 9, Fig 9; 6.4 (MR3 A10); 8.2 Table 54 note 41"),
    tWTRS => ("tWTRS", "JESD212C.01 4.3 Table 9; 7.19 Table 35 ([WLmrs + BL/4] tCK + tWTR); 8.2 Table 54 note 35"),
    tWTRL => ("tWTRL", "JESD212C.01 4.3 Table 9; 7.19 Table 35 ([WLmrs + BL/4] tCK + tWTR); 8.2 Table 54 note 34"),
    tRTPS => ("tRTPS", "JESD212C.01 4.3 Table 9 note 1; 8.2 Table 54 note 39"),
    tRTPL => ("tRTPL", "JESD212C.01 4.3 Table 9 note 1; 8.2 Table 54 note 38"),
    tWR => ("tWR", "JESD212C.01 7.7 (a PRECHARGE can be issued after tWR has been met)"),
    tDAL => ("tDAL", "JESD212C.01 8.2 Table 54 note 40 (tDAL = RU(tWR/tCK) + RU(tRP/tCK)); 6.1 (WR for auto precharge)"),
    tPPD => ("tPPD", "JESD212C.01 7.13 Fig 74 (sequences of PRECHARGE spaced by at least tPPD)"),
    // ---- mode register set
    tMRD => ("tMRD", "JESD212C.01 6 (the controller must wait tMRD before any subsequent operation); 7.4 Fig 42"),
    tLK => ("tLK", "JESD212C.01 6.2 (PLL/DLL reset); 5.3 (tLK must be met before exiting WCK2CK training); 7.19 Table 32 note 6"),
    // ---- refresh
    tRFC => ("tRFC", "JESD212C.01 7.15 (a minimum time tRFC between two REFRESH commands and before any access command); 8.2 Table 54 (p.121)"),
    tRFCPB => ("tRFCPB", "JESD212C.01 7.15 (tRFCPB between a REFPB and an access to the same bank); Table 29-like scheduling table"),
    tRREFD => ("tRREFD", "JESD212C.01 7.15 (tRREFD between any two REFPB and REFPB to ACTIVE of another bank)"),
    tREFTR => ("tREFTR", "JESD212C.01 5.4 Table 14 / 5.5 Table 15 / 7.15 (RDTR, WRTR, LDFF allowed tREFTR after a REFRESH)"),
    tREFI_postpone => ("tREFI(postpone)", "JESD212C.01 7.15 (a maximum of eight REFRESH can be posted; the maximum interval between REFRESH commands is 9 x tREFI); 8.2 Table 54 note 48"),
    tABREF => ("tABREF", "JESD212C.01 7.15 (REFRESH commands at a minimum rate of tABREF = 1 ms)"),
    refpb_cycle => ("REFPB(cycle)", "JESD212C.01 7.15 (it is illegal to send another REFPB to a bank unless all 16 banks have been refreshed)"),
    cmd_reserved => ("cmd(reserved)", "JESD212C.01 7.1 Table 17 and 7.19 note 5 / 7 (all states and sequences not shown are illegal or reserved)"),
    addr_range => ("addr(range)", "JESD212C.01 4.1 Table 7 (banks, rows and columns of the density)"),
    // ---- self refresh / power down
    tCKE => ("tCKE", "JESD212C.01 7.18 (minimum CKE_n pulse width); 8.2 Table 54 (p.120)"),
    tCKSRE => ("tCKSRE", "JESD212C.01 7.16 (valid CK clocks after self refresh entry); 8.2 Table 54 (p.120)"),
    tCKSRX => ("tCKSRX", "JESD212C.01 7.16 (CK stable tCKSRX before CKE_n low); 8.2 Table 54 (p.120)"),
    tXS => ("tXS", "JESD212C.01 7.16 (a delay of at least tXS before a valid command); 8.2 Table 54 (p.121)"),
    tXPN => ("tXPN", "JESD212C.01 7.18 (a valid executable command may be applied tXPN cycles later); 8.2 Table 54 (p.121)"),
    tCPDED => ("tCPDED", "JESD212C.01 7.18 Fig 82 note 2 (two NOP after the power-down command); 8.2 Table 54 (p.121)"),
    tPD => ("tPD", "JESD212C.01 7.18 (the minimum power-down duration is specified by tPD); 8.2 Table 54 (p.121)"),
    tPD_max => ("tPD(max)", "JESD212C.01 7.18 (power-down duration is limited by the refresh requirements: tPD max = 9 x tREFI); 8.2 Table 54 (p.121)"),
    tRDSRE => ("tRDSRE", "JESD212C.01 8.2 Table 54 note 45 (read data including CRC data clocked out before SRE / PDE); 7.16"),
    tWRSRE => ("tWRSRE", "JESD212C.01 8.2 Table 54 note 46 (write data written and CRC clocked out before SRE / PDE); 7.16"),
    // ---- training
    tLTLTR => ("tLTLTR", "JESD212C.01 5.4 Table 14 (LDFF to LDFF command cycle time, min 4 tCK)"),
    tLTL7TR => ("tLTL7TR", "JESD212C.01 5.4 Table 14 (LDFF(111) to LDFF command cycle time)"),
    tLTRTR => ("tLTRTR", "JESD212C.01 5.4 Table 14 (LDFF(111) to RDTR command delay)"),
    tRDTLT => ("tRDTLT", "JESD212C.01 5.4 Table 14 (READ or RDTR to LDFF command delay)"),
    tWRTLT => ("tWRTLT", "JESD212C.01 8.2 Table 54 (WRITE to LDFF command delay)"),
    tWTRTR => ("tWTRTR", "JESD212C.01 5.5 Table 15 (WRTR to RDTR command delay)"),
    tWRWTR => ("tWRWTR", "JESD212C.01 5.5 Table 15 (WRITE to WRTR command delay)"),
    train_nobank => ("train(no bank open)", "JESD212C.01 5.4 / 5.5 (RDTR, WRTR, LDFF only when a bank is open or a refresh is in progress with MR5 A2 = 0)"),
    train_lp3 => ("train(LP3 refresh)", "JESD212C.01 6.6 (LP3: RDTR, WRTR and LDFF are not allowed while a REF command is being executed)"),
    train_seq => ("train(sequence)", "JESD212C.01 5.4 / 5.5 (no READ or WRITE commands between LDFF / WRTR and RDTR)"),
    tWCK2MRS => ("tWCK2MRS", "JESD212C.01 5.3 Example 2, 8.2 Table 54 (WCK stop to MRS delay for entering WCK2CK training)"),
    tMRSTWCK => ("tMRSTWCK", "JESD212C.01 5.3 Example 2, 8.2 Table 54 (MRS to WCK restart delay)"),
    tWCK2CKSYNC => ("tWCK2CKSYNC", "JESD212C.01 5.3 (WCK and CK must be aligned within tWCK2CKSYNC at WCK2CK training exit); 8.2 Table 54 note 22"),
    tWCK2CK => ("tWCK2CK", "JESD212C.01 5.3 (once the WCK phase drift exceeds tWCK2CK the training must be repeated); 8.2 Table 54 note 23"),
    wck2ck_untrained => ("WCK2CK(untrained)", "JESD212C.01 5.1 (interface timings are only guaranteed after all required trainings); 5.3 (training required after initialization and latency changes)"),
    pll_unlocked => ("PLL(unlocked)", "JESD212C.01 5.4 / 5.5 (the PLL/DLL must be locked, if enabled); 6.2"),
    // ---- data
    tDIVW => ("tDIVW", "JESD212C.01 7.7 (data input valid window); 8.2 Table 54 note 30"),
}

/// The checker's classification of a `timing.toml` parameter (its `rule` column).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Enforced by the named checker rule.
    Rule(Rule),
    /// Produced by the model (device output timing), not checked.
    Output,
    /// Clock-quality / design-target / vendor-frequency parameter that is not checked.
    Info,
}

/// Map the `rule` column of a timing row to its [`Class`]; `None` if the name is unknown (a gate failure).
pub fn classify_param(rule: &str) -> Option<Class> {
    match rule {
        "output" => Some(Class::Output),
        "info" => Some(Class::Info),
        r => Rule::by_ident(r).map(Class::Rule),
    }
}

/// A reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    pub t_ps: u64,
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GDDR5 {} violated at {} ps: {} [{}]", self.rule.name(), self.t_ps, self.detail, self.rule.src())
    }
}
