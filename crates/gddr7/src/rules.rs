// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD239F source. Every `timing.toml` parameter is
//! classified ([`classify_param`]) as a rule, a latency, a device output the model produces, an analog quantity that is not simulated,
//! or a definition.  A rule whose limit comes from a blank (vendor) cell says so in [`Rule::basis`].

use crate::generated::{Cell, TIMING_ROWS};
use std::fmt;

/// Who checks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The command / bank / timing core (`device.rs`).
    Core,
    /// A feature module (CRC, CA parity, training, ECC, refresh management, power states).
    Feature,
}

/// Where the limit of a rule comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// A number printed in Table 150 / 16.
    SpecNumber,
    /// A formula printed in Table 150 (limits in other parameters, MR latencies).
    SpecFormula,
    /// A blank cell: the value comes from the device profile (defined here).
    Profile,
    /// A rule of the protocol with no timing row (state, encoding, sequence).
    Protocol,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $owner:ident, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            /// The printed parameter name or the rule label.
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn owner(self) -> Owner { match self { $(Rule::$id => Owner::$owner),* } }
            /// JESD239F citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- row / bank sequencing
    tRCDRD => ("tRCDRD", Core, "JESD239F §10 Table 150 (p.298); §6.7"),
    tRCDWR => ("tRCDWR", Core, "JESD239F §10 Table 150 (p.298); §6.7"),
    tRCDLTR => ("tRCDLTR", Core, "JESD239F §10 Table 150 (p.298) note 51"),
    tRCDRTR => ("tRCDRTR", Core, "JESD239F §10 Table 150 (p.298) note 51"),
    tRCDWTR => ("tRCDWTR", Core, "JESD239F §10 Table 150 (p.298) note 51"),
    tRC => ("tRC", Core, "JESD239F §10 Table 150 (p.298) note 49; §6.7"),
    tRAS => ("tRAS", Core, "JESD239F §10 Table 150 (p.298); §6.7, MR3"),
    tRAS_max => ("tRAS(max)", Core, "JESD239F §10 Table 150 (p.298): tRAS max = 9 x tREFI(max)"),
    tRRD => ("tRRD", Core, "JESD239F §10 Table 150 (p.298); §6.7"),
    tRREFD => ("tRREFD", Core, "JESD239F §10 Table 150 (p.298); §6.12.2 Table 93"),
    tLTRR => ("tLTRR", Core, "JESD239F §10 Table 150 (p.298); §5.4"),
    tLTLTR => ("tLTLTR", Core, "JESD239F §10 Table 150 (p.298)"),
    tLTRTR => ("tLTRTR", Core, "JESD239F §10 Table 150 (p.298) note 55"),
    tRPD => ("tRPD", Core, "JESD239F §10 Table 150 (p.298); §6.11 Table 90"),
    tRTPSB => ("tRTPSB", Core, "JESD239F §10 Table 150 (p.298); §6.11 Table 90, MR4"),
    tPPD => ("tPPD", Core, "JESD239F §10 Table 150 (p.298); §6.11 Table 90"),
    tRP => ("tRP", Core, "JESD239F §10 Table 150 (p.298); §6.11"),
    tWR => ("tWR", Core, "JESD239F §10 Table 150 (p.298); §6.11 Table 90, MR4"),
    // ---- column access
    tCCD => ("tCCD", Core, "JESD239F §10 Table 150 (p.298) notes 47, 52, 53"),
    tCCDSB => ("tCCDSB", Core, "JESD239F §10 Table 150 (p.298) note 54"),
    tRDTLT => ("tRDTLT", Core, "JESD239F §10 Table 150 (p.299)"),
    tRTRTLT => ("tRTRTLT", Core, "JESD239F §10 Table 150 (p.299)"),
    tWRTLT => ("tWRTLT", Core, "JESD239F §10 Table 150 (p.299)"),
    tRDRTR => ("tRDRTR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 56"),
    tRTRRD => ("tRTRRD", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 56"),
    tRTRRTR => ("tRTRRTR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 56"),
    tWTRTR => ("tWTRTR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 56"),
    tWRWTR => ("tWRWTR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53"),
    tWRRTR => ("tWRRTR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 56, 57"),
    tWTRWR => ("tWTRWR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 58"),
    tWTR => ("tWTR", Core, "JESD239F §10 Table 150 (p.299) note 59; §6.11 Table 90"),
    tWTRSB => ("tWTRSB", Core, "JESD239F §10 Table 150 (p.299) note 60; §6.11 Table 90"),
    tRTW => ("tRTW", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 61; §6.11 Table 90"),
    tRTRWR => ("tRTRWR", Core, "JESD239F §10 Table 150 (p.299) notes 47, 53, 61"),
    tRDREFab => ("tRDREFab", Core, "JESD239F §10 Table 150 (p.299) note 62"),
    // ---- refresh
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD239F §6.12.1 (p.193-194), Table 150 (p.299): at most 8 REFab postponed, interval <= 9 x tREFI"),
    tREFIPB => ("tREFIPB", Core, "JESD239F §10 Table 150 (p.299); §6.12.2: at most 9 x 16 REFpb per tREFI, 9 per bank"),
    tRFCab => ("tRFCab", Core, "JESD239F §10 Table 150 (p.299) note 63; §6.12.1"),
    tRFCpb => ("tRFCpb", Core, "JESD239F §10 Table 150 (p.299); §6.12.2 Table 93"),
    tRFMab => ("tRFMab", Core, "JESD239F §10 Table 150 (p.299) note 64; §6.13"),
    tRFMpb => ("tRFMpb", Core, "JESD239F §10 Table 150 (p.299) note 64; §6.13"),
    tABREF => ("tABREF", Feature, "JESD239F §10 Table 150 (p.300) note 66; §6.12.1"),
    tREFMRS => ("tREFMRS", Core, "JESD239F §10 Table 150 (p.300) note 84; §6.12.1"),
    tREFLDFF => ("tREFLDFF", Core, "JESD239F §10 Table 150 (p.300) note 84; §6.12.1"),
    tKO => ("tKO", Core, "JESD239F §10 Table 150 (p.300) note 67; §6.12.1 (only RNOP2 / CNOP2 and, with TR = H, training commands after REFab)"),
    refpb_order => ("REFpb(order)", Core, "JESD239F §6.12.2 (p.196): another REFpb to a bank is illegal until all 16 banks were refreshed in the set"),
    // ---- power down / self refresh / sleep
    tPD_max => ("tPD(max)", Core, "JESD239F §10 Table 150 (p.300): power-down entry to exit <= 9 x tREFI(max)"),
    tXP => ("tXP", Core, "JESD239F §10 Table 150 (p.300); §6.16"),
    tACTPDE => ("tACTPDE", Core, "JESD239F §10 Table 150 (p.300); §6.16"),
    tPREPDE => ("tPREPDE", Core, "JESD239F §10 Table 150 (p.300); §6.16"),
    tREFPDE => ("tREFPDE", Core, "JESD239F §10 Table 150 (p.300); §6.16"),
    tMRSPDE => ("tMRSPDE", Core, "JESD239F §10 Table 150 (p.300); §6.16"),
    tRDPDE => ("tRDPDE", Core, "JESD239F §10 Table 150 (p.300) note 47; §6.16"),
    tWRPDE => ("tWRPDE", Core, "JESD239F §10 Table 150 (p.300) note 47; §6.16"),
    tCPDED => ("tCPDED", Core, "JESD239F §10 Table 150 (p.300) note 68; §6.14, §6.15 (RNOP2 / CNOP2 after SRE, SLE, SRSE)"),
    tSR => ("tSR", Core, "JESD239F §10 Table 150 (p.300); §6.14"),
    tXS => ("tXS", Core, "JESD239F §10 Table 150 (p.300); §6.14"),
    tSLEEP => ("tSLEEP", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tSRFSLP => ("tSRFSLP", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tSLX => ("tSLX", Core, "JESD239F §10 Table 150 (p.301); §6.15 (CA0 low pulse width)"),
    tCSP_PRE => ("tCSP_PRE", Core, "JESD239F §10 Table 150 (p.301); §6.4, §6.15"),
    tSLX_CAT => ("tSLX_CAT", Core, "JESD239F §10 Table 150 (p.301), Table 154; §5.2"),
    tPRESLE => ("tPRESLE", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tREFabSLE => ("tREFabSLE", Core, "JESD239F §10 Table 150 (p.301) note 88; §6.15"),
    tREFpbSLE => ("tREFpbSLE", Core, "JESD239F §10 Table 150 (p.301) note 88; §6.15"),
    tMRSSLE => ("tMRSSLE", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tRDASLE => ("tRDASLE", Core, "JESD239F §10 Table 150 (p.301) note 47; §6.15"),
    tWRASLE => ("tWRASLE", Core, "JESD239F §10 Table 150 (p.301) note 47; §6.15"),
    tXHP => ("tXHP", Core, "JESD239F §10 Table 150 (p.302); §6.15.1"),
    tXSH => ("tXSH", Core, "JESD239F §10 Table 150 (p.302); §6.15.1"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD239F §10 Table 150 (p.302); §4, §6.5"),
    tMOD => ("tMOD", Core, "JESD239F §10 Table 150 (p.302) note 72; §4"),
    tMOD15 => ("tMOD15", Core, "JESD239F §10 Table 150 (p.302) note 73; §7.4"),
    tMODRCK => ("tMODRCK", Core, "JESD239F §10 Table 150 (p.302) note 74; §4.1.10"),
    tRDMRS => ("tRDMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tWRMRS => ("tWRMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tWRAMRS => ("tWRAMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tACTMRS => ("tACTMRS", Core, "JESD239F §10 Table 150 (p.302) note 75; §4"),
    tRCKSTRT2MRS => ("tRCKSTRT2MRS", Core, "JESD239F §10 Table 150 (p.302) note 85; §6.9"),
    tRCKSTOP2MRS => ("tRCKSTOP2MRS", Core, "JESD239F §10 Table 150 (p.302) note 86; §6.9"),
    tVREFCA => ("tVREFCA", Core, "JESD239F §10 Table 150 (p.302) note 76; §4.1.15"),
    tVREFD => ("tVREFD", Core, "JESD239F §10 Table 150 (p.302) note 77; §4.1.17"),
    // ---- CA training, CSP, sleep exit
    tCATE => ("tCATE", Core, "JESD239F §10 Table 150 (p.297); §5.2"),
    tCATX => ("tCATX", Core, "JESD239F §10 Table 150 (p.297) = MAX(10 ns, 10 x tCK4); §5.2, §6.4"),
    tDQE_POST => ("tDQE_POST", Core, "JESD239F §10 Table 150 (p.297) = MAX(10 ns, 10 x tCK4); §5.2 Figure 26"),
    tCSP_POST => ("tCSP_POST", Core, "JESD239F §10 Table 150 (p.297) note 45; §6.4"),
    csp_phase => ("CSP(sequence)", Core, "JESD239F §6.4 (p.132): CSP exactly once after CATX / SLX, only NOP2 before it, CA bus all high around it"),
    catx_form => ("CATX(form)", Core, "JESD239F §5.2 (p.78-79), Table 75 note 11: CATX = 16 WCK cycles of all-low CA after 4 cycles of all-high"),
    // ---- initialisation
    tINIT1 => ("tINIT1", Core, "JESD239F §3.1 Table 16 (p.36); step 3"),
    tINIT2 => ("tINIT2", Core, "JESD239F §3.1 Table 16 (p.36); step 6-7"),
    tINIT3 => ("tINIT3", Core, "JESD239F §3.1 Table 16 (p.36); step 7-8"),
    tATS => ("tATS", Core, "JESD239F §3.1 Table 16 (p.36); step 4"),
    tATH => ("tATH", Core, "JESD239F §3.1 Table 16 (p.36); step 5"),
    tRES => ("tRES", Core, "JESD239F §3.2 Table 16 (p.36): RESET_n low >= 100 ns with stable power"),
    init_wck => ("INIT(WCK)", Core, "JESD239F §3.1 step 7 (p.34): WCK stable at or below fWCKNRZ(max) = 2 GHz during initialisation"),
    // ---- RCK
    tRCK_ST => ("tRCK_ST", Feature, "JESD239F §10 Table 150 (p.296) note 23; §6.9"),
    tRCKPST => ("tRCKPST", Feature, "JESD239F §10 Table 150 (p.296); §6.9"),
    tRCKST2SP => ("tRCKST2SP", Feature, "JESD239F §10 Table 150 (p.296) note 25; §6.9.2"),
    tRD2RCKSTOP => ("tRD2RCKSTOP", Feature, "JESD239F §10 Table 150 (p.296) note 26; §6.9.2"),
    tRCKSTRT2RD => ("tRCKSTRT2RD", Feature, "JESD239F §10 Table 150 (p.296) note 27; §6.9.2"),
    tRCKSP2ST => ("tRCKSP2ST", Feature, "JESD239F §10 Table 150 (p.296) note 28; §6.9.2"),
    tRCKSTOP2MR9_12 => ("tRCKSTOP2MR9_12", Feature, "JESD239F §10 Table 150 (p.296) notes 29, 85; §6.9"),
    tRCKSTOP2PDE => ("tRCKSTOP2PDE", Feature, "JESD239F §10 Table 150 (p.296); §6.9, §6.16"),
    tRCKSTRT2PDE => ("tRCKSTRT2PDE", Feature, "JESD239F §10 Table 150 (p.296); §6.9, §6.16"),
    rck_mode => ("RCK(mode)", Feature, "JESD239F §6.9 (p.164-173): RCKSTRT / RCKSTOP only in their RCK modes, RCKEN / RCKSTOP_LAT programming"),
    // ---- info read and data training
    tIRD2IRD => ("tIRD2IRD", Feature, "JESD239F §10 Table 150 (p.298); §6.6"),
    tIRD2IRDSA => ("tIRD2IRDSA", Feature, "JESD239F §10 Table 150 (p.298) notes 47, 48; §6.6"),
    train_seq => ("TRAIN(sequence)", Feature, "JESD239F §5.4 (p.87-118): LDFF / RDTR in FIFO mode, WRTR / RDTR / RDWTEC in LFSR mode, TR = H windows"),
    // ---- encodings, states, MRS legality
    state => ("STATE", Core, "JESD239F §2.12 Figure 11 (p.31); §6.7-§6.16 (command not legal in the bank / channel state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD239F §6.2 Table 75 (p.126-130): encoding not in the truth table"),
    cmd_pair => ("CMD(pairing)", Core, "JESD239F §6.2 Table 75 (p.126-130): the column bus carries CNOP1 / CNOP2 with MRS, LDFF, PDE, SLE, SRE, SRSE, PDX, CATE; RNOP2 with CNOP2"),
    x_ca => ("X(CA)", Core, "JESD239F §6.2 Table 75 note 1: V = valid H or L, never floating; an unknown CA level"),
    x_wck => ("X(WCK)", Core, "JESD239F §2.4: WCK_t / WCK_c must be complementary valid levels"),
    x_data => ("X(write data)", Core, "JESD239F §6.8 (p.149-163): write data symbols must be valid levels"),
    mr_reserved => ("MR(reserved)", Core, "JESD239F §4 Tables 21-54 (RFU bits and reserved codes), §4 (p.40: MR32-47 RFU)"),
    mr_latency => ("MR(latency)", Core, "JESD239F §10 Tables 151-153 and §4.1.2-§4.1.7 notes: programmed RL / WL / RAS / WR / RTPSB / WRCRC2ERR must lie in the range of the data rate"),
    mr_wck => ("MR(WCK frequency)", Core, "JESD239F §4.1.13 Table 33 note 3; Tables 151-154: MR12 OP[8:4] must name the range of the running WCK"),
    mr_state => ("MR(state)", Core, "JESD239F §4 (p.40): MRS needs all banks idle and tMOD except MR5-7, MR16-21, MR23-26; MR12 only changes with FD_FLAG = 0"),
    mr_combination => ("MR(combination)", Core, "JESD239F §4.1: SEV2ERR / DQE_HZ / CAPARBLK / POISON / SEVERITY / DPP combination rules"),
    fd_pending => ("FDMR(pending)", Core, "JESD239F §4 (p.40-41): FD_FLAG may only go 0 -> 1 when no FDMR change is pending"),
    // ---- data path, ECC, CAPAR
    crc_error => ("CRC(error)", Feature, "JESD239F §7.1: write CRC mismatch (reported on ERR after WRCRC2ERR)"),
    capar_error => ("CAPAR(error)", Feature, "JESD239F §7.4: even parity of a frame with CAPAR enabled"),
    tCAPAR_UNLOCK => ("tCAPAR_UNLOCK", Feature, "JESD239F §10 Table 150 (p.295); §7.5 (command blocking until CA training with self refresh)"),
    capar_blocked => ("CAPARBLK(command)", Feature, "JESD239F §7.5 (p.244-249): commands after a parity error with blocking are blocked until CA training exit"),
    poison_mode => ("POISON(mode)", Feature, "JESD239F §7.2.4 and Table 21 note 6: SEVERITY must be on when POISON is on"),
    wr_data_enc => ("WR(data encoding)", Feature, "JESD239F §2.9.2: a write burst whose symbols are not 11b7S / 3b2S codewords; severity symbol on a write"),
    tECSint => ("tECSint", Feature, "JESD239F §10 Table 150 (p.303) note 78; §7.2.6 (REFab TR = L at the density's average interval while ECS is on)"),
    tPGM => ("tPGM", Feature, "JESD239F §10 Table 150 (p.303); §7.7 hPPR"),
    ppr_seq => ("hPPR(sequence)", Feature, "JESD239F §7.7 (p.257-260), Table 54: guard key sequence, bank state, fWCKPGM"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A latency or MR-programmed value used to schedule data / ERR (RL, WL, RAS, WR, ...), judged by `MR(latency)`.
    Latency,
    /// A device output timing the model produces at its profile / nominal value (tWCK2DQO, tADR, tRCK2HZ, ...).
    DeviceOutput,
    /// A host-side analog quantity (CA / DQ input offsets and skews, pulse widths, VOLT / TEMP drifts, WCK / RCK duty): not simulated.
    Analog,
    /// A definition or a frequency limit (tCK4, fWCK*, tCAPAR_UNKNOWN windows, ...) checked at configuration.
    Definition,
    /// A reference interval of a host obligation that the model measures only when the feature is enabled.
    HostRate,
}

/// Classify every timing.toml parameter name; `None` = unknown (the gate fails).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::*;
    let rule = |r: Rule| Some(Rule(r));
    if let Some(r) = crate::rules::Rule::by_name(name) {
        return rule(r);
    }
    let base = name.split('(').next().unwrap_or(name);
    match base {
        "tRAS" => rule(crate::rules::Rule::tRAS),
        "tREFI" => rule(crate::rules::Rule::tREFI_postpone),
        "tPD" => rule(crate::rules::Rule::tPD_max),
        "tCPDED" => rule(crate::rules::Rule::tCPDED),
        "tCSP_POST" => rule(crate::rules::Rule::tCSP_POST),
        "tREFabSLE" => rule(crate::rules::Rule::tREFabSLE),
        "tREFpbSLE" => rule(crate::rules::Rule::tREFpbSLE),
        "tCAPAR_UNLOCK" => rule(crate::rules::Rule::tCAPAR_UNLOCK),
        "tECSint" => Some(HostRate),
        "tPGM_EXIT" | "tPGMPST" => rule(crate::rules::Rule::tPGM),
        "tRTRPDE" => rule(crate::rules::Rule::tRDPDE),
        "tDRFMPDE" | "tREF_ECS_PDE" => rule(crate::rules::Rule::tREFPDE),
        "tRTRSLE" | "tWTRSLE" => rule(crate::rules::Rule::tRDASLE),
        "tRDASRSE" => rule(crate::rules::Rule::tRDASLE),
        "tWRASRSE" => rule(crate::rules::Rule::tWRASLE),
        "tRTRMRS" => rule(crate::rules::Rule::tRDMRS),
        "tVREFCA2" => rule(crate::rules::Rule::tVREFCA),
        "tVREFD2" | "tVREFD_mode" => rule(crate::rules::Rule::tVREFD),
        "tSLX_ECS" | "tSLXFC" | "tHSLEEP" | "tSLXCAT2RCK" | "tSRE2LDFF" | "tSRE2RDTR" | "tSRE2WRTR" | "tCSP2IRD_ECS" => rule(crate::rules::Rule::tSLX),
        "tINIT0" | "tINIT4" | "tVALTEMP" | "tVS" | "tPRECSP_NOP2" | "tCAPAR2CSP" | "tCATE2RCK" | "tDCC" | "tCAOSCO" | "tCAOSCINT" | "tRAASRF" | "tECSC" => Some(Definition),
        "tLTRR" => rule(crate::rules::Rule::tLTRR),
        "tRRF" | "tDRFM" | "tBTT" => Some(Definition),
        "tCK4" | "fWCK" | "tWCK" | "fWCKNRZ" | "fWCKSERCK" | "fWCKHRCK" | "fWCKPGM" | "tCAPAR_UNKNOWN" | "tCAPAR_UNKNOWN_WR" | "tRCK_HS" => Some(Definition),
        "tWCKH" | "tWCKL" | "tWCK2CA" | "tCA2CA" | "tCAPW" | "tWCK2CA_VOLT" | "tWCK2CA_TEMP" | "tRCKHnD" | "tRCKLnD" | "tRCKH" | "tRCKL" | "tWCK2RCK" | "tWCK2RCK_VOLT"
        | "tWCK2RCK_TEMP" | "tWCK2DQI" | "tDQ2DQI" | "tWCK2DQI_VOLT" | "tWCK2DQI_TEMP" => Some(Analog),
        "tWCK2DQO" | "tDQ2DQO" | "tWCK2DQO_VOLT" | "tWCK2DQO_TEMP" | "tSEV2ERR" | "tWCK2ERRINT" | "tWCK2ERRO" | "tWCK2ERRO_VOLT" | "tWCK2ERRO_TEMP" | "tADR" | "tCAT_RCK2DQ"
        | "tCAT_DQ2DQ" | "tRCK_AON_CATX" | "tCSP_ACK_PRE" | "tCSP_ACK_POST" | "tRCK2LZ" | "tRCK2HZ" | "tRCK_AON_SLX" | "tDQMAPON" | "tDQMAPOFF" | "tODT_off" | "tODT_on" => Some(DeviceOutput),
        _ => None,
    }
    .or_else(|| match name {
        "tRCDRD" | "tRCDWR" => None,
        _ => None,
    })
}

/// How the limit of `name` is defined by the specification: from the first row of that name.
pub fn basis_of_name(name: &str) -> Basis {
    let base = |n: &str| n.split('(').next().unwrap_or(n).to_string();
    let b = base(name);
    for r in TIMING_ROWS {
        if r.name == name || base(r.name) == b {
            return match (r.min, r.max) {
                (Cell::Vendor, _) | (_, Cell::Vendor) => Basis::Profile,
                (Cell::Formula(_), _) | (_, Cell::Formula(_)) => Basis::SpecFormula,
                _ => Basis::SpecNumber,
            };
        }
    }
    Basis::Protocol
}

impl Rule {
    pub fn basis(self) -> Basis {
        basis_of_name(self.name())
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (ps).
    pub t_ps: u64,
    /// CK4 cycle index of the offending command (None before the first CSP).
    pub cycle: Option<i64>,
    /// The offending command.
    pub command: Option<&'static str>,
    pub bank: Option<u8>,
    pub detail: String,
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GDDR7 {} violated at {} ps", self.rule.name(), self.t_ps)?;
        if let Some(c) = self.cycle {
            write!(f, " (CK4 cycle {c})")?;
        }
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to bank {b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
