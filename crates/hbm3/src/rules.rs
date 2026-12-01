// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue: every check the model performs is a named [`Rule`] with its JESD238B.01 source. `vendor` rules are the ones
//! whose limit the standard leaves to the vendor datasheet (Table 93 blank cells): their numbers come from the vendor profile
//! (docs/ref/hbm3/vendor_profile.toml, DEFINED HERE).

use std::fmt;

/// Who implements a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A limit or sequencing check: a violation is a controller error.
    Core,
    /// An error the device is SUPPOSED to detect and report on its pins (parity): counted apart from violations.
    Detect,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $owner:ident, $vendor:expr, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            /// The printed parameter name or the rule label.
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn owner(self) -> Owner { match self { $(Rule::$id => Owner::$owner),* } }
            /// True when the limit is a vendor datasheet value (blank in Table 93; the vendor profile supplies it).
            pub fn vendor(self) -> bool { match self { $(Rule::$id => $vendor),* } }
            /// JESD238B.01 citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

const T93: &str = "JESD238B.01 §10 Table 93";
const T33: &str = "§6.3.2.3.1 Table 33 (p.44)";
const T35: &str = "§6.3.2.6 Table 35 (p.51)";

rules! {
    // ---- IEEE 1500 test port (§13.2, Table 134) and lane repair
    tCKTP => ("tCKTP", Core, false, "JESD238B.01 §13.7 Table 134 (WRCK period >= 20 ns)"),
    tCKTPH => ("tCKTPH", Core, false, "JESD238B.01 §13.7 Table 134 (WRCK high >= 0.45 tCKTP)"),
    tCKTPL => ("tCKTPL", Core, false, "JESD238B.01 §13.7 Table 134 (WRCK low >= 0.45 tCKTP)"),
    tWRSTL => ("tWRSTL", Core, false, "JESD238B.01 §13.7 Table 134 (WRST_n low >= 100 ns)"),
    tWINIT1 => ("tWINIT1", Core, false, "JESD238B.01 §13.7 Table 134 (port operation >= 3 tCKTP after WRST_n high)"),
    tSLREP => ("tSLREP", Core, false, "JESD238B.01 §13.7 Table 134 note 17 (SOFT_LANE_REPAIR minimum waiting time, blank in the table: 1 us defined here)"),
    tSMISR => ("tSMISR", Core, false, "JESD238B.01 §13.7 Table 134 note 11 (DWORD / AWORD MISR data capture to WDR capture delay, blank in the table: 100 ns defined here)"),
    tCMISR => ("tCMISR", Core, false, "JESD238B.01 §13.5.10 / Table 134 note 16 (AWORD MISR configuration to MISR operation delay, blank in the table: 100 ns defined here)"),
    lb_cmd => ("LB(command)", Core, false, "JESD238B.01 §6.8.2 c (in the DWORD MISR modes only RD, WR, CNOP and the MR7 / MR15 MRS are issued on the column bus)"),
    lb_both => ("LB(both)", Core, false, "JESD238B.01 §6.8.2 a (AWORD and DWORD MISR modes cannot be used simultaneously)"),
    aword_entry => ("AWORD(entry)", Core, false, "JESD238B.01 §6.8.2 b (the AWORD MISR modes are entered in precharge power-down / self refresh with CK stopped)"),
    wsp_protocol => ("WSP(protocol)", Core, false, "JESD238B.01 §13.2.3 (CaptureWR and ShiftWR are not asserted together)"),
    // ---- row timings (per pseudo channel)
    tRC => ("tRC", Core, true, "JESD238B.01 §10 Table 93 (tRC, vendor); §6.3.2.2 Fig 18"),
    tRAS => ("tRAS", Core, true, "JESD238B.01 §10 Table 93 (tRAS, vendor); §6.3.2.4 (0.5 x RU(2 t / tCK)); MR4"),
    tRAS_max => ("tRAS(max)", Core, false, "JESD238B.01 §10 Table 93 (tRAS max = 9 x tREFI)"),
    tRCDRD => ("tRCDRD", Core, true, "JESD238B.01 §10 Table 93 (tRCDRD, vendor); §6.3.3.2"),
    tRCDWR => ("tRCDWR", Core, true, "JESD238B.01 §10 Table 93 (tRCDWR, vendor); §6.3.3.3"),
    tRRDL => ("tRRDL", Core, true, "JESD238B.01 §10 Table 93 (tRRDL, vendor, note 8); Table 35 (REFpb)"),
    tRRDS => ("tRRDS", Core, true, "JESD238B.01 §10 Table 93 (tRRDS, vendor, note 9); Table 35 (REFpb)"),
    tFAW => ("tFAW", Core, true, "JESD238B.01 §10 Table 93 (tFAW, vendor, note 10); §6.3.2.2.1 Fig 19"),
    tRTP => ("tRTP", Core, true, "JESD238B.01 §10 Table 93 (tRTP, vendor, notes 11 and 32); §6.3.2.3.1 Table 33"),
    tRP => ("tRP", Core, true, "JESD238B.01 §10 Table 93 (tRP, vendor); §6.3.2.4 (0.5 x RU(2 t / tCK) + 0.5 for an ACT slot)"),
    tWR => ("tWR", Core, true, "JESD238B.01 §10 Table 93 (tWR, vendor, note 32); Table 33 (WL + 2 + RU(tWR / tCK))"),
    tDAL => ("tDAL", Core, false, "JESD238B.01 §10 Table 93 (tDAL, note 12); Table 33 (WRA: WL + 2 + WR + RU(tRP / tCK); RDA: RTP + RU(tRP / tCK))"),
    tPPD => ("tPPD", Core, false, "JESD238B.01 §10 Table 93 (tPPD = 2 nCK); §6.3.2.3 (PRECHARGE spacing per pseudo channel)"),
    // ---- column timings
    tCCDL => ("tCCDL", Core, false, "JESD238B.01 §10 Table 93 (tCCDL = Max(4 nCK, 2.5 ns), notes 13, 14); Table 6"),
    tCCDS => ("tCCDS", Core, false, "JESD238B.01 §10 Table 93 (tCCDS = 2 nCK, notes 15, 16); Table 6"),
    tCCDR => ("tCCDR", Core, true, "JESD238B.01 §10 Table 93 (tCCDR, vendor, note 17); Table 6 note 2"),
    tWTRL => ("tWTRL", Core, true, "JESD238B.01 §10 Table 93 (tWTRL, vendor, note 13); Table 33 (WL + 2 + tWTR)"),
    tWTRS => ("tWTRS", Core, true, "JESD238B.01 §10 Table 93 (tWTRS, vendor, note 15); Table 33 (WL + 2 + tWTR)"),
    tRTW => ("tRTW", Core, false, "JESD238B.01 §10 Table 93 note 18 ((RL + BL/4 - WL + 0.5) x tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min)); §6.3.3.2.4 Fig 36"),
    // ---- refresh
    tRFCab => ("tRFCab", Core, false, "JESD238B.01 §10 Table 93 (tRFCab by density; TBD cells from the profile); Table 35"),
    tRFCpb => ("tRFCpb", Core, false, "JESD238B.01 §10 Table 93 (tRFCpb by density); Table 35"),
    tRREFD => ("tRREFD", Core, false, "JESD238B.01 §10 Table 93 (tRREFD = Max(3 nCK, 8 ns)); Table 35"),
    tREFI_postpone => ("tREFI(postpone)", Core, false, "JESD238B.01 §6.3.2.5 (at most 8 REFab postponed, 9 x tREFI maximum interval, p.47); §6.6 Table 44 (rate)"),
    tREFI_burst => ("tREFI(burst)", Core, false, "JESD238B.01 §6.3.2.5 (at most 9 REFab commands within tREFI, p.47)"),
    tREFIpb_max => ("tREFIpb(max)", Core, false, "JESD238B.01 §6.3.2.5 (maximum interval between refreshes of one bank is 9 x tREFI, p.47)"),
    refpb_order => ("REFpb(order)", Core, false, "JESD238B.01 §6.3.2.6 (every bank of an SID refreshed once before the next set; counter synchronised by REFab/SRE/reset, p.49)"),
    rfm_raammt => ("RFM(RAAMMT)", Core, false, "JESD238B.01 §6.3.2.7 (ACT to a bank at RAAMMT is illegal until REF/RFM reduces the RAA count, p.53)"),
    rfm_level => ("RFM(level)", Core, false, "JESD238B.01 §6.3.2.8 Table 37 (ARFM level on a part not supporting it is illegal, p.55)"),
    // ---- mode registers
    tMOD => ("tMOD", Core, true, "JESD238B.01 §10 Table 93 (tMOD, vendor); §6.3.3.4"),
    tMRD => ("tMRD", Core, true, "JESD238B.01 §10 Table 93 (tMRD, vendor); §6.3.3.4"),
    tRDMRS => ("tRDMRS", Core, false, "JESD238B.01 §10 Table 93 (tRDMRS = RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max)/tCK))"),
    tWRMRS => ("tWRMRS", Core, false, "JESD238B.01 §10 Table 93 (tWRMRS = Max(RU((tWR + tRP)/tCK), PL + RU(tPARDQ/tCK), 6))"),
    mr_reserved => ("MR(reserved)", Core, false, "JESD238B.01 §5 Tables 10-27 (RFU bits, reserved codes, MA4)"),
    mr_wr => ("MR(WR)", Core, false, "JESD238B.01 §5 Table 14 note 2 (WR >= RU(tWR/tCK))"),
    mr_ras => ("MR(RAS)", Core, false, "JESD238B.01 §5 Table 15 note 2 (RAS >= RU(tRAS/tCK))"),
    mr_rtp => ("MR(RTP)", Core, false, "JESD238B.01 §5 Table 16 note 2 (RTP >= tRTP)"),
    mr_latency => ("MR(latency)", Core, false, "JESD238B.01 §5 Tables 12-13 (RL/WL/PL supported range: defined here, RL >= WL)"),
    mr_combination => ("MR(combination)", Core, false, "JESD238B.01 §6.9.6 (ECC engine test needs SEVR), §6.4.2 (parity latency), Table 36 (ARFM level)"),
    // ---- power modes
    tPD => ("tPD", Core, false, "JESD238B.01 §10 Table 93 (tPD min = tCPDED + 6 x tCK)"),
    tPD_max => ("tPD(max)", Core, false, "JESD238B.01 §10 Table 93 (tPD max = 9 x tREFI)"),
    tXP => ("tXP", Core, false, "JESD238B.01 §10 Table 93 (tXP = Max(10 x tCK, 7.5 ns)); §6.3.4.1 Fig 48"),
    tCKPDE => ("tCKPDE", Core, false, "JESD238B.01 §10 Table 93 (tCKPDE = RU(tCPDED / tCK) + 1)"),
    tCKPDX => ("tCKPDX", Core, false, "JESD238B.01 §10 Table 93 (tCKPDX = 5 nCK)"),
    tCPDED => ("tCPDED", Core, false, "JESD238B.01 §10 Table 93 (tCPDED = Max(10 x tCK, 7.5 ns)); §6.3.4.1 (PDE and CNOP held for tCPDED)"),
    tACTPDE => ("tACTPDE", Core, false, "JESD238B.01 §10 Table 93 (tACTPDE = 1 nCK, note 19)"),
    tPRPDER => ("tPRPDER", Core, false, "JESD238B.01 §10 Table 93 (tPRPDER = 1 nCK)"),
    tPRPDEF => ("tPRPDEF", Core, false, "JESD238B.01 §10 Table 93 (tPRPDEF = 1.5 nCK)"),
    tREFPDE => ("tREFPDE", Core, false, "JESD238B.01 §10 Table 93 (tREFPDE = 1 nCK, note 19)"),
    tREFPBPDE => ("tREFPBPDE", Core, false, "JESD238B.01 §10 Table 93 (tREFPBPDE = 1 nCK, note 19)"),
    tMRSPDE => ("tMRSPDE", Core, false, "JESD238B.01 §10 Table 93 (tMRSPDE = tMOD(min))"),
    tRDPDE => ("tRDPDE", Core, false, "JESD238B.01 §10 Table 93 (tRDPDE = RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max)/tCK))"),
    tWRPDE => ("tWRPDE", Core, false, "JESD238B.01 §10 Table 93 (tWRPDE = WL + PL + 3 + RU(tWR/tCK), note 20)"),
    tWRAPDE => ("tWRAPDE", Core, false, "JESD238B.01 §10 Table 93 (tWRAPDE = WL + PL + 3 + WR, note 21)"),
    tCKSR => ("tCKSR", Core, false, "JESD238B.01 §10 Table 93 (tCKSR = tCPDED + 6 x tCK)"),
    tCKSRE => ("tCKSRE", Core, false, "JESD238B.01 §10 Table 93 (tCKSRE = RU(tCPDED / tCK) + 1)"),
    tCKSRX => ("tCKSRX", Core, false, "JESD238B.01 §10 Table 93 (tCKSRX = 5 nCK)"),
    tRDSRE => ("tRDSRE", Core, false, "JESD238B.01 §10 Table 93 (tRDSRE = RL + PL + 3)"),
    tXS => ("tXS", Core, false, "JESD238B.01 §10 Table 93 (tXS = Max(10 x tCK, tRFC(min) + 10 ns)); §6.3.4.2"),
    tXSMRS => ("tXSMRS", Core, false, "JESD238B.01 §10 Table 93 (tXSMRS = Max(10 x tCK, 15 ns))"),
    tXSMRSF => ("tXSMRSF", Core, true, "JESD238B.01 §10 Table 93 (tXSMRSF, vendor); §6.3.4.2 note 1"),
    pd_command => ("PD(command)", Core, false, "JESD238B.01 §6.3.4.1 Table 40 note, §6.3.4.2 (only PDE/CNOP during tCPDED; RNOP/CNOP during tXP/tXS; R0 held LOW)"),
    pd_entry => ("PD(entry)", Core, false, "JESD238B.01 §6.3.4.1 (no PDE while a read or write is in progress); §6.3.4.2 (SRE only with all banks of both PCs precharged)"),
    // ---- clock, command/address pin timing
    tCK_min => ("tCK(min)", Core, false, "JESD238B.01 §10 Table 92 (tCK min per speed bin)"),
    tCK_max => ("tCK(max)", Core, false, "JESD238B.01 §10 Table 92 (tCK max = 20 ns)"),
    tCH_abs => ("tCH(abs)", Core, false, "JESD238B.01 §10 Table 92 (tCH 0.45 .. 0.55 tCK, note 40)"),
    tCL_abs => ("tCL(abs)", Core, false, "JESD238B.01 §10 Table 92 (tCL 0.45 .. 0.55 tCK, note 40)"),
    tIS => ("tIS", Core, false, "JESD238B.01 §10 Table 92 (tIS, note 5)"),
    tIH => ("tIH", Core, false, "JESD238B.01 §10 Table 92 (tIH, note 5)"),
    tCIPW => ("tCIPW", Core, false, "JESD238B.01 §10 Table 92 (tCIPW, note 27)"),
    x_cmd => ("X(command/address)", Core, false, "JESD238B.01 §6.3.1 Table 30/31 note 1-2 (R, C, APAR, ARFU driven to a valid level)"),
    x_clock => ("X(clock)", Core, false, "JESD238B.01 §6.1 (differential CK); §4.1 step 3 (CK static LOW/HIGH before RESET_n)"),
    x_data => ("X(write data)", Core, false, "DD4 (docs/design/hbm3.md); JESD238B.01 §6.3.3.3 (write data DQ/DBI/ECC/DPAR in a write burst)"),
    // ---- strobes and data
    tDQSS => ("tDQSS", Core, false, "JESD238B.01 §10 Table 93 (tDQSS = +-Min(200 ps, 0.2 tCK)); §6.3.3.3"),
    tWDQS => ("tWDQS", Core, false, "JESD238B.01 §10 Table 92 (tWDQS period 0.25-10 ns, note 41)"),
    tWQS_abs => ("tWQSH/L(abs)", Core, false, "JESD238B.01 §10 Table 92 (tWQSH/tWQSL(abs) 0.45 .. 0.55 tWDQS, note 43)"),
    tWPRE1 => ("tWPRE1", Core, false, "JESD238B.01 §10 Table 93 (tWPRE1 = 2 tWDQS); §6.3.3.3"),
    tWPST1 => ("tWPST1", Core, false, "JESD238B.01 §10 Table 93 (tWPST1 = 2 tWDQS); §6.3.3.3"),
    tWPRE2 => ("tWPRE2", Core, false, "JESD238B.01 §10 Table 93 (tWPRE2 = 4 tWDQS read preamble driven by the controller); §6.3.3.2"),
    tWPST2 => ("tWPST2", Core, false, "JESD238B.01 §10 Table 93 (tWPST2 = 2 tWDQS); §6.3.3.2"),
    wdqs_edge => ("WDQS(edge)", Core, false, "JESD238B.01 §6.1, §6.3.3.2, §6.3.3.3 (WDQS toggles only around a read or write burst; static LOW/HIGH otherwise)"),
    tDIVW => ("tDIVW", Core, false, "JESD238B.01 §10 Table 92 (tDIVW 0.30 UI around the WDQS edge: defined here as centred, docs/design/hbm3.md HD3)"),
    tDIPW => ("tDIPW", Core, false, "JESD238B.01 §10 Table 92 (tDIPW 0.55 UI single pulse width, note 27)"),
    // ---- initialization
    tINIT1 => ("tINIT1", Core, false, "JESD238B.01 §4.1 Table 7 (RESET_n low 200 us at power-up)"),
    tPW_RESET => ("tPW_RESET", Core, false, "JESD238B.01 §4.1 Table 7 / §4.3 (RESET_n low 1 us with stable power)"),
    tINIT2 => ("tINIT2", Core, false, "JESD238B.01 §4.1 step 3, Table 7 (CK static LOW/HIGH 10 ns before RESET_n high)"),
    tINIT3 => ("tINIT3", Core, false, "JESD238B.01 §4.1 step 4, Table 7 (precharged power-down 4 ms after RESET_n high)"),
    tINIT4 => ("tINIT4", Core, false, "JESD238B.01 §4.1 step 5, Table 7 (CK stable 10 nCK before R[3:0] HIGH)"),
    tINIT5 => ("tINIT5", Core, false, "JESD238B.01 §4.1 step 5, Table 7 (200 ns before the first MRS)"),
    tINIT7 => ("tINIT7", Core, false, "JESD238B.01 §4.1 step 4, Table 7 (R[3:0] = PDE, C[2:0] = CNOP 2 nCK before CK toggles)"),
    init_incomplete => ("INIT(incomplete)", Core, false, "JESD238B.01 §5 (all mode registers must be initialised before use; the set MR1-MR5 is defined here)"),
    // ---- protocol and state
    state => ("STATE", Core, false, "JESD238B.01 §3.3 Fig 3; §6.3.2-§6.3.3 (command not legal in the bank state)"),
    cmd_illegal => ("CMD(illegal)", Core, false, "JESD238B.01 §6.3.1 Table 30/31 note 4 (encodings not shown are reserved)"),
    act_slot => ("PRE(slot)", Core, false, "JESD238B.01 §6.3.1 Table 32 (commands allowed on the falling edge after a row command); Table 30 note 9"),
    addr_range => ("ADDR(range)", Core, false, "JESD238B.01 §3.2 Table 4 (row/bank range of the density; RA[14:13] = 11 invalid)"),
    wdqs2ck_mode => ("WDQS2CK(mode)", Core, false, "JESD238B.01 §6.1.1 (only REFab, REFpb, RFMab, RFMpb, RNOP, CNOP and MRS in WDQS-to-CK training)"),
    dcm_mode => ("DCM(mode)", Core, false, "JESD238B.01 §6.11.2 (only REFab, REFpb, RFMab, RFMpb, RNOP, CNOP and MRS while the duty cycle monitor is on)"),
    tDCMM => ("tDCMM", Core, false, "JESD238B.01 §10 Table 134 note 37, §6.11.2 (the measurement runs from the enabling MRS until tDCMM = 1 us has been met; disabling earlier is defined here as a violation)"),
    fCKDCA => ("fCKDCA", Core, false, "JESD238B.01 §6.11.1 / §6.11.2, §10 Table 134 note 36 (a DCA code other than 0000 or the DCM needs fCK >= fCKDCA = 1200 MHz)"),
    ecctm_mode => ("ECCTM(mode)", Core, false, "JESD238B.01 §6.9.6 Table 61 notes (only CNOP, WR, RD and MRS in the ECC engine test mode)"),
    // ---- errors the device detects and reports on its pins
    ca_parity_error => ("CA_PARITY(error)", Detect, false, "JESD238B.01 §6.4.1 Table 42 (odd parity over R, C, ARFU, APAR drives AERR)"),
    data_parity_error => ("DATA_PARITY(error)", Detect, false, "JESD238B.01 §6.4.2 Table 43 (write data parity mismatch drives DERR)"),
}

/// How a `timing.toml` parameter is used by the model (the KAT checks every parameter is classified).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A device output the model produces at its nominal value (not a check).
    DeviceOutput,
    /// A latency or value read by other rules (PL, tREFI, RAA, ...).
    Input,
    /// Electrical or characterisation figure, not simulated.
    NotSimulated,
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::*;
    let r = |x: crate::Rule| Some(ParamUse::Rule(x));
    match name {
        "fCK" => r(crate::Rule::tCK_min),
        "tCK" => r(crate::Rule::tCK_min),
        "tCH(abs)" => r(crate::Rule::tCH_abs),
        "tCL(abs)" => r(crate::Rule::tCL_abs),
        "tIS" => r(crate::Rule::tIS),
        "tIH" => r(crate::Rule::tIH),
        "tCIPW" => r(crate::Rule::tCIPW),
        "tWDQS" => r(crate::Rule::tWDQS),
        "tWQSH(avg)" | "tWQSL(avg)" => Some(NotSimulated),
        "tWQSH(abs)" | "tWQSL(abs)" => r(crate::Rule::tWQS_abs),
        "tDIPW" => r(crate::Rule::tDIPW),
        "tDIVW" => r(crate::Rule::tDIVW),
        "tWDQS2DQ_I" | "tWDQS2DQ_I_VOLT" | "tWDQS2DQ_I_TEMP" | "tDQ2DQtra_I" | "tDQ2DQter_I" => Some(NotSimulated),
        "tQSH" | "tQSL" | "tQH" | "tQW" | "tDQSQtra" | "tDQ2DQtra_O" | "tDQ2DQter_O" | "tWDQS2DQ_O" | "tWDQS2DQ_O_VOLT"
        | "tWDQS2DQ_O_TEMP" | "tLZ" | "tHZ" | "tRPRE" | "tRPST" => Some(DeviceOutput),
        "tRC" => r(crate::Rule::tRC),
        "tRAS" => r(crate::Rule::tRAS),
        "tRCDRD" => r(crate::Rule::tRCDRD),
        "tRCDWR" => r(crate::Rule::tRCDWR),
        "tRRDL" => r(crate::Rule::tRRDL),
        "tRRDS" => r(crate::Rule::tRRDS),
        "tFAW" => r(crate::Rule::tFAW),
        "tRTP" => r(crate::Rule::tRTP),
        "tRP" => r(crate::Rule::tRP),
        "tWR" => r(crate::Rule::tWR),
        "tDAL" => r(crate::Rule::tDAL),
        "tPPD" => r(crate::Rule::tPPD),
        "RAA" => Some(Input),
        "tCCDL" => r(crate::Rule::tCCDL),
        "tCCDS" => r(crate::Rule::tCCDS),
        "tCCDR" => r(crate::Rule::tCCDR),
        "tWTRL" => r(crate::Rule::tWTRL),
        "tWTRS" => r(crate::Rule::tWTRS),
        "tRTW" => r(crate::Rule::tRTW),
        "tPD" => r(crate::Rule::tPD),
        "tXP" => r(crate::Rule::tXP),
        "tCKPDE" => r(crate::Rule::tCKPDE),
        "tCKPDX" => r(crate::Rule::tCKPDX),
        "tCPDED" => r(crate::Rule::tCPDED),
        "tACTPDE" => r(crate::Rule::tACTPDE),
        "tPRPDER" => r(crate::Rule::tPRPDER),
        "tPRPDEF" => r(crate::Rule::tPRPDEF),
        "tREFPDE" => r(crate::Rule::tREFPDE),
        "tREFPBPDE" => r(crate::Rule::tREFPBPDE),
        "tMRSPDE" => r(crate::Rule::tMRSPDE),
        "tRDPDE" => r(crate::Rule::tRDPDE),
        "tWRPDE" => r(crate::Rule::tWRPDE),
        "tWRAPDE" => r(crate::Rule::tWRAPDE),
        "tCKSR" => r(crate::Rule::tCKSR),
        "tCKSRE" => r(crate::Rule::tCKSRE),
        "tCKSRX" => r(crate::Rule::tCKSRX),
        "tRDSRE" => r(crate::Rule::tRDSRE),
        "tXS" => r(crate::Rule::tXS),
        "tXSMRS" => r(crate::Rule::tXSMRS),
        "tXSMRSF" => r(crate::Rule::tXSMRSF),
        "tRAASRF" | "tREFI" => Some(Input),
        "tRREFD" => r(crate::Rule::tRREFD),
        "tDQSS" => r(crate::Rule::tDQSS),
        "tWDQS2CK" | "tWDQS2PD" => Some(DeviceOutput),
        "tMOD" => r(crate::Rule::tMOD),
        "tMRD" => r(crate::Rule::tMRD),
        "tRDMRS" => r(crate::Rule::tRDMRS),
        "tWRMRS" => r(crate::Rule::tWRMRS),
        "tVREFD" | "tFVREFD" => Some(NotSimulated),
        "tPARAC" | "tPARDQ" => Some(DeviceOutput),
        "tWPRE1" => r(crate::Rule::tWPRE1),
        "tWPRE2" => r(crate::Rule::tWPRE2),
        "tWPST1" => r(crate::Rule::tWPST1),
        "tWPST2" => r(crate::Rule::tWPST2),
        "fCKDCA" => r(crate::Rule::fCKDCA),
        "tDCMM" => r(crate::Rule::tDCMM),
        "tINIT0" => Some(NotSimulated),
        "tINIT1" => r(crate::Rule::tINIT1),
        "tINIT2" => r(crate::Rule::tINIT2),
        "tINIT3" => r(crate::Rule::tINIT3),
        "tINIT4" => r(crate::Rule::tINIT4),
        "tINIT5" => r(crate::Rule::tINIT5),
        "tINIT6" => Some(DeviceOutput),
        "tINIT7" => r(crate::Rule::tINIT7),
        "tPW_RESET" => r(crate::Rule::tPW_RESET),
        _ => None,
    }
}

/// One reported violation (or device-detected error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (ps).
    pub t_ps: u64,
    /// Half-cycle index of the offending event.
    pub hc: u64,
    /// The offending command, if any.
    pub command: Option<&'static str>,
    /// (pseudo channel, bank) if the rule is bank-scoped.
    pub bank: Option<(u8, u16)>,
    pub detail: String,
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HBM3 {} violated at {} ps (half cycle {})", self.rule.name(), self.t_ps, self.hc)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some((p, b)) = self.bank {
            write!(f, " to PC{p} bank {b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}

const _: (&str, &str, &str) = (T93, T33, T35);
