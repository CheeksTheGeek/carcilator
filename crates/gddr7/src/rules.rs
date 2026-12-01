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
    tRFCab => ("tRFCab", Core, "JESD239F §10 Table 150 (p.299) note 63; §6.12.1"),
    tRFCpb => ("tRFCpb", Core, "JESD239F §10 Table 150 (p.299); §6.12.2 Table 93"),
    tRFMab => ("tRFMab", Core, "JESD239F §10 Table 150 (p.299) note 64; §6.13"),
    tRFMpb => ("tRFMpb", Core, "JESD239F §10 Table 150 (p.299) note 64; §6.13"),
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
    tSLX => ("tSLX", Core, "JESD239F §10 Table 150 (p.301); §6.15 (CA0 low pulse width)"),
    ECS_mr => ("ECS(mr)", Feature, "JESD239F §7.2.6 (p.228): Auto ECS (MR22 OP11) is programmed during initialisation and not changed once the first ECS operation occurred unless followed by an ECS reset (MR22 OP10)"),
    tECSint => ("tECSint", Feature, "JESD239F §6.12.1 (p.195), §7.2.6 Table 112 (p.229), Table 150 note 78: with Auto ECS on the host issues REFab with TR = L at an average interval of tECSint (the window is 9 x tECSint, DEFINED HERE like the refresh postponement of 9 x tREFI)"),
    tSLX_ECS => ("tSLX_ECS", Feature, "JESD239F §6.15 (p.211) note 7, Table 150 (p.301): Self Refresh Sleep exit or CATX to the CSP command with Auto ECS on (vendor cell, DEFINED HERE)"),
    tCSP2IRD_ECS => ("tCSP2IRD_ECS", Feature, "JESD239F §7.2.6 (p.231), Table 150 (p.303): the ECS logs read before tCSP2IRD_ECS after the CSP of an ECS enabled Self Refresh Sleep exit may be stale (vendor cell, DEFINED HERE)"),
    hppr_guard => ("hPPR(guard)", Feature, "JESD239F §7.7 (p.257-258), Table 126, Figures 151-152: the guard key is four MR31 MRS commands in the order of Table 126 with only RNOP2 / CNOP2 between them; no other command may interrupt it"),
    hppr_seq => ("hPPR(seq)", Feature, "JESD239F §7.7.1 (p.259) steps 3-7: after the guard key only the ACT with the failing address, the PRE, and the MR31 OP11 = 0 exit may follow, in this order, with RNOP2 / CNOP2 in between; no RD / WR / refresh"),
    hppr_state => ("hPPR(state)", Feature, "JESD239F §7.7.1 (p.259) step 2: before hPPR all banks are precharged and idle and RCK is stopped"),
    hppr_resource => ("hPPR(resource)", Feature, "JESD239F §7.7.1 (p.259) step 1, §6.6.3 Table 86: hPPR is only issued for a bank whose hPPR resource IRA 25 / 26 shows available"),
    hppr_reset => ("hPPR(reset)", Feature, "JESD239F §7.7.1 (p.260) step 9, Figure 153 note 2: RESET_n follows every hPPR procedure (only a further guard key may precede it)"),
    tPGM => ("tPGM", Feature, "JESD239F §7.7.2 Table 128 (p.260), Table 150 (p.303): the PRE comes at least tPGM = 2 s after the ACT"),
    tPGM_Exit => ("tPGM_Exit", Feature, "JESD239F §7.7.2 Table 128, Table 150 (p.303): the exit MR31 OP11 = 0 comes at least tPGM_Exit = tRP after the PRE"),
    tPGMPST => ("tPGMPST", Feature, "JESD239F §7.7.2 Table 128, Table 150 (p.303): at least tPGMPST = 500 us after the exit MR31 OP11 = 0"),
    fWCKPGM => ("fWCKPGM", Feature, "JESD239F §7.7.1 (p.260), Table 128: hPPR is performed with WCK between 200 MHz and 2000 MHz"),
    RAAMMT => ("RAAMMT", Feature, "JESD239F §6.13 (p.201), Table 96: the RAA count of a bank never exceeds RAAMMT: no ACT to a bank whose RAA count reached it before REF / RFM reduced it"),
    RAA_arfm => ("RAA(arfm)", Feature, "JESD239F §6.13.1 (p.203): the RAA counts are brought to 0 (RFM / REF) before MR8 OP[1:0] changes the ARFM level"),
    tDRFM => ("tDRFM", Feature, "JESD239F §6.13.2 (p.205), Table 102, Table 150 (p.299) note 65: after a DRFMpb no ACT, REF or RFM command is supported for tDRFM = 2 x BRC x tRRF"),
    DRFM_rate => ("DRFM(rate)", Feature, "JESD239F §6.13.2 (p.205): no more than 1024 DRFMpb commands to the same bank / row combination within tREF (window DEFINED HERE: 32 ms)"),
    tABREF => ("tABREF", Feature, "JESD239F Table 150 (p.300) note 66: REFab is issued at least every tABREF = 1 ms for the impedance updates of the auto-calibration engine (MR5 OP[8:7] not off)"),
    CSP_retry => ("CSP(retry)", Feature, "JESD239F §7.6 (p.251-252) Figure 148: a CSP retry needs both CAPAR2ERR + 1 tCK4 and tCSP_ACK_POST after the CSP that was not acknowledged, and CAPARBLK disabled"),
    ecctm_cmd => ("ECC_TM(cmd)", Feature, "JESD239F §7.3 (p.238): in the ECC engine test mode the only commands are WR, RD and the MRS that disables the mode"),
    ecctm_seq => ("ECC_TM(seq)", Feature, "JESD239F §7.3 (p.238) step 4A: a single WR is followed by a single RD"),
    ecctm_addr => ("ECC_TM(addr)", Feature, "JESD239F §7.3 (p.238) Figure 131 note 1: the WRITE and READ address must be the same in the ECC engine test mode"),
    tCAOSCO => ("tCAOSCO", Feature, "JESD239F §5.5.2 Table 71 (p.122): the CAOSC_COUNT_VALUE Info Read comes at least MAX(40 ns, 8 nCK4) after the Stop CAOSC MRS"),
    tCAOSCINT => ("tCAOSCINT", Feature, "JESD239F §5.5.2 Table 71 (p.122): the Start CAOSC MRS comes at least MAX(40 ns, 8 nCK4) after the Stop CAOSC MRS"),
    tHSLEEP => ("tHSLEEP", Feature, "JESD239F §6.15.1 (p.213), Table 150 (p.301): Hibernate Self Refresh Sleep is held at least tHSLEEP (vendor cell, defined here) before the CA0 low pulse that starts the exit"),
    tXHP => ("tXHP", Feature, "JESD239F §6.15.1 (p.213), Table 150 (p.301): the CA0 low pulse that exits Hibernate Self Refresh Sleep is at least tXHP = 10 ns wide"),
    tXSH => ("tXSH", Feature, "JESD239F §6.15.1 (p.213), Table 150 (p.301): after the hibernate exit the channel stays in Self Refresh Sleep for at least tXSH = 500 us before the Self Refresh Sleep exit sequence"),
    tSRFSLP => ("tSRFSLP", Feature, "JESD239F §6.15 (p.211), Table 150 (p.301): Self Refresh Sleep is held at least tSRFSLP (vendor cell, defined here) from the SRSE to the first WCK edge after CA0 is sampled low"),
    tSLXFC => ("tSLXFC", Feature, "JESD239F §6.15 (p.212), Table 150 (p.301) notes 69 and 70: after a WCK frequency change (MR12 OP[8:4]) tSLXFC (vendor cell, defined here) follows tSLX before the CSP / CA training, RNOP2 / CNOP2 meanwhile"),
    tVS => ("tVS", Feature, "JESD239F §6.18 (p.218), Table 150 (p.303) note 79: after a supply voltage change in sleep (tCPDED after the entry) tVS passes before the sleep exit (DEFINED HERE: seen through a VDD / VDDQ range change in MR12 OP[3:0])"),
    tCAPAR2CSP => ("tCAPAR2CSP", Feature, "JESD239F §7.6 Table 125 (p.256) note 4, Table 150: a CSP is recognised for sure only CAPAR2ERR + 2 tCK4 after a CA parity error in the wait for the CSP"),
    dpp_error => ("DPP(parity)", Feature, "JESD239F §7.8.1 (p.264), Table 132: the write DPP parity bit does not match the parity of the received data (ERR 0 after WRCRC2ERR, IRA 15 DQ7)"),
    tCSP_PRE => ("tCSP_PRE", Core, "JESD239F §10 Table 150 (p.301); §6.4, §6.15"),
    tPRESLE => ("tPRESLE", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tREFabSLE => ("tREFabSLE", Core, "JESD239F §10 Table 150 (p.301) note 88; §6.15"),
    tREFpbSLE => ("tREFpbSLE", Core, "JESD239F §10 Table 150 (p.301) note 88; §6.15"),
    tMRSSLE => ("tMRSSLE", Core, "JESD239F §10 Table 150 (p.301); §6.15"),
    tRDASLE => ("tRDASLE", Core, "JESD239F §10 Table 150 (p.301) note 47; §6.15"),
    tWRASLE => ("tWRASLE", Core, "JESD239F §10 Table 150 (p.301) note 47; §6.15"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD239F §10 Table 150 (p.302); §4, §6.5"),
    tMOD => ("tMOD", Core, "JESD239F §10 Table 150 (p.302) note 72; §4"),
    tRDMRS => ("tRDMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tWRMRS => ("tWRMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tWRAMRS => ("tWRAMRS", Core, "JESD239F §10 Table 150 (p.302) note 47; §6.11 Table 90"),
    tACTMRS => ("tACTMRS", Core, "JESD239F §10 Table 150 (p.302) note 75; §4"),
    // ---- CA training, CSP, sleep exit
    tCATX => ("tCATX", Core, "JESD239F §10 Table 150 (p.297) = MAX(10 ns, 10 x tCK4); §5.2, §6.4"),
    tCSP_POST => ("tCSP_POST", Core, "JESD239F §10 Table 150 (p.297) note 45; §6.4"),
    csp_phase => ("CSP(sequence)", Core, "JESD239F §6.4 (p.132): CSP exactly once after CATX / SLX, only NOP2 before it, CA bus all high around it"),
    // ---- initialisation
    tINIT1 => ("tINIT1", Core, "JESD239F §3.1 Table 16 (p.36); step 3"),
    tINIT2 => ("tINIT2", Core, "JESD239F §3.1 Table 16 (p.36); step 6-7"),
    tINIT3 => ("tINIT3", Core, "JESD239F §3.1 Table 16 (p.36); step 7-8"),
    tATS => ("tATS", Core, "JESD239F §3.1 Table 16 (p.36); step 4"),
    tATH => ("tATH", Core, "JESD239F §3.1 Table 16 (p.36); step 5"),
    tRES => ("tRES", Core, "JESD239F §3.2 Table 16 (p.36): RESET_n low >= 100 ns with stable power"),
    WCK_fchange => ("WCK(fchange)", Core, "JESD239F §3.1 step 7 (p.34), §6.17 (p.216): a stable WCK clock is maintained and its frequency changes only in Sleep / Self Refresh Sleep (steps 3-5 of the frequency change sequence); outside sleep a change leaves the device state undefined (the tolerance of a period, 1/32 of the previous one, is DEFINED HERE: the specification prints none)"),
    FD_FLAG_pending => ("FD_FLAG(pending)", Feature, "JESD239F §4 (p.40): FD_FLAG may change from 0B to 1B only when no FDMR (MR10-MR15) change waits for the next sleep entry (cancelled by writing the old codes back)"),
    FD_FLAG_mr12 => ("FD_FLAG(MR12)", Feature, "JESD239F §4 (p.40): MR12 controls features that only change in sleep mode, so MR12 changes are only allowed with FD_FLAG = 0B"),
    FD_FLAG_capar => ("FD_FLAG(CAPAR)", Feature, "JESD239F §7.4 (p.239) and §7.5 (p.247): with FD_FLAG = 1B CAPAR2ERR cannot be programmed to a new value while CAPAR is enabled, and CAPARBLK_LAT not while CAPAR and CAPARBLK are enabled"),
    SR_tr => ("SR(TR)", Core, "JESD239F §6.14 (p.207) Table 103, Figure 112 note 1: MRS, IRD, RCKSTRT, RCKSTOP and data training (LDFF, WRTR, RDTR, RDWTEC) are supported in Self Refresh only when TR = H with the SRE command; CATE, SLE and SRX regardless"),
    tSRE2LDFF => ("tSRE2LDFF", Core, "JESD239F §6.14 (p.207) Figure 112 note 1, Table 150 (p.300): Self Refresh entry to LDFF delay (vendor cell, DEFINED HERE)"),
    tSRE2RDTR => ("tSRE2RDTR", Core, "JESD239F §6.14 (p.207) Figure 112 note 1, Table 150 (p.300): Self Refresh entry to RDTR delay (vendor cell, DEFINED HERE; also applied to RDWTEC, which Table 150 does not list)"),
    tSRE2WRTR => ("tSRE2WRTR", Core, "JESD239F §6.14 (p.207) Figure 112 note 1, Table 150 (p.300): Self Refresh entry to WRTR delay (vendor cell, DEFINED HERE)"),
    init_wck => ("INIT(WCK)", Core, "JESD239F §3.1 step 7 (p.34): WCK stable at or below fWCKNRZ(max) = 2 GHz during initialisation"),
    // ---- RCK
    tRCKSTRT2RD => ("tRCKSTRT2RD", Core, "JESD239F §10 Table 150 (p.296); §6.9 Table 88 notes 5, 8"),
    tRCKST2SP => ("tRCKST2SP", Core, "JESD239F §10 Table 150 (p.296); §6.9 Table 88: RCKEN + RCK_LS + tRCK_HS(min)"),
    tRD2RCKSTOP => ("tRD2RCKSTOP", Core, "JESD239F §10 Table 150 (p.296); §6.9 Table 88 note 5: RL + DQERL + BL/8 + tRCKPST(min) - RCKSTOP_LAT, tRCKPST(min) = 2 nCK4"),
    tRCKSP2ST => ("tRCKSP2ST", Core, "JESD239F §10 Table 150 (p.296); §6.9 Table 88 note 6, Table 77 note 4; Figure 87 notes 2 / 3 (p.172): the static postamble of the stopped RCK overlaps the static preamble of the next start at the minimum: RCKSTOP_LAT - floor(tRCK2LZ / tCK4) (the vendor cell is defined here by that figure; a fixed profile minimum would be dominated by it)"),
    tRCKSTOP2MRS => ("tRCKSTOP2MRS", Core, "JESD239F §10 Table 150 (p.302): RCKSTOP_LAT + 2"),
    tRCKSTRT2MRS => ("tRCKSTRT2MRS", Core, "JESD239F §10 Table 150 (p.302): RCKEN + 2"),
    tRCKSTOP2PDE => ("tRCKSTOP2PDE", Core, "JESD239F §10 Table 150 (p.296): RCKSTOP_LAT + 2"),
    tRCKSTRT2PDE => ("tRCKSTRT2PDE", Core, "JESD239F §10 Table 150 (p.296): RCKEN + RCK_LS + 2"),
    tRCKSTOP2MR9_12 => ("tRCKSTOP2MR9_12", Feature, "JESD239F §10 Table 150 (p.296); §6.9 (p.164): RCKSTOP_LAT x tCK4 + 4 x tCK4 + tRCK2HZ(max) before an MR9 or MR12 write"),
    tRCK_ST => ("tRCK_ST", Feature, "JESD239F §10 Table 150 (p.296); §6.9 Table 88 note 2: RCKEN must leave a static preamble of at least 4 nCK4 after tRCK2LZ"),
    tDCC => ("tDCC", Feature, "JESD239F §5.6 Table 72 (p.125), Table 150 note 46 (p.307): the MRS that holds the DCC (MR8 OP6 = 1) comes at least tDCC nCK4 after the MRS that starts it (MR8 OP5 = 1)"),
    tDQE_POST => ("tDQE_POST", Feature, "JESD239F §5.2 (p.79), Table 56 notes: in CA training the host holds CA[4:0] valid for tDQE_POST = MAX(10 ns, 10 nCK4) after DQE changes"),
    tRCK2LZ => ("tRCK2LZ", Feature, "JESD239F §6.9 Table 88 note 1 (p.170): the RCK leaves High-Z for the static levels within tRCK2LZ of the start command (vendor value, defined here)"),
    RCK_ls => ("RCK(ls)", Feature, "JESD239F §6.9 (p.168) item 2, MR9 OP2: the half-rate RCK_LS preamble lasts 2 CK4 cycles (4 RCK cycles) or is skipped"),
    tRCKPST => ("tRCKPST", Feature, "JESD239F §6.9 Table 88 (p.170) and item 6: the high-speed postamble after the last data UI is at least 2 nCK4"),
    tRCK2HZ => ("tRCK2HZ", Feature, "JESD239F §6.9 (p.169) item 4, Table 88 note 4 (p.170): the static postamble lasts at most tRCK2HZ before High-Z (Table 150 prints a vendor maximum, defined here)"),
    tRCK_AON_CATX => ("tRCK_AON_CATX", Feature, "JESD239F §6.9.1 (p.165), §5.2 (p.78), Table 150 note 82 (p.307): after CATX an always-on RCK restarts within tCATX + tCSP_POST"),
    tRCK_AON_SLX => ("tRCK_AON_SLX", Feature, "JESD239F §6.9.1 (p.165), Table 150 note 83 (p.307): after a sleep exit an always-on RCK restarts within tSLX + tCSP_PRE + tCSP_POST"),
    tCATE2RCK => ("tCATE2RCK", Feature, "JESD239F §5.2 (p.78), Table 150 (p.298): after the CA training entry the CK4-rate RCK is on within tCATE + tADR - tCK4"),
    tSLXCAT2RCK => ("tSLXCAT2RCK", Feature, "JESD239F §5.2 (p.78), Table 150 (p.298): after a sleep exit into CA training the CK4-rate RCK is on within tSLX_CAT + tADR - tCK4"),
    RCK_catx_stop => ("RCK(catx_stop)", Feature, "JESD239F §5.2 (p.78): the CK4-rate RCK of CA training stops within tCATX after the CATX command (command RCK modes)"),
    RCK_sleep => ("RCK(sleep)", Feature, "JESD239F §6.9.1 (p.165): a toggling RCK goes to High-Z within tCPDED after SLE / SRSE"),
    tRCK_HS => ("tRCK_HS", Feature, "JESD239F §10 Table 150 (p.296); §6.9 Table 88 note 3: tRCK_HS = RL - RCKEN - RCK_LS (+ RCKSTRT to Read delay) at least tRCK_HS(min)"),
    tMODRCK => ("tMODRCK", Core, "JESD239F §10 Table 150 (p.302), MR9 note 2 (p.53): RCKMODE 00B <-> 11B takes tMODRCK instead of tMOD"),
    tMOD15 => ("tMOD15", Core, "JESD239F §10 Table 150 (p.302); §7.4 (p.241): a CAPAR / CAPARBLK / CAPAR2ERR update takes 2 x tMOD(min), only RNOP2 / CNOP2 legal"),
    tRPD => ("tRPD", Core, "JESD239F §10 Table 150 (p.298); §6.11 Table 90: PREpb to ACT or REFpb (different bank) or MRS = tPPD"),
    tIRD2IRDSA => ("tIRD2IRDSA", Core, "JESD239F §10 Table 150 (p.298); §6.6 Table 77 note 2: back-to-back IRD to the same IRA (IRA 0-7, 32-39, 43) = BL/8"),
    rck_mode => ("RCK(mode)", Feature, "JESD239F §6.9 (p.164-173): RCKSTRT / RCKSTOP only in their RCK modes, RCKEN / RCKSTOP_LAT programming"),
    // ---- info read and data training
    tIRD2IRD => ("tIRD2IRD", Feature, "JESD239F §10 Table 150 (p.298); §6.6"),
    lfsr_mode => ("LFSR(mode)", Feature, "JESD239F §5.4 (p.87), §5.4.1.4 (p.91), §5.4.3.3: LDFF is not allowed with DT_LFSR = 1 (MR23 OP0), RDWTEC is not allowed with DT_LFSR = 0"),
    lfsr_seed => ("LFSR(seed)", Feature, "JESD239F §5.4.1.4 (p.95), MR25 note (p.70): the seeds of all three LFSRs must be programmed after reset and after an LFSR_TYPE change; seed bits [14:11] are 0 for PRBS11"),
    lfsr_eye => ("LFSR(eyemask)", Feature, "JESD239F §5.4.3.5 (p.116): dual 6-bit burst error counters (MR23 OP7 = 1) need DT_EYE_MASK = 00B"),
    train_seq => ("TRAIN(sequence)", Feature, "JESD239F §5.4 (p.87-118): LDFF / RDTR in FIFO mode, WRTR / RDTR / RDWTEC in LFSR mode, TR = H windows"),
    // ---- encodings, states, MRS legality
    state => ("STATE", Core, "JESD239F §2.12 Figure 11 (p.31); §6.7-§6.16 (command not legal in the bank / channel state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD239F §6.2 Table 75 (p.126-130): encoding not in the truth table"),
    cmd_pair => ("CMD(pairing)", Core, "JESD239F §6.2 Table 75 (p.126-130): the column bus carries CNOP1 / CNOP2 with MRS, LDFF, PDE, SLE, SRE, SRSE, PDX, CATE; RNOP2 with CNOP2"),
    x_ca => ("X(CA)", Core, "JESD239F §6.2 Table 75 note 1: V = valid H or L, never floating; an unknown CA level"),
    x_data => ("X(write data)", Core, "JESD239F §6.8 (p.149-163): write data symbols must be valid levels"),
    mr_reserved => ("MR(reserved)", Core, "JESD239F §4 Tables 21-54 (RFU bits and reserved codes), §4 (p.40: MR32-47 RFU)"),
    mr_latency => ("MR(latency)", Core, "JESD239F §10 Tables 151-153 and §4.1.2-§4.1.7 notes: programmed RL / WL / RAS / WR / RTPSB / WRCRC2ERR must lie in the range of the data rate"),
    mr_wck => ("MR(WCK frequency)", Core, "JESD239F §4.1.13 Table 33 note 3; Tables 151-154: MR12 OP[8:4] must name the range of the running WCK"),
    mr_state => ("MR(state)", Core, "JESD239F §4 (p.40): MRS needs all banks idle and tMOD except MR5-7, MR16-21, MR23-26; MR12 only changes with FD_FLAG = 0"),
    mr_combination => ("MR(combination)", Core, "JESD239F §4.1: SEV2ERR / DQE_HZ / CAPARBLK / POISON / SEVERITY / DPP combination rules"),
    // ---- data path, ECC, CAPAR
    crc_error => ("CRC(error)", Feature, "JESD239F §7.1: write CRC mismatch (reported on ERR after WRCRC2ERR)"),
    capar_error => ("CAPAR(error)", Feature, "JESD239F §7.4: even parity of a frame with CAPAR enabled"),
    tCAPAR_UNLOCK => ("tCAPAR_UNLOCK", Feature, "JESD239F §10 Table 150 (p.295); §7.5 (command blocking until CA training with self refresh)"),
    capar_blocked => ("CAPARBLK(command)", Feature, "JESD239F §7.5 (p.244-249): commands after a parity error with blocking are blocked until CA training exit"),
    poison_mode => ("POISON(mode)", Feature, "JESD239F §7.2.4 and Table 21 note 6: SEVERITY must be on when POISON is on"),
    wr_data_enc => ("WR(data encoding)", Feature, "JESD239F §2.9.2: a write burst whose symbols are not 11b7S / 3b2S codewords; severity symbol on a write"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A device output timing the model produces at its profile / nominal value (tWCK2DQO, tADR, tRCK2HZ, ...).
    DeviceOutput,
    /// A host-side analog quantity (CA / DQ input offsets and skews, pulse widths, VOLT / TEMP drifts, WCK / RCK duty): not simulated.
    Analog,
    /// A definition or a frequency limit (tCK4, fWCK*, ...), a derived reference interval or a bound the model takes from the profile.
    Definition,
    /// A specification rule of an optional or analog feature that this model does NOT check (listed in docs/design/gddr7.md "Not checked").
    NotChecked(&'static str),
}

const NC_VREF: &str = "VREFCA / VREFD settling is an analog quantity";
const NC_TRAIN: &str = "CAOSC and the CSP feedback timings are not checked";

/// Classify every timing.toml parameter name; `None` = unknown (the catalogue gate fails).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{Analog, Definition, DeviceOutput, NotChecked};
    if let Some(r) = Rule::by_name(name) {
        return Some(ParamUse::Rule(r));
    }
    let base = name.split('(').next().unwrap_or(name);
    let r = |x: Rule| Some(ParamUse::Rule(x));
    if name == "tRCK_AON_SLX(frequency change)" {
        return r(Rule::tRCK_AON_SLX);
    }
    match base {
        "tRCK_AON_SLX" => r(Rule::tRCK_AON_SLX),
        "tRCK2LZ" => r(Rule::tRCK2LZ),
        "tRAS" => r(Rule::tRAS),
        "tREFI" => r(Rule::tREFI_postpone),
        "tPD" => r(Rule::tPD_max),
        "tCPDED" => r(Rule::tCPDED),
        "tCSP_POST" => r(Rule::tCSP_POST),
        "tREFabSLE" => r(Rule::tREFabSLE),
        "tREFpbSLE" => r(Rule::tREFpbSLE),
        "tCAPAR_UNLOCK" => r(Rule::tCAPAR_UNLOCK),
        "tRTRPDE" => r(Rule::tRDPDE),
        "tDRFMPDE" | "tREF_ECS_PDE" => r(Rule::tREFPDE),
        "tRTRSLE" | "tWTRSLE" | "tRDASRSE" => r(Rule::tRDASLE),
        "tWRASRSE" => r(Rule::tWRASLE),
        "tRTRMRS" => r(Rule::tRDMRS),
        "tCSP_PRE" => r(Rule::tCSP_PRE),
        "tSLX_ECS" => r(Rule::tSLX_ECS),
        "tECSint" => r(Rule::tECSint),
        "tCSP2IRD_ECS" => r(Rule::tCSP2IRD_ECS),
        "tECSC" => Some(DeviceOutput),
        "tSLXFC" => r(Rule::tSLXFC),
        "tHSLEEP" => r(Rule::tHSLEEP),
        "tSRFSLP" => r(Rule::tSRFSLP),
        "tXHP" => r(Rule::tXHP),
        "tXSH" => r(Rule::tXSH),
        "tSLX_CAT" => Some(DeviceOutput),
        "tPGM" => r(Rule::tPGM),
        "tPGM_EXIT" => r(Rule::tPGM_Exit),
        "tPGMPST" => r(Rule::tPGMPST),
        "fWCKPGM" => r(Rule::fWCKPGM),
        "tABREF" => r(Rule::tABREF),
        "tREFIPB" => r(Rule::tREFI_postpone),
        "tVS" => r(Rule::tVS),
        "tVREFCA" | "tVREFCA2" | "tVREFD" | "tVREFD2" | "tVREFD_mode" => Some(NotChecked(NC_VREF)),
        "tCSP_ACK_PRE" | "tCSP_ACK_POST" => Some(DeviceOutput),
        "tCAPAR2CSP" => r(Rule::tCAPAR2CSP),
        "tCAOSCO" => r(Rule::tCAOSCO),
        "tCAOSCINT" => r(Rule::tCAOSCINT),
         "tPRECSP_NOP2" => Some(NotChecked(NC_TRAIN)),
        "tINIT0" | "tINIT4" | "tVALTEMP" | "tRRF" | "tBTT" | "tCAPAR_UNKNOWN" | "tCAPAR_UNKNOWN_WR" | "tRAASRF" => Some(Definition),
        "tCK4" | "tWCK" | "fWCK" | "fWCKNRZ" | "fWCKSERCK" | "fWCKHRCK" => Some(Definition),
        "tWCKH" | "tWCKL" | "tWCK2CA" | "tCA2CA" | "tCAPW" | "tWCK2CA_VOLT" | "tWCK2CA_TEMP" | "tRCKHnD" | "tRCKLnD" | "tRCKH" | "tRCKL" | "tWCK2RCK" | "tWCK2RCK_VOLT" | "tWCK2RCK_TEMP"
        | "tWCK2DQI" | "tDQ2DQI" | "tWCK2DQI_VOLT" | "tWCK2DQI_TEMP" => Some(Analog),
        "tCATE" | "tWCK2DQO" | "tDQ2DQO" | "tWCK2DQO_VOLT" | "tWCK2DQO_TEMP" | "tSEV2ERR" | "tWCK2ERRINT" | "tWCK2ERRO" | "tWCK2ERRO_VOLT" | "tWCK2ERRO_TEMP" | "tADR" | "tCAT_RCK2DQ" | "tCAT_DQ2DQ"
        | "tDQMAPON" | "tDQMAPOFF" | "tODT_off" | "tODT_on" => Some(DeviceOutput),
        _ => None,
    }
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
