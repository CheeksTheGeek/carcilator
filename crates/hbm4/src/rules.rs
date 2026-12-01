// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (HD8): every check the model performs is a named [`Rule`] with its JESD270-4A source. `Owner::Detect` rules are the
//! errors the device is SUPPOSED to detect and signal (CA / data parity, ECC) rather than protocol violations of the controller.
//! A rule whose limit is vendor specific ("-" in Table 108, HD5) says `vendor` in its source.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A limit or sequence the controller must obey.
    Core,
    /// A condition the device detects and signals on AERR / DERR / SEV (counted apart from violations).
    Detect,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $owner:ident, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn owner(self) -> Owner { match self { $(Rule::$id => Owner::$owner),* } }
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- IEEE 1500 test port (§13.2, Table 146) and lane repair
    tCKTP => ("tCKTP", Core, "JESD270-4A §13.7 Table 146 (WRCK period >= 20 ns)"),
    tCKTPH => ("tCKTPH", Core, "JESD270-4A §13.7 Table 146 (WRCK high >= 0.45 tCKTP)"),
    tCKTPL => ("tCKTPL", Core, "JESD270-4A §13.7 Table 146 (WRCK low >= 0.45 tCKTP)"),
    tWRSTL => ("tWRSTL", Core, "JESD270-4A §13.7 Table 146 (WRST_n low >= 100 ns)"),
    tWINIT1 => ("tWINIT1", Core, "JESD270-4A §13.7 Table 146 (port operation >= 3 tCKTP after WRST_n high)"),
    tSLREP => ("tSLREP", Core, "JESD270-4A §13.7 Table 146 note 17 (SOFT_LANE_REPAIR minimum waiting time, blank in the table: 1 us defined here)"),
    tSMISR => ("tSMISR", Core, "JESD270-4A §13.7 Table 146 note 11 (DWORD / AWORD MISR data capture to WDR capture delay, blank in the table: 100 ns defined here)"),
    tCMISR => ("tCMISR", Core, "JESD270-4A §13.5.10 / Table 146 note 16 (AWORD MISR configuration to MISR operation delay, blank in the table: 100 ns defined here)"),
    lb_cmd => ("LB(command)", Core, "JESD270-4A §6.8.2 c (in the DWORD MISR modes only RD, WR, CNOP and the MR6 / 7 / 10 / 11 / 14 / 15 / 18 MRS are issued on the column bus)"),
    lb_both => ("LB(both)", Core, "JESD270-4A §6.8.2 a (AWORD and DWORD MISR modes cannot be used simultaneously)"),
    aword_entry => ("AWORD(entry)", Core, "JESD270-4A §6.8.2 b (the AWORD MISR modes are entered in precharge power-down / self refresh with CK stopped)"),
    lb_par => ("LB(parity)", Core, "JESD270-4A §6.8.2 Table 62 (a write with WPAR on needs WDBI and ECC (MD) on in the loopback modes: other combinations are Not Allowed)"),
    wsp_protocol => ("WSP(protocol)", Core, "JESD270-4A §13.2.3 (CaptureWR and ShiftWR are not asserted together)"),
    // ---- clock and pin timing
    tCK => ("tCK", Core, "JESD270-4A §10 Table 107 (tCK min per data rate, max 20 ns), note 4"),
    tCH => ("tCH", Core, "JESD270-4A §10 Table 107 (tCH(abs) 0.45..0.55 tCK), note 40"),
    tCL => ("tCL", Core, "JESD270-4A §10 Table 107 (tCL(abs) 0.45..0.55 tCK), note 40"),
    tIS => ("tIS", Core, "JESD270-4A §10 Table 107 (tIS per data rate, R/C/APAR/ARFU against CK)"),
    tIH => ("tIH", Core, "JESD270-4A §10 Table 107 (tIH per data rate)"),
    tCIPW => ("tCIPW", Core, "JESD270-4A §10 Table 107 (tCIPW, command/address single pulse width)"),
    tWDQS => ("tWDQS", Core, "JESD270-4A §10 Table 107 (tWDQS period, tWQSH/tWQSL abs pulse width 0.45..0.55)"),
    x_clock => ("X(clock)", Core, "HD4; JESD270-4A §6.1 (CK_t/CK_c, WDQS_t/c, RESET_n must be defined)"),
    // ---- initialization and reset
    tINIT1 => ("tINIT1", Core, "JESD270-4A §4.1 step 2, Table 7 (RESET_n LOW >= 200 us at power-up)"),
    tPW_RESET => ("tPW_RESET", Core, "JESD270-4A §4.2 step 1, Table 7 (RESET_n LOW >= 1 us with stable power)"),
    tINIT2 => ("tINIT2", Core, "JESD270-4A §4.1 step 3, Table 7 (CK static LOW/HIGH >= 10 ns before RESET_n HIGH)"),
    tINIT3 => ("tINIT3", Core, "JESD270-4A §4.1 step 4, Table 7 (precharged power-down >= 4 ms after RESET_n HIGH)"),
    tINIT4 => ("tINIT4", Core, "JESD270-4A §4.1 step 5, Table 7 (CK stable >= 10 nCK before R[3:0] HIGH)"),
    tINIT5 => ("tINIT5", Core, "JESD270-4A §4.1 step 5, Table 7 (idle >= 200 ns before the first MRS)"),
    tINIT7 => ("tINIT7", Core, "JESD270-4A §4.1 step 4, Table 7 (R[3:0] = PDE and C[2:0] = CNOP >= 2 nCK before CK toggles)"),
    init_incomplete => ("INIT(incomplete)", Core, "JESD270-4A §4.1 steps 5-7 (a command other than RNOP/CNOP/PDX/MRS before the first MRS tINIT5)"),
    // ---- bank / command sequencing
    tRC => ("tRC", Core, "JESD270-4A §10 Table 108 (tRC, vendor); §6.3.2.2 Fig 19"),
    tRAS => ("tRAS", Core, "JESD270-4A §10 Table 108 (tRAS, vendor) / MR4; §6.3.2.4 half-clock rounding"),
    tRAS_max => ("tRAS(max)", Core, "JESD270-4A §10 Table 108 (tRAS max = 9 x tREFI)"),
    tRCDRD => ("tRCDRD", Core, "JESD270-4A §10 Table 108 (tRCDRD, vendor); §6.3.2.2"),
    tRCDWR => ("tRCDWR", Core, "JESD270-4A §10 Table 108 (tRCDWR, vendor); §6.3.2.2"),
    tRRDL => ("tRRDL", Core, "JESD270-4A §10 Table 108 (tRRDL, vendor); §3.2.1 Table 6; ACT/REFpb to ACT/REFpb same bank group"),
    tRRDS => ("tRRDS", Core, "JESD270-4A §10 Table 108 (tRRDS, vendor); §3.2.1 Table 6; ACT/REFpb to ACT/REFpb different bank group"),
    tFAW => ("tFAW", Core, "JESD270-4A §10 Table 108 (tFAW, vendor, note 10); §6.3.2.2.1 Fig 20 (ACT and REFpb)"),
    tRTP => ("tRTP", Core, "JESD270-4A §10 Table 108 (tRTP, vendor) / MR5; §6.3.2.3.1 Table 36"),
    tRP => ("tRP", Core, "JESD270-4A §10 Table 108 (tRP, vendor); §6.3.2.4"),
    tWR => ("tWR", Core, "JESD270-4A §10 Table 108 (tWR, vendor) / MR3; §6.3.2.3.1 Table 36 (WL + 2 + RU(tWR/tCK))"),
    tDAL => ("tDAL", Core, "JESD270-4A §10 Table 108 (tDAL = RU(tWR/tCK) + RU(tRP/tCK), note 12); §6.3.2.3.1 Table 36 (WRA to ACT)"),
    tPPD => ("tPPD", Core, "JESD270-4A §10 Table 108 (tPPD = 2 nCK); §6.3.2.3.1 Table 36"),
    tCCDL => ("tCCDL", Core, "JESD270-4A §10 Table 108 (tCCDL = max(4 nCK, 2.5 ns)), notes 13-14"),
    tCCDS => ("tCCDS", Core, "JESD270-4A §10 Table 108 (tCCDS = 2 nCK), notes 15-16"),
    tCCDR => ("tCCDR", Core, "JESD270-4A §10 Table 108 (tCCDR, vendor, note 17): reads to different SIDs"),
    tWTRL => ("tWTRL", Core, "JESD270-4A §10 Table 108 (tWTRL, vendor); §6.3.2.3.1 Table 36 (WL + 2 + tWTR)"),
    tWTRS => ("tWTRS", Core, "JESD270-4A §10 Table 108 (tWTRS, vendor); §6.3.2.3.1 Table 36 (WL + 2 + tWTR)"),
    tRTW => ("tRTW", Core, "JESD270-4A §10 Table 108 note 18 (system bus turnaround, not a device limit); §6.3.3.2.4 Fig 40"),
    // ---- refresh
    tRFCab => ("tRFCab", Core, "JESD270-4A §10 Table 108 (tRFCab per channel density); §6.3.2.5.1, §6.3.2.5.2 Table 38"),
    tRFCpb => ("tRFCpb", Core, "JESD270-4A §10 Table 108 (tRFCpb per die density); §6.3.2.5.2 Table 38"),
    tRREFD => ("tRREFD", Core, "JESD270-4A §10 Table 108 (tRREFD = max(3 tCK, 8 ns)); §6.3.2.5.2 Fig 27"),
    tREFI_post => ("tREFI(postpone)", Core, "JESD270-4A §6.3.2.5.1 Figs 24-25 (at most 8 REFab postponed, 9 x tREFI between REFab); §10 Table 108 note 23"),
    tREFI_burst => ("tREFI(burst)", Core, "JESD270-4A §6.3.2.5.1 (at most 9 REFab per tREFI); §6.3.2.5.2 (9 REFpb per bank per tREFI)"),
    refpb_set => ("REFpb(set)", Core, "JESD270-4A §6.3.2.5.2 (illegal to REFpb a bank again before all banks of the SID were refreshed; counter reset by reset, REFab, SRE)"),
    raa_mmt => ("RAAMMT", Core, "JESD270-4A §6.3.2.5.3 (no ACT to a bank whose RAA count reached RAAMMT); Table 132 RAAMMT"),
    rfm_level => ("RFM(level)", Core, "JESD270-4A §6.3.2.5.4 Tables 39-40 (illegal RFM level for a device without ARFM; RAA must be 0 before changing the level)"),
    drfm_row => ("DRFM(row)", Core, "JESD270-4A §6.3.2.5.5 (an ACT with DRFM = 1 to an open bank must name the open row and obey tRRDL; DRFM must be enabled in MR0 OP3)"),
    tDRFM2PRE => ("tDRFM2PRE", Core, "JESD270-4A §10 Table 108 (tDRFM2PRE, vendor); §6.3.2.5.5 Fig 32, Table 41"),
    tDRFM => ("tDRFM", Core, "JESD270-4A §6.3.2.5.5.1 Table 42 (tDRFM = 2 x tRRF x BRC after a DRFMpb)"),
    // ---- mode registers
    tMRD => ("tMRD", Core, "JESD270-4A §6.3.3.4 (tMRD, vendor)"),
    tMOD => ("tMOD", Core, "JESD270-4A §6.3.3.4 (tMOD, vendor)"),
    tRDMRS => ("tRDMRS", Core, "JESD270-4A §6.3.3.4, §10 Table 108 (tRDMRS = RL + PL + 2 + RU(...))"),
    tWRMRS => ("tWRMRS", Core, "JESD270-4A §6.3.3.4, §10 Table 108 (tWRMRS = max(RU((tWR + tRP)/tCK), PL + RU(tPARDQ/tCK), 6))"),
    mrs_banks => ("MRS(banks)", Core, "JESD270-4A §6.3.3.4 (MRS only with all banks idle; RNOP on the row bus)"),
    mr_reserved => ("MR(reserved)", Core, "JESD270-4A §5 Tables 10-30 (reserved codes, RFU bits, unsupported option, MA)"),
    mr_latency => ("MR(RL/WL/PL)", Core, "JESD270-4A §5 Tables 11-12 (programmed latencies inside the supported contiguous range)"),
    mr_wr => ("MR(WR)", Core, "JESD270-4A §5 Table 13 note 2 (WR >= RU(tWR/tCK))"),
    mr_ras => ("MR(RAS)", Core, "JESD270-4A §5 Table 14 note 2 (RAS >= RU(tRAS/tCK))"),
    mr_rtp => ("MR(RTP)", Core, "JESD270-4A §5 Table 15 note 2 (RTP >= RU(tRTP/tCK))"),
    mr_combination => ("MR(combination)", Core, "JESD270-4A §6.4 (parity latency vs parity enables), §6.9.6 (ECC test needs SEVR), JESD330-4 §2 (SPHBM4 has no DBIac/DPAR)"),
    // ---- power down and self refresh
    tPD => ("tPD", Core, "JESD270-4A §10 Table 108 (tPD = tCPDED + 6 tCK min)"),
    tPD_max => ("tPD(max)", Core, "JESD270-4A §10 Table 108 (tPD max 9 x tREFI)"),
    tXP => ("tXP", Core, "JESD270-4A §6.3.4.1, §10 Table 108 (tXP = max(10 tCK, 7.5 ns))"),
    tCPDED => ("tCPDED", Core, "JESD270-4A §6.3.4.1, §10 Table 108 (only PDE/CNOP for tCPDED after PDE/SRE)"),
    tCKPDE => ("tCKPDE", Core, "JESD270-4A §6.3.4.1, §10 Table 108 (valid CK clocks after PDE)"),
    tCKPDX => ("tCKPDX", Core, "JESD270-4A §6.3.4.1, §10 Table 108 (>= 5 valid CK clocks before PDX)"),
    tACTPDE => ("tACTPDE", Core, "JESD270-4A §10 Table 108 (tACTPDE >= 1 nCK), §6.3.4.1 Fig 56"),
    tPRPDER => ("tPRPDER", Core, "JESD270-4A §10 Table 108 (tPRPDER >= 1 nCK), Fig 58"),
    tPRPDEF => ("tPRPDEF", Core, "JESD270-4A §10 Table 108 (tPRPDEF >= 1.5 nCK), Fig 58"),
    tREFPDE => ("tREFPDE", Core, "JESD270-4A §10 Table 108 (tREFPDE >= 1 nCK), Fig 57"),
    tREFPBPDE => ("tREFPBPDE", Core, "JESD270-4A §10 Table 108 (tREFPBPDE >= 1 nCK), Fig 57"),
    tMRSPDE => ("tMRSPDE", Core, "JESD270-4A §10 Table 108 (tMRSPDE = tMOD), Fig 55"),
    tRDPDE => ("tRDPDE", Core, "JESD270-4A §10 Table 108 (tRDPDE = RL + PL + 2 + RU(...)), Fig 53"),
    tWRPDE => ("tWRPDE", Core, "JESD270-4A §10 Table 108 (tWRPDE = WL + PL + 3 + RU(tWR/tCK)), note 20"),
    tWRAPDE => ("tWRAPDE", Core, "JESD270-4A §10 Table 108 (tWRAPDE = WL + PL + 3 + WR), note 21, Fig 54"),
    tCKSR => ("tCKSR", Core, "JESD270-4A §6.3.4.2, §10 Table 108 (tCKSR = tCPDED + 6 tCK min in self refresh)"),
    tCKSRE => ("tCKSRE", Core, "JESD270-4A §6.3.4.2, §10 Table 108 (valid CK clocks after SRE)"),
    tCKSRX => ("tCKSRX", Core, "JESD270-4A §6.3.4.2, §10 Table 108 (>= 5 stable CK clocks before SRX)"),
    tRDSRE => ("tRDSRE", Core, "JESD270-4A §10 Table 108 (tRDSRE = RL + PL + 3), Fig 60"),
    tWRSRE => ("tWRSRE", Core, "JESD270-4A §10 Table 108 (tWRSRE = WL + PL + 3 + RU(tWR/tCK) + RU(tRP/tCK)), note 20"),
    tWRASRE => ("tWRASRE", Core, "JESD270-4A §10 Table 108 (tWRASRE = WL + PL + 3 + WR + RU(tRP/tCK)), note 21"),
    tXS => ("tXS", Core, "JESD270-4A §6.3.4.2, §10 Table 108 (tXS = max(10 tCK, tRFC + 10 ns))"),
    tXSMRS => ("tXSMRS", Core, "JESD270-4A §6.3.4.2, §10 Table 108 (tXSMRS = max(10 tCK, 15 ns)); tXSMRSF after a frequency change (vendor)"),
    pd_state => ("PD(state)", Core, "JESD270-4A §6.3.4.1-§6.3.4.2 (no read or write in progress; all banks precharged for SRE; R0 LOW holds the mode)"),
    // ---- command legality
    state => ("STATE", Core, "JESD270-4A §3.3 Fig 3, §6.3.2-§6.3.3 (command not legal in the bank state)"),
    cmd_reserved => ("CMD(reserved)", Core, "JESD270-4A §6.3.1 Table 33 note 4, Table 34 note 4 (encoding not in the truth tables)"),
    x_cmd => ("X(command)", Core, "HD4; JESD270-4A §6.3.1 Tables 33-34 (V = H or L, never floating) and note 2 (R, C, APAR, ARFU driven valid)"),
    act_second => ("ACT(2nd cycle)", Core, "JESD270-4A §6.3.1 Table 33 note 9, Table 35 (after ACT only RNOP, PREpb other bank, PREab other PC on the falling edge)"),
    pre_pair => ("PRE(pairing)", Core, "JESD270-4A §6.3.1 Table 35 (PRE on the falling edge paired with the rising command)"),
    sid_invalid => ("SID(invalid)", Core, "JESD270-4A §3.2 Table 4 notes 5, 6, 8 (RA[13:12] = 11, SID = 11, SID[0] = 1 in 4-High invalid)"),
    ap_illegal => ("AP(illegal)", Core, "JESD270-4A §6.3.2.3.1 Table 36 (a command to a bank in auto-precharge; RD/WR same bank after AP)"),
    mode_cmd => ("MODE(command)", Core, "JESD270-4A §6.1.1 step 1 (WDQS2CK training), §6.9.6 (ECC test mode: only CNOP, WR, RD, MRS), §6.11.3 (DCM: only REF/RFM/RNOP/CNOP/MRS)"),
    // ---- write / read data
    tDQSS => ("tDQSS", Core, "JESD270-4A §10 Table 108 (tDQSS max(-200 ps, -0.2 tCK) .. min(200 ps, 0.2 tCK)), §6.3.3.3.1"),
    tWPRE1 => ("tWPRE1", Core, "JESD270-4A §10 Table 108 (tWPRE1 = 4 tWDQS write preamble); §6.3.3.3"),
    tWPST1 => ("tWPST1", Core, "JESD270-4A §10 Table 108 (tWPST1 = 2 tWDQS write postamble)"),
    tWPRE2 => ("tWPRE2", Core, "JESD270-4A §10 Table 108 (tWPRE2 = 16 tWDQS read preamble of WDQS); §6.3.3.2"),
    tWPST2 => ("tWPST2", Core, "JESD270-4A §10 Table 108 (tWPST2 = 4 tWDQS read postamble of WDQS)"),
    tDIVW => ("tDIVW", Core, "JESD270-4A §10 Table 107 (tDIVW = 0.30 UI around WDQS + tWDQS2DQ_I; DQ/DBI/ECC/DPAR stable)"),
    tDIPW => ("tDIPW", Core, "JESD270-4A §10 Table 107 (tDIPW = 0.55 UI input pulse width)"),
    wr_strobe => ("WR(strobe)", Core, "JESD270-4A §6.3.3.3 (a write burst needs its WDQS edges; WDQS static when idle)"),
    x_data => ("X(write data)", Core, "HD4; JESD270-4A §6.3.3.3 (DQ/DBI/ECC/DPAR defined at the sampling point)"),
    // ---- features that signal errors (counted apart)
    ca_parity => ("CA(parity)", Detect, "JESD270-4A §6.4.1 Table 47 (odd number of HIGH over R, C, ARFU, APAR: AERR)"),
    data_parity => ("DQ(parity)", Detect, "JESD270-4A §6.4.2 Table 48 (odd number of HIGH over data + DPAR: DERR)"),
    ecc_uncorrectable => ("ECC(UE)", Detect, "JESD270-4A §6.9.5 Table 68 (uncorrectable error signalled on SEV)"),
    ecc_correctable => ("ECC(CE)", Detect, "JESD270-4A §6.9.5 Table 68 (corrected error signalled on SEV)"),
    // ---- ECC, training, monitoring
    ecs_order => ("ECS(config)", Core, "JESD270-4A §6.9.4 (ECSCEM before or with ECSREF/ECSSRF, not changed after the first ECS operation; MR9 ECS flag on a device without it)"),
    tOSCAL => ("tOSCAL", Core, "JESD270-4A §6.12.2 Table 79 (tOSCAL <= 6 us, DQ floated by the host; commands only after the stop MRS)"),
    fCKDCA => ("fCKDCA", Core, "JESD270-4A §6.11.1 / §6.11.3, §10 Table 108 note 36 (a DCA code other than 0000 or the DCM needs fCK >= fCKDCA = 1200 MHz)"),
    tDCMM => ("tDCMM", Core, "JESD270-4A §10 Table 108 (tDCMM >= 1 us after enabling the duty cycle monitor)"),
    sphbm4_pins => ("SPHBM4(DBI/DPAR)", Core, "JESD330-4 §2 (DBIac and DPAR are not supported by SPHBM4)"),
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (fs).
    pub t_fs: u64,
    /// CK half-cycle index of the offending event.
    pub hc: u64,
    pub command: Option<&'static str>,
    /// (pseudo channel, bank) if the rule is bank scoped.
    pub bank: Option<(u32, u32)>,
    pub detail: String,
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HBM4 {} violated at {} ps (half-cycle {})", self.rule.name(), self.t_fs as f64 / 1000.0, self.hc)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some((pc, b)) = self.bank {
            write!(f, " to PC{pc} bank {b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
