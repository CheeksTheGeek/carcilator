// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD232A.01 source, and every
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
            /// JESD232A.01 citation.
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
    tCK => ("tCK", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCK row empty; max = 1/fCK(min) = 1/50 MHz, clause 7.20/7.14)"),
    tCH => ("tCH", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCH row empty)"),
    tCL => ("tCL", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCL row empty)"),
    tCMDS => ("tCMDS", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCMDS row empty)"),
    tCMDH => ("tCMDH", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCMDH row empty)"),
    tAS => ("tAS", "JESD232A.01 8.8 Table 54 (pp.125-130) (tAS row empty)"),
    tAH => ("tAH", "JESD232A.01 8.8 Table 54 (pp.125-130) (tAH row empty)"),
    x_pin => ("x_pin", "JESD232A.01 3.2 (pins are driven High or Low, never floating); 7.1 Table 22 (V = valid signal, H or L)"),
    // ---- initialization
    tINIT1 => ("tINIT1", "JESD232A.01 5.1 Table 12 (p.44)"),
    tINIT2 => ("tINIT2", "JESD232A.01 5.1 Table 12 (p.44)"),
    tRES => ("tRES", "JESD232A.01 5.1 Table 12 (p.44)"),
    tATS => ("tATS", "JESD232A.01 5.1 Table 12 (p.44)"),
    tATH => ("tATH", "JESD232A.01 5.1 Table 12 (p.44)"),
    init_cmd => ("init(command)", "JESD232A.01 5.1 steps 7-9 (CKE_n low after tATH, NOP, then PRECHARGE ALL as the first command)"),
    cfg_strap => ("cfg(strap)", "JESD232A.01 9.2, 9.3 (clamshell x16 mode, MF); 5.1 step 5 (EDC1 / EDC2 high for x32, low for x16 while RESET_n rises)"),
    mr_unset => ("MR(unset)", "JESD232A.01 5.1 (the mode registers have no reset default except termination, ABI, the EDC hold pattern and PASR)"),
    mr_reserved => ("MR(reserved)", "JESD232A.01 4 (reserved states, RFU bits must be programmed to 0); 4.1 - 4.14 (value ranges)"),
    // ---- bank / command sequencing
    state_act_open => ("state(ACT to open bank)", "JESD232A.01 7.5 (a row must be closed before another ACTIVE to the bank); 7.16"),
    state_rw_closed => ("state(RD/WR to closed bank)", "JESD232A.01 7.5, 7.6, 7.9 (a row must be opened before READ or WRITE); 7.16"),
    state_ref_open => ("state(REF with open bank)", "JESD232A.01 7.11.1 (all banks must be precharged prior to the REFRESH command)"),
    state_mrs_busy => ("state(MRS with open bank)", "JESD232A.01 4, 7.4 (mode registers are written with all banks idle and no burst in progress)"),
    state_pd_busy => ("state(PDE/SRE with burst)", "JESD232A.01 7.13 (CKE_n low at all times an access is in progress); 7.12 (SELF REFRESH ENTRY only with all banks idle)"),
    cke_cmd => ("CKE(command)", "JESD232A.01 7.13, 7.12, 7.16 (CKE_n rising only with NOP (PDE) or REFRESH (SRE))"),
    adt_cmd => ("ADT(command)", "JESD232A.01 6.2 (the only commands allowed during address training mode are the special READ, MRS and NOP)"),
    dm_cycle => ("DM(cycle command)", "JESD232A.01 7.8 (the data mask is sent over the address pins in the cycles after WDM / WSM, the command pins stay NOP)"),
    // ---- core timings
    tRC => ("tRC", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRAS => ("tRAS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRAS_max => ("tRAS(max)", "JESD232A.01 8.8 Table 54 (pp.125-130) (tRAS max = 9 * tREFI)"),
    tRCDRD => ("tRCDRD", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRCDWR => ("tRCDWR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRCDRTR => ("tRCDRTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRCDWTR => ("tRCDWTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRCDLTR => ("tRCDLTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRP => ("tRP", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRRDS => ("tRRDS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRRDL => ("tRRDL", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet) (same bank group, bank groups enabled)"),
    tFAW => ("tFAW", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet); rounding: JESD232A.01 7.5 clause divide by tCK and round up"),
    t32AW => ("t32AW", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet); clause 7.5: in general t32AW >= 8 * tFAW"),
    tCCDS => ("tCCDS", "JESD232A.01 3.5 Figure 6 (p.11) (tCCDS = 2 tCK)"),
    tCCDL => ("tCCDL", "JESD232A.01 3.5 Table 5 (p.10) and MR3 (tCCDL = 4 tCK)"),
    tWTRS => ("tWTRS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWTRL => ("tWTRL", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRTPS => ("tRTPS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRTPL => ("tRTPL", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWR => ("tWR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tDAL => ("tDAL", "JESD232A.01 8.8 Table 54 (pp.125-130) note 40 (tDAL = RU(tWR/tCK) + RU(tRP/tCK))"),
    tPPD => ("tPPD", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    // ---- mode register set
    tMRD => ("tMRD", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tLK => ("tLK", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    // ---- refresh
    tRFC => ("tRFC", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet) (scales with density, vendor specific)"),
    tRFCPB => ("tRFCPB", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRREFD => ("tRREFD", "JESD232A.01 7.11.2 Table 30 (p.101)defined here; Table 54 gives no value (vendor datasheet)"),
    tREFTR => ("tREFTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tREFI_postpone => ("tREFI(postpone)", "JESD232A.01 3.4 Table 3 (p.7) (refresh period 1.9 us)"),
    tABREF => ("tABREF", "JESD232A.01 7.11.2 clause (REFRESH at a minimum rate of tABREF = 1 ms for impedance updates)"),
    refpb_cycle => ("REFPB(cycle)", "JESD232A.01 7.11.2 (another REFPB to a bank only after all 16 banks have been refreshed)"),
    cmd_reserved => ("cmd(reserved)", "JESD232A.01 7.1 Table 22, 7.16 (encodings not listed are reserved)"),
    addr_range => ("addr(range)", "JESD232A.01 3.4 Table 3 and note 2 (row range of the density; the top quarter of the 6 Gb / 12 Gb row range is absent)"),
    // ---- self refresh / power down
    tCKE => ("tCKE", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tCKSRE => ("tCKSRE", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tCKSRX => ("tCKSRX", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tXS => ("tXS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet); defined here as tRFC + 10 ns (time for WCK2CK training not included, note 47)"),
    tXP => ("tXP", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tCPDED => ("tCPDED", "JESD232A.01 8.8 Table 54 (pp.125-130) (tCPDED min 2 tCK)"),
    tPD => ("tPD", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet); defined as tCKE"),
    tINIT3 => ("tINIT3", "JESD232A.01 5.1 Table 12 (p.44)"),
    tXHP => ("tXHP", "JESD232A.01 8.8 Table 54 (pp.125-130)"),
    tXSH => ("tXSH", "JESD232A.01 8.8 Table 54 (pp.125-130)"),
    tPD_max => ("tPD(max)", "JESD232A.01 8.8 Table 54 (pp.125-130) (tPD max = 9 * tREFI)"),
    tRDSRE => ("tRDSRE", "JESD232A.01 8.8 Table 54 (pp.125-130) note 45 (read data incl. CRC must be clocked out)"),
    tWRSRE => ("tWRSRE", "JESD232A.01 8.8 Table 54 (pp.125-130) note 46 (write data written to the core, CRC clocked out)"),
    // ---- training
    tLTLTR => ("tLTLTR", "JESD232A.01 8.8 Table 54 (pp.125-130) (tLTLTR min 4 tCK)"),
    tLTLFTR => ("tLTLFTR", "JESD232A.01 8.8 Table 54 (pp.125-130) note (min is vendor specific and does not exceed 8 tCK)"),
    tLTRTR => ("tLTRTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tRDTLT => ("tRDTLT", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWRTLT => ("tWRTLT", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWTRTR => ("tWTRTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWRWTR => ("tWRWTR", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    train_nobank => ("train(no bank open)", "JESD232A.01 6.4, 6.5 (LDFF, RDTR and WRTR need an open bank)"),
    train_lp3 => ("train(LP3 refresh)", "JESD232A.01 4.6 MR5 A2 (LP3: RDTR, WRTR and LDFF are not allowed while a REFRESH is executed)"),
    train_seq => ("train(sequence)", "JESD232A.01 6.4, 6.5 (no READ or WRITE between LDFF / WRTR and RDTR)"),
    tWCK2MRS => ("tWCK2MRS", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tMRSTWCK => ("tMRSTWCK", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet)"),
    tWCK2CKSYNC => ("tWCK2CKSYNC", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet) note 22 (a fraction of tWCK2CK)"),
    tWCK2CK => ("tWCK2CK", "JESD232A.01 8.8 Table 54 (pp.125-130)defined here; Table 54 gives no value (vendor datasheet) note 23"),
    wck2ck_untrained => ("WCK2CK(untrained)", "JESD232A.01 6.1 (interface training sequence); 6.3 (WCK2CK training is required after the listed events)"),
    pll_unlocked => ("PLL(unlocked)", "JESD232A.01 4.2 MR1 A7, 6.3 (the PLL/DLL must be locked, if enabled)"),
    // ---- data
    tDIVW => ("tDIVW", "JESD232A.01 8.8 Table 54 (pp.125-130) (tDIVW row empty); clause 7.7"),
    // ---- QDR operating mode (MR8 A9 = 1) and training counts
    qdr_pll => ("QDR(PLL/DLL off)", "JESD232A.01 3.3 (p.4) and 4.2 MR1 A7 (p.29): the use of the PLL/DLL is mandatory in QDR mode; 8.8 Table 54 (p.125) row tCK (QDR mode: PLL/DLL on only)"),
    qdr_rdqs => ("QDR(RDQS mode)", "JESD232A.01 7.9.2 (p.95): RDQS mode also requires that the operating mode in MR8 bit A9 is set to DDR mode"),
    preamble_ddr => ("DQ preamble(DDR)", "JESD232A.01 4.8 MR7 DQ Preamble (p.38) and 7.9.1 (p.94): DQ preamble is supported in QDR mode only; it must be disabled in DDR mode"),
    dm_reserved => ("DM(LDM = UDM = 1)", "JESD232A.01 7.8 Table 24 (p.78), Tables 25 and 26 (pp.81-82): UDM = LDM = 1 is Reserved"),
    wck_q_missing => ("WCK(quarter phase)", "JESD232A.01 3.3 (p.4): in QDR mode the PLL/DLL generates four equally spaced clock edges per WCK clock cycle (the pins wck01_q / wck23_q are the simulation device for them, docs/design/gddr5x.md GX2)"),
    tWCKQ => ("tWCKQ", "JESD232A.01 3.3 (p.4) and Figure 1 (p.5): four equally spaced WCK edges per cycle in QDR mode; the tolerance on the quarter phase is defined here (UI / 4)"),
    ldff_incomplete => ("LDFF(burst positions)", "JESD232A.01 6.4.1 (p.59): all burst addresses 0 to 15 must be loaded, LDFF15 must be the last of 16 consecutive LDFF commands (DDR mode: LDFF7, burst addresses 0 to 7)"),
    ldff_rdtr_count => ("LDFF/RDTR(count)", "JESD232A.01 6.4.1 (p.59) and 6.4.2 (p.60): the total number of LDFF15 commands modulo 6 must equal the total number of RDTR commands modulo 6 when used in conjunction with RDTR (checkpoint defined here: the first READ / WRITE after the training commands)"),
    wrtr_rdtr_count => ("WRTR/RDTR(count)", "JESD232A.01 6.4.2 (p.60) and 6.5.1 (p.62): the total number of WRTR commands modulo 6 must equal the total number of RDTR commands modulo 6 when used in conjunction with RDTR (checkpoint defined here: the first READ / WRITE after the training commands)"),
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
        write!(f, "GDDR5X {} violated at {} ps: {} [{}]", self.rule.name(), self.t_ps, self.detail, self.rule.src())
    }
}
