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
    tCK => ("tCK", "JESD232A.01 8.8 Table 54 row tCK (p.125) (tCK row empty; max = 1/fCK(min) = 1/50 MHz, clause 7.20/7.14)"),
    tCH => ("tCH", "JESD232A.01 8.8 Table 54 row tCH (p.125) (tCH row empty)"),
    tCL => ("tCL", "JESD232A.01 8.8 Table 54 row tCL (p.125) (tCL row empty)"),
    tCMDS => ("tCMDS", "JESD232A.01 8.8 Table 54 row tCMDS (p.125) (tCMDS row empty)"),
    tCMDH => ("tCMDH", "JESD232A.01 8.8 Table 54 row tCMDH (p.125) (tCMDH row empty)"),
    tAS => ("tAS", "JESD232A.01 8.8 Table 54 row tAS (p.125) (tAS row empty)"),
    tAH => ("tAH", "JESD232A.01 8.8 Table 54 row tAH (p.125) (tAH row empty)"),
    x_pin => ("x_pin", "JESD232A.01 3.2 (p.4) (a device pin is driven High or Low, never floating); 7.1 Table 22 (p.64) (V = valid signal, H or L)"),
    // ---- initialization
    tINIT1 => ("tINIT1", "JESD232A.01 5.1 Table 12 row tINIT1 (p.44)"),
    tINIT2 => ("tINIT2", "JESD232A.01 5.1 Table 12 row tINIT2 (p.44)"),
    tRES => ("tRES", "JESD232A.01 5.1 Table 12 row tRES (p.44)"),
    tATS => ("tATS", "JESD232A.01 5.1 Table 12 row tATS (p.44)"),
    tATH => ("tATH", "JESD232A.01 5.1 Table 12 row tATH (p.44)"),
    init_cmd => ("init(command)", "JESD232A.01 5.1 steps 7-9 (p.43) (CKE_n low after tATH, tINIT3 stable CK clocks, then PRECHARGE ALL as the first command)"),
    cfg_strap => ("cfg(strap)", "JESD232A.01 5.1 step 5 (p.43) (EDC1 / EDC2 high for x32, low for x16 while RESET_n rises); 9.2 (p.138) (clamshell x16 mode); 9.3 (p.141) (MF)"),
    mr_unset => ("MR(unset)", "JESD232A.01 4 (p.24) (no default states are defined for the mode registers except where noted)"),
    mr_reserved => ("MR(reserved)", "JESD232A.01 4 (p.24) (reserved states, RFU bits must be programmed to 0); 4.1 - 4.14 (pp.26-42) (value ranges)"),
    // ---- bank / command sequencing
    state_act_open => ("state(ACT to open bank)", "JESD232A.01 7.5 (p.67) (a row must be closed (precharged) before another ACTIVATE to the bank); 7.16 (p.108)"),
    state_rw_closed => ("state(RD/WR to closed bank)", "JESD232A.01 3.1 (p.3) (accesses begin with the registration of an ACTIVATE command, which is then followed by a READ or WRITE command); 7.9 (p.87)"),
    state_ref_open => ("state(REF with open bank)", "JESD232A.01 7.11.1 (p.97) (all banks must be precharged prior to the REFRESH command)"),
    state_mrs_busy => ("state(MRS with open bank)", "JESD232A.01 4 (p.24) (mode registers are loaded when all banks are idle and no bursts are in progress); 7.4 (p.66)"),
    state_pd_busy => ("state(PDE/SRE with burst)", "JESD232A.01 7.13 (p.105) (CKE_n low at all times an access is in progress); 7.12 (p.101) (SELF REFRESH ENTRY only with all banks idle)"),
    cke_cmd => ("CKE(command)", "JESD232A.01 7.1 Table 22 note 8 (p.64) (CKE_n rising only with NOP (PDE) or REFRESH (SRE)); 7.13 (p.105); 7.12 (p.101)"),
    adt_cmd => ("ADT(command)", "JESD232A.01 6.2 (p.49) (the only commands allowed during address training mode are the special READ, MRS and NOP)"),
    dm_cycle => ("DM(cycle command)", "JESD232A.01 7.8 (p.78) (the write data mask is received over the address pins in the cycles after the WRITE command, the command pins stay NOP)"),
    // ---- core timings
    tRC => ("tRC", "JESD232A.01 8.8 Table 54 row tRC (p.126): defined here; the row gives no value (vendor datasheet)"),
    tRAS => ("tRAS", "JESD232A.01 8.8 Table 54 row tRAS (p.126): defined here; the row gives no value (vendor datasheet)"),
    tRAS_max => ("tRAS(max)", "JESD232A.01 8.8 Table 54 row tRAS (p.126) (tRAS max = 9 * tREFI)"),
    tRCDRD => ("tRCDRD", "JESD232A.01 8.8 Table 54 row tRCDRD (p.126): defined here; the row gives no value (vendor datasheet)"),
    tRCDWR => ("tRCDWR", "JESD232A.01 8.8 Table 54 row tRCDWR (p.126): defined here; the row gives no value (vendor datasheet)"),
    tRCDRTR => ("tRCDRTR", "JESD232A.01 8.8 Table 54 row tRCDRTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRCDWTR => ("tRCDWTR", "JESD232A.01 8.8 Table 54 row tRCDWTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRCDLTR => ("tRCDLTR", "JESD232A.01 8.8 Table 54 row tRCDLTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRP => ("tRP", "JESD232A.01 8.8 Table 54 row tRP (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRRDS => ("tRRDS", "JESD232A.01 8.8 Table 54 row tRRDS (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRRDL => ("tRRDL", "JESD232A.01 8.8 Table 54 row tRRDL (p.127): defined here; the row gives no value (vendor datasheet) (same bank group, bank groups enabled)"),
    tFAW => ("tFAW", "JESD232A.01 8.8 Table 54 row tFAW (p.127): defined here; the row gives no value (vendor datasheet); rounding: JESD232A.01 7.5 clause (p.67) divide by tCK and round up"),
    t32AW => ("t32AW", "JESD232A.01 8.8 Table 54 row t32AW (p.127): defined here; the row gives no value (vendor datasheet); clause 7.5: in general t32AW >= 8 * tFAW"),
    tCCDS => ("tCCDS", "JESD232A.01 3.5 Figure 6 Example 1 (p.11) (tCCDS = 2 tCK); Table 54 row tCCDS (p.127) notes 36, 44"),
    tCCDL => ("tCCDL", "JESD232A.01 3.5 Table 5 rows WRITE to WRITE and READ to READ (p.10) and 4.4 MR3 A11:A10 (p.32) (tCCDL = 4 tCK)"),
    tWTRS => ("tWTRS", "JESD232A.01 8.8 Table 54 row tWTRS (p.127): defined here; the row gives no value (vendor datasheet)"),
    tWTRL => ("tWTRL", "JESD232A.01 8.8 Table 54 row tWTRL (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRTPS => ("tRTPS", "JESD232A.01 8.8 Table 54 row tRTPS (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRTPL => ("tRTPL", "JESD232A.01 8.8 Table 54 row tRTPL (p.127): defined here; the row gives no value (vendor datasheet)"),
    tWR => ("tWR", "JESD232A.01 8.8 Table 54 row tWR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tDAL => ("tDAL", "JESD232A.01 8.8 Table 54 row tDAL (p.127) note 42 (tDAL = RU(tWR/tCK) + RU(tRP/tCK))"),
    tPPD => ("tPPD", "JESD232A.01 8.8 Table 54 row tPPD (p.127): defined here; the row gives no value (vendor datasheet)"),
    // ---- mode register set
    tMRD => ("tMRD", "JESD232A.01 8.8 Table 54 row tMRD (p.128): defined here; the row gives no value (vendor datasheet)"),
    tLK => ("tLK", "JESD232A.01 8.8 Table 54 row tLK (p.128): defined here; the row gives no value (vendor datasheet)"),
    // ---- refresh
    tRFC => ("tRFC", "JESD232A.01 8.8 Table 54 row tRFC (p.128): defined here; the row gives no value (vendor datasheet) (scales with density, vendor specific)"),
    tRFCPB => ("tRFCPB", "JESD232A.01 8.8 Table 54 row tRFCPB (p.128): defined here; the row gives no value (vendor datasheet)"),
    tRREFD => ("tRREFD", "JESD232A.01 7.11.2 Table 30 rows PER-BANK REFRESH / ACTIVATE (other bank) (p.101); Table 54 row tRREFD (p.127): defined here; Table 54 gives no value (vendor datasheet)"),
    tREFTR => ("tREFTR", "JESD232A.01 8.8 Table 54 row tREFTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tREFI_postpone => ("tREFI(postpone)", "JESD232A.01 3.4 Table 3 row Refresh period (p.7) (1.9 us)"),
    tABREF => ("tABREF", "JESD232A.01 7.11.2 paragraph on tABREF (p.99); Table 54 row tABREF (p.128) note 52 (REFRESH at a minimum rate of tABREF = 1 ms for impedance updates)"),
    refpb_cycle => ("REFPB(cycle)", "JESD232A.01 7.11.2 (p.99) (it is illegal to send another REFPB command to a bank unless all 16 banks have been refreshed)"),
    cmd_reserved => ("cmd(reserved)", "JESD232A.01 7.1 Table 22 (p.64), 7.16 (p.108) (encodings not listed are reserved)"),
    addr_range => ("addr(range)", "JESD232A.01 3.4 Table 3 note 2 (p.7) (row range of the density; the top quarter of the 6 Gb / 12 Gb row range is absent)"),
    // ---- self refresh / power down
    tCKE => ("tCKE", "JESD232A.01 8.8 Table 54 row tCKE (p.128): defined here; the row gives no value (vendor datasheet)"),
    tCKSRE => ("tCKSRE", "JESD232A.01 8.8 Table 54 row tCKSRE (p.128): defined here; the row gives no value (vendor datasheet)"),
    tCKSRX => ("tCKSRX", "JESD232A.01 8.8 Table 54 row tCKSRX (p.128): defined here; the row gives no value (vendor datasheet)"),
    tXS => ("tXS", "JESD232A.01 8.8 Table 54 row tXS (p.128): defined here; the row gives no value (vendor datasheet); defined here as tRFC + 10 ns (time for WCK2CK training not included, note 50)"),
    tXP => ("tXP", "JESD232A.01 8.8 Table 54 row tXP (p.128): defined here; the row gives no value (vendor datasheet)"),
    tCPDED => ("tCPDED", "JESD232A.01 8.8 Table 54 row tCPDED (p.128) (tCPDED min 2 tCK)"),
    tPD => ("tPD", "JESD232A.01 8.8 Table 54 row tPD (p.128): defined here; the row gives no value (vendor datasheet); defined as tCKE"),
    tINIT3 => ("tINIT3", "JESD232A.01 5.1 Table 12 row tINIT3 (p.44)"),
    tXHP => ("tXHP", "JESD232A.01 8.8 Table 54 row tXHP (p.128)"),
    tXSH => ("tXSH", "JESD232A.01 8.8 Table 54 row tXSH (p.128)"),
    tPD_max => ("tPD(max)", "JESD232A.01 8.8 Table 54 row tPD (p.128) (tPD max = 9 * tREFI)"),
    tRDSRE => ("tRDSRE", "JESD232A.01 8.8 Table 54 row tRDSRE (p.128) note 48 (read data incl. CRC must be clocked out)"),
    tWRSRE => ("tWRSRE", "JESD232A.01 8.8 Table 54 row tWRSRE (p.128) note 49 (write data written to the core, CRC clocked out)"),
    // ---- training
    tLTLTR => ("tLTLTR", "JESD232A.01 8.8 Table 54 row tLTLTR (p.127) (tLTLTR min 4 tCK)"),
    tLTLFTR => ("tLTLFTR", "JESD232A.01 8.8 Table 54 row tLTLFTR (p.127) notes 45, 46 (the minimum is vendor specific and does not exceed 8 tCK; in DDR mode the parameter refers to LDFF7 instead of LDFF15)"),
    tLTRTR => ("tLTRTR", "JESD232A.01 8.8 Table 54 row tLTRTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tRDTLT => ("tRDTLT", "JESD232A.01 8.8 Table 54 row tRDTLT (p.127): defined here; the row gives no value (vendor datasheet)"),
    tWRTLT => ("tWRTLT", "JESD232A.01 8.8 Table 54 row tWRTLT (p.127): defined here; the row gives no value (vendor datasheet)"),
    tWTRTR => ("tWTRTR", "JESD232A.01 8.8 Table 54 row tWTRTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    tWRWTR => ("tWRWTR", "JESD232A.01 8.8 Table 54 row tWRWTR (p.127): defined here; the row gives no value (vendor datasheet)"),
    train_nobank => ("train(no bank open)", "JESD232A.01 6.4 (p.56), 6.5 (p.61) (LDFF, RDTR and WRTR need a bank that is active)"),
    train_lp3 => ("train(LP3 refresh)", "JESD232A.01 4.6 MR5 A2 (p.35); 6.4.2 (p.60) (LP3: RDTR, WRTR and LDFF are not allowed while a REFRESH is executed)"),
    train_seq => ("train(sequence)", "JESD232A.01 6.4.1 (p.59), 6.4.2 (p.60), 6.5.1 (p.62) (no READ or WRITE commands between LDFF / WRTR and RDTR)"),
    tWCK2MRS => ("tWCK2MRS", "JESD232A.01 8.8 Table 54 row tWCK2MRS (p.126): defined here; the row gives no value (vendor datasheet)"),
    tMRSTWCK => ("tMRSTWCK", "JESD232A.01 8.8 Table 54 row tMRSTWCK (p.126): defined here; the row gives no value (vendor datasheet)"),
    tWCK2CKSYNC => ("tWCK2CKSYNC", "JESD232A.01 8.8 Table 54 row tWCK2CKSYNC (p.126): defined here; the row gives no value (vendor datasheet) note 23 (a fraction of tWCK2CK)"),
    tWCK2CK => ("tWCK2CK", "JESD232A.01 8.8 Table 54 row tWCK2CK (p.126): defined here; the row gives no value (vendor datasheet) note 24"),
    wck2ck_untrained => ("WCK2CK(untrained)", "JESD232A.01 6.1 (p.48) (interface training sequence); 6.3 (p.50) (WCK2CK training must occur after the listed events)"),
    pll_unlocked => ("PLL(unlocked)", "JESD232A.01 4.2 MR1 A7 (p.29); 6.4 (p.56), 6.5 (p.61) (the PLL/DLL must be locked, if enabled)"),
    // ---- data
    tDIVW => ("tDIVW", "JESD232A.01 8.8 Table 54 row tDIVW (p.126) (tDIVW row empty); clause 7.7"),
    // ---- QDR operating mode (MR8 A9 = 1) and training counts
    qdr_pll => ("QDR(PLL/DLL off)", "JESD232A.01 3.3 (p.4) and 4.2 MR1 A7 (p.29): the use of the PLL/DLL is mandatory in QDR mode; 8.8 Table 54 (p.125) row tCK (QDR mode: PLL/DLL on only)"),
    qdr_rdqs => ("QDR(RDQS mode)", "JESD232A.01 7.9.2 (p.95): RDQS mode also requires that the operating mode in MR8 bit A9 is set to DDR mode"),
    preamble_ddr => ("DQ preamble(DDR)", "JESD232A.01 4.8 MR7 DQ Preamble (p.38) and 7.9.1 (p.94): DQ preamble is supported in QDR mode only; it must be disabled in DDR mode"),
    dm_reserved => ("DM(LDM = UDM = 1)", "JESD232A.01 7.8 Table 24 (p.78), Tables 25 and 26 (pp.81-82): UDM = LDM = 1 is Reserved"),
    wck_q_missing => ("WCK(quarter phase)", "JESD232A.01 3.3 (p.4): in QDR mode the PLL/DLL generates four equally spaced clock edges per WCK clock cycle (the pins wck01_q / wck23_q are the simulation device for them, docs/design/gddr5x.md GX2)"),
    tWCKQ => ("tWCKQ", "JESD232A.01 3.3 (p.4) and Figure 1 (p.5) (the standard gives no tolerance for the equal spacing of the four WCK edges)"),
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
