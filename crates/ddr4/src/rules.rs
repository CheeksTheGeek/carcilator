// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (DD5): every check the model performs is a named [`Rule`] with its JESD79-4C source, and every
//! `timing.toml` parameter is classified ([`classify_param`]) as a core rule, a feature-owned rule (implemented by the
//! feature modules on top of this crate) or a device-output / clock-quality guarantee that the model produces rather
//! than checks.

use std::fmt;

/// Who implements a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Checked by this crate.
    Core,
    /// Registered here (name, source, resolved limits) and checked by a feature module (CRC, CA parity, MPR, write
    /// leveling, PDA, CAL, gear-down, MPSM, ODT, DLL-off, ...).
    Feature,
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
            /// JESD79-4C citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

const T13_4: &str = "JESD79-4C §13.4 Table 169/170";

rules! {
    // ---- bank / command sequencing
    tRCD => ("tRCD", Core, "JESD79-4C §10 Tables 144-150 (tRCD); §4.22"),
    tRP => ("tRP", Core, "JESD79-4C §10 Tables 144-150 (tRP); §4.23"),
    tRAS => ("tRAS", Core, "JESD79-4C §10 Tables 144-150 (tRAS min); §4.24.3"),
    tRAS_max => ("tRAS(max)", Core, "JESD79-4C §10 Tables 144-150 (tRAS max = 9 x tREFI)"),
    tRC => ("tRC", Core, "JESD79-4C §10 Tables 144-150 (tRC); §4.24.3"),
    tRRD_S => ("tRRD_S", Core, "JESD79-4C §13.4 Table 169/170 (tRRD_S); §4.19 Fig 71"),
    tRRD_L => ("tRRD_L", Core, "JESD79-4C §13.4 Table 169/170 (tRRD_L); §4.19 Fig 71"),
    tFAW => ("tFAW", Core, "JESD79-4C §13.4 Table 169/170 (tFAW); §4.19 Fig 72"),
    tCCD_S => ("tCCD_S", Core, "JESD79-4C §13.4 Table 169/170 (tCCD_S); §4.19 Figs 69-70"),
    tCCD_L => ("tCCD_L", Core, "JESD79-4C §13.4 Table 169/170 (tCCD_L), MR6 Table 32; §4.19 Figs 69-70"),
    tCCD_pre2 => ("tCCD(2tCK preamble)", Core, "JESD79-4C §4.20.1 Fig 77, §4.20.2 Fig 95 (tCCD = 5 not allowed with a 2 tCK preamble)"),
    tWTR_S => ("tWTR_S", Core, "JESD79-4C §13.4 Table 169/170 (tWTR_S, note 1); §4.25.6 Table 85"),
    tWTR_L => ("tWTR_L", Core, "JESD79-4C §13.4 Table 169/170 (tWTR_L, note 1); §4.25.6 Table 85"),
    tRTW => ("tRTW", Core, "JESD79-4C §4.25.6 Table 85 (Read to Write: CL - CWL + RBL/2 + 1 tCK + tWPRE)"),
    tRTP => ("tRTP", Core, "JESD79-4C §13.4 Table 169/170 (tRTP); §4.24.3"),
    tWR => ("tWR", Core, "JESD79-4C §13.4 Table 169/170 (tWR, note 1); §4.25.5 Figs 145-148"),
    tDAL => ("tDAL", Core, "JESD79-4C §13.4 Table 169/170 (tDAL(min), note 52); §3.5 Table 14"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD79-4C §3.4.1; §13.4 Table 169/170 (tMRD)"),
    tMOD => ("tMOD", Core, "JESD79-4C §3.4.1; §13.4 Table 169/170 (tMOD)"),
    // ---- refresh
    tRFC => ("tRFC", Core, "JESD79-4C §4.26 Fig 157; §13.4 Table 169/170 (tRFC1/2/4)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD79-4C §4.26 Fig 158 (at most 8 REF postponed, 9 x tREFI); §13.2 Table 168"),
    tREFI_burst => ("tREFI(burst)", Core, "JESD79-4C §4.26 (at most 16 REF within 2 x tREFI; 32/4 x tREFI2; 64/8 x tREFI4)"),
    fgr_rate_change => ("FGR(rate change)", Core, "JESD79-4C §4.9.3 conditions 1-4 (even/multiple-of-four REF2x/REF4x)"),
    srx_extra_ref => ("SRX(extra REF)", Core, "JESD79-4C §4.27 (one extra REF after SRX before the next SRE)"),
    // ---- self refresh
    tXS => ("tXS", Core, "JESD79-4C §4.27 Fig 160; §13.4 Table 169/170 (tXS)"),
    tXS_FAST => ("tXS_FAST", Core, "JESD79-4C §4.27; §13.4 Table 169/170 (tXS_FAST(min))"),
    tXS_ABORT => ("tXS_ABORT", Core, "JESD79-4C §4.27 Fig 160 note 4; §13.4 Table 169/170 (tXS_ABORT(min))"),
    tXSDLL => ("tXSDLL", Core, "JESD79-4C §4.27; §13.4 Table 169/170 (tXSDLL)"),
    tCKESR => ("tCKESR", Core, "JESD79-4C §4.27; §13.4 Table 169/170 (tCKESR)"),
    tCKSRE => ("tCKSRE", Core, "JESD79-4C §4.27; §13.4 Table 169/170 (tCKSRE)"),
    tCKSRX => ("tCKSRX", Core, "JESD79-4C §4.27; §13.4 Table 169/170 (tCKSRX)"),
    // ---- power down
    tCKE => ("tCKE", Core, "JESD79-4C §4.28; §4.2 Table 36 note 6; §13.4 Table 169/170 (tCKE)"),
    tPD => ("tPD", Core, "JESD79-4C §4.28.2; §13.4 Table 169/170 (tPD min = tCKE)"),
    tPD_max => ("tPD(max)", Core, "JESD79-4C §4.28.1; §13.4 Table 169/170 (tPD max = 9 x tREFI)"),
    tXP => ("tXP", Core, "JESD79-4C §4.28.1; §13.4 Table 169/170 (tXP)"),
    tCPDED => ("tCPDED", Core, "JESD79-4C §4.28.1, §4.27 (DES after PDE/SRE); §13.4 Table 169/170 (tCPDED)"),
    tACTPDEN => ("tACTPDEN", Core, "JESD79-4C §4.28.1 Fig 169; §13.4 Table 169/170"),
    tPRPDEN => ("tPRPDEN", Core, "JESD79-4C §4.28.1 Fig 170; §13.4 Table 169/170"),
    tREFPDEN => ("tREFPDEN", Core, "JESD79-4C §4.28.1 Fig 168; §13.4 Table 169/170"),
    tMRSPDEN => ("tMRSPDEN", Core, "JESD79-4C §4.28.1 Fig 171; §13.4 Table 169/170"),
    tRDPDEN => ("tRDPDEN", Core, "JESD79-4C §4.28.1 Fig 164; §13.4 Table 169/170 (RL+4+1)"),
    tWRPDEN => ("tWRPDEN", Core, "JESD79-4C §4.28.1 Fig 166; §13.4 Table 169/170 (WL+4+tWR/tCK, note 4)"),
    tWRAPDEN => ("tWRAPDEN", Core, "JESD79-4C §4.28.1 Fig 165; §13.4 Table 169/170 (WL+4+WR+1, note 5)"),
    tWRPBC4DEN => ("tWRPBC4DEN", Core, "JESD79-4C §4.28.1; §13.4 Table 169/170 (WL+2+tWR/tCK)"),
    tWRAPBC4DEN => ("tWRAPBC4DEN", Core, "JESD79-4C §4.28.1; §13.4 Table 169/170 (WL+2+WR+1)"),
    // ---- ZQ and DLL
    tZQinit => ("tZQinit", Core, "JESD79-4C §4.12; §13.4 Table 169/170 (tZQinit)"),
    tZQoper => ("tZQoper", Core, "JESD79-4C §4.12; §13.4 Table 169/170 (tZQoper)"),
    tZQCS => ("tZQCS", Core, "JESD79-4C §4.12; §13.4 Table 169/170 (tZQCS)"),
    tDLLK => ("tDLLK", Core, "JESD79-4C §3.3.1 step 14, §4.4; §13.4 Table 169/170 (tDLLK)"),
    // ---- initialization
    init_no_reset => ("INIT(no reset)", Core, "JESD79-4C §3.3.1 step 1 (RESET_n low at power-up)"),
    init_reset_pulse => ("INIT(RESET_n pulse)", Core, "JESD79-4C §3.3.1 step 1 (200 us); §8.6.1 Table 127 (tPW_RESET 1.0 us)"),
    init_cke_before_reset => ("INIT(CKE low before RESET_n)", Core, "JESD79-4C §3.3.1 step 1, §3.3.3 (CKE low >= 10 ns before RESET_n high)"),
    init_reset_to_cke => ("INIT(RESET_n to CKE)", Core, "JESD79-4C §3.3.1 step 2 (500 us)"),
    init_clock => ("INIT(clock stable)", Core, "JESD79-4C §3.3.1 step 3 (clock stable 10 ns or 5 tCK before CKE high; DES at CKE high)"),
    tXPR => ("tXPR", Core, "JESD79-4C §3.3.1 step 5; §13.4 Table 169/170 (tXPR)"),
    init_mrs_order => ("INIT(MRS order)", Core, "JESD79-4C §3.3.1 steps 6-13 (MR3, MR6, MR5, MR4, MR2, MR1, MR0, ZQCL)"),
    init_incomplete => ("INIT(incomplete)", Core, "JESD79-4C §3.3.1 steps 6-15 (command before initialization completes)"),
    init_cke => ("INIT(CKE)", Core, "JESD79-4C §3.3.1 step 3 (CKE high until tDLLK and tZQinit expire)"),
    // ---- state and protocol
    state => ("STATE", Core, "JESD79-4C §3.1 Fig 6; §4.22-§4.28 (command not legal in the bank/rank state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD79-4C §4.1 Table 35, §4.2 Table 36 (encoding not in the truth tables)"),
    cmd_rfu => ("CMD(RFU)", Core, "JESD79-4C §4.1 Table 35 (RFU row)"),
    nop_use => ("NOP(use)", Core, "JESD79-4C §4.1 Table 35 note 10 (NOP should be used in Gear Down mode and Max Power Saving mode exit), §4.2 Table 36 note 12 (SRX with NOP only for those 2 modes)"),
    x_cmd => ("X(command/address)", Core, "DD4; JESD79-4C §4.1 Table 35 note 4 (V = defined level)"),
    x_clock => ("X(clock)", Core, "DD4; JESD79-4C §2.7 Table 3 (CK_t/CK_c, RESET_n)"),
    x_data => ("X(write data)", Core, "DD4; JESD79-4C §4.25 (DQ/DM_n/DBI_n/DQS in a write burst)"),
    mr_reserved => ("MR(reserved)", Core, "JESD79-4C §3.5 Tables 13-34 (RFU bits, reserved codes, MR select)"),
    mr_cl => ("MR(CL)", Core, "JESD79-4C §10 Tables 144-150, §10.1 notes 1-5"),
    mr_cwl => ("MR(CWL)", Core, "JESD79-4C §10 Tables 144-150; §3.5 Table 21; §4.20.1"),
    mr_wr => ("MR(WR)", Core, "JESD79-4C §3.5 Table 13 (programmed WR >= WRmin); §4.20.1 (2 tCK preamble)"),
    mr_tccd_l => ("MR(tCCD_L)", Core, "JESD79-4C §3.5 Table 32 (MR6 tCCD_L >= AC table tCCD_L)"),
    mr_combination => ("MR(combination)", Core, "JESD79-4C §4.11 Table 59 (DM/DBI/TDQS), §4.9.4 (FGR needs TCR off), §4.20 (2 tCK preamble grades)"),
    // ---- clock
    tCK_abs => ("tCK(abs)", Core, "JESD79-4C §13.3.1; §13.4 Table 169/170 (tCK(abs) = tCK(avg) +- tJIT(per)_tot)"),
    tCH_abs => ("tCH(abs)", Core, "JESD79-4C §13.4 Table 169/170 (tCH(abs))"),
    tCL_abs => ("tCL(abs)", Core, "JESD79-4C §13.4 Table 169/170 (tCL(abs))"),
    // ---- command/address pin timing
    tIS => ("tIS", Core, "JESD79-4C §13.4 Table 169/170 (tIS(Vref): digital transitions are Vref crossings)"),
    tIH => ("tIH", Core, "JESD79-4C §13.4 Table 169/170 (tIH(Vref))"),
    tIPW => ("tIPW", Core, "JESD79-4C §13.4 Table 169/170 (tIPW)"),
    // ---- write data / strobe
    tDQSS => ("tDQSS", Core, "JESD79-4C §4.25.1 Fig 124 note 5; §13.4 Table 169/170 (tDQSS / tDQSS2)"),
    tDSS => ("tDSS", Core, "JESD79-4C §4.25.1 Fig 125; §13.4 Table 169/170 (tDSS)"),
    tDSH => ("tDSH", Core, "JESD79-4C §4.25.1 Fig 125; §13.4 Table 169/170 (tDSH)"),
    tDQSH => ("tDQSH", Core, "JESD79-4C §4.25.1; §13.4 Table 169/170 (tDQSH)"),
    tDQSL => ("tDQSL", Core, "JESD79-4C §4.25.1; §13.4 Table 169/170 (tDQSL)"),
    tWPRE => ("tWPRE", Core, "JESD79-4C §4.20.1 Fig 75, §4.25.3; §13.4 Table 169/170 (tWPRE / tWPRE2)"),
    tWPST => ("tWPST", Core, "JESD79-4C §4.21.2, §4.25.4; §13.4 Table 169/170 (tWPST)"),
    wr_strobe => ("WR(strobe)", Core, "JESD79-4C §4.25.7 (DQS edges of a write burst missing or extra)"),
    TdIVW => ("TdIVW", Core, "JESD79-4C §13.6 Table 171 and Figure 229 (DQ Rx mask: no DQ / DM_n transition inside TdIVW x VdIVW around DQS + tDQS2DQ; VrefDQ per §4.13 maps into the window as defined in crate::eye)"),
    TdIPW => ("TdIPW", Core, "JESD79-4C §13.6 Table 171 (DQ input pulse width at Vcent_DQ, 0.58 UI)"),
    dq_setup_hold => ("DQ(setup/hold)", Core, "JESD79-4C §13.6 Rx mask (TdiVW), §4.25.7 (DQ/DM changes at its DQS edge)"),
    // ---- feature-owned rules without a timing.toml parameter (modules crc, ca_parity, mpr, vrefdq, odt)
    crc_error => ("CRC(error)", Feature, "JESD79-4C §4.16.1 (polynomial), §4.16.6 (a write whose received CRC differs from the CRC of the received data)"),
    ca_parity_error => ("PARITY(error)", Feature, "JESD79-4C §4.17 (even parity over ACT_n, RAS_n/CAS_n/WE_n, A, BG, BA, C and PAR)"),
    mpr_usage => ("MPR(usage)", Feature, "JESD79-4C §4.10.3-§4.10.5 (MPR read/write/format restrictions)"),
    tVREFDQE => ("tVREFDQE", Feature, "JESD79-4C §4.13 Fig 31, Table 67 (enter VrefDQ training to the first valid command, 150 ns)"),
    tVREFDQX => ("tVREFDQX", Feature, "JESD79-4C §4.13 Fig 31, Table 67 (exit VrefDQ training to the first valid command, 150 ns)"),
    vref_time => ("Vref_time", Feature, "JESD79-4C §4.13 Fig 30, Table 68 (Vref_time 150 ns after each VrefDQ-setting MRS, also before leaving training mode)"),
    vref_seq => ("VrefDQ(sequence)", Feature, "JESD79-4C §4.13 (entry/value/exit MRS sequence, legal commands in training mode)"),
    odth => ("ODTH", Feature, "JESD79-4C §5.2.2 Table 109 (ODT high for at least ODTH4/ODTH8)"),
    odt_mrs => ("ODT(MRS)", Feature, "JESD79-4C §3.4.1 (ODT low DODTLoff+1 before an MRS changing RTT_NOM/DLL/AL/CL/CWL/parity/gear-down, until tMOD)"),
    odt_low => ("ODT(low)", Feature, "JESD79-4C §4.7.3 (write-leveling exit), §4.12 Fig 27, §4.27 (tXSDLL), §5.5 (power-down exit)"),
    odt_pd => ("ODT(power-down)", Feature, "JESD79-4C §5.5 (ODT driven from tDODToff+1 before CKE low until tCPDED after, buffer-disabled mode)"),
    // ---- feature-owned (limits resolved here; checks live in the feature modules)
    tPAR_UNKNOWN => ("tPAR_UNKNOWN", Feature, T13_4),
    tPAR_ALERT_ON => ("tPAR_ALERT_ON", Feature, T13_4),
    tPAR_ALERT_PW => ("tPAR_ALERT_PW", Feature, T13_4),
    tPAR_ALERT_RSP => ("tPAR_ALERT_RSP", Feature, T13_4),
    tCKESR_PAR => ("tCKESR_PAR", Feature, T13_4),
    tCKSRE_PAR => ("tCKSRE_PAR", Feature, T13_4),
    tCRC_ALERT => ("tCRC_ALERT", Feature, T13_4),
    tCRC_ALERT_PW => ("tCRC_ALERT_PW", Feature, T13_4),
    tWR_CRC_DM => ("tWR_CRC_DM", Feature, T13_4),
    tWTR_S_CRC_DM => ("tWTR_S_CRC_DM", Feature, T13_4),
    tWTR_L_CRC_DM => ("tWTR_L_CRC_DM", Feature, T13_4),
    tWLMRD => ("tWLMRD", Feature, T13_4),
    tWLDQSEN => ("tWLDQSEN", Feature, T13_4),
    tWLS => ("tWLS", Feature, T13_4),
    tWLH => ("tWLH", Feature, T13_4),
    tWLO => ("tWLO", Feature, T13_4),
    tWLOE => ("tWLOE", Feature, T13_4),
    tMPRR => ("tMPRR", Feature, T13_4),
    tWR_MPR => ("tWR_MPR", Feature, T13_4),
    tMRD_PDA => ("tMRD_PDA", Feature, T13_4),
    tMOD_PDA => ("tMOD_PDA", Feature, T13_4),
    tPDA_S => ("tPDA_S", Feature, T13_4),
    tPDA_H => ("tPDA_H", Feature, T13_4),
    tCAL => ("tCAL", Feature, T13_4),
    tMRD_tCAL => ("tMRD_tCAL", Feature, T13_4),
    tMOD_tCAL => ("tMOD_tCAL", Feature, T13_4),
    tMPED => ("tMPED", Feature, T13_4),
    tCKMPE => ("tCKMPE", Feature, T13_4),
    tCKMPX => ("tCKMPX", Feature, T13_4),
    tXMP => ("tXMP", Feature, T13_4),
    tXMPDLL => ("tXMPDLL", Feature, T13_4),
    tMPX_S => ("tMPX_S", Feature, T13_4),
    tXPR_GEAR => ("tXPR_GEAR", Feature, T13_4),
    tXS_GEAR => ("tXS_GEAR", Feature, T13_4),
    tSYNC_GEAR => ("tSYNC_GEAR", Feature, T13_4),
    tCMD_GEAR => ("tCMD_GEAR", Feature, T13_4),
    tGEAR_setup => ("tGEAR_setup", Feature, T13_4),
    tGEAR_hold => ("tGEAR_hold", Feature, T13_4),
    tAONAS => ("tAONAS", Feature, T13_4),
    tAOFAS => ("tAOFAS", Feature, T13_4),
    tADC => ("tADC", Feature, T13_4),
    tCK_DLL_OFF => ("tCK(DLL_OFF)", Feature, T13_4),
    tRPRE_training => ("tSDO", Feature, "JESD79-4C §4.20.3 Table 77"),
    // ---- device features beyond the timing tables (CAL, gear-down, MPSM, CT, PPR, DLL off, frequency change,
    // temperature, read preamble training); checked by `features::{cal, gear_down, mpsm, connectivity_test, ppr,
    // dll, freq_change, temperature, read_preamble_training}`
    tMPX_HH => ("tMPX_HH", Feature, "JESD79-4C §4.29.3 Fig 176; §4.29.5 Table 90 (tMPX_HH = tXP(min))"),
    tMPX_LH => ("tMPX_LH", Feature, "JESD79-4C §4.29.4 Fig 177; §4.29.5 Table 90 and note 1 (12 ns .. tXMP - 10 ns)"),
    mpsm_seq => ("MPSM(sequence)", Feature, "JESD79-4C §4.29.2 (CAL/gear-down/CA parity disabled before entry; only DES until tMPED), §4.29.4 (CK stable tCKMPX; MPSM exit needs CS_n low at CKE rising)"),
    tPGM => ("tPGM", Feature, "JESD79-4C §4.32.1 step 7, §4.32.5 Table 102 and Fig 185/186 (hPPR); §4.33 Table 103 (sPPR: WL + 4 tCK + tWR)"),
    tPGM_Exit => ("tPGM_Exit", Feature, "JESD79-4C §4.32.5 Table 102 (15 ns); §4.33.1 step 8 (sPPR: 20 ns)"),
    tPGMPST => ("tPGMPST", Feature, "JESD79-4C §4.32.5 Table 102 (50 us); §4.33.1 step 9 (sPPR: tMOD)"),
    ppr_seq => ("PPR(sequence)", Feature, "JESD79-4C §4.32 Table 100 (guard key), §4.32.1-§4.32.2 steps 1-10, §4.33.1 steps 1-10, Table 103"),
    tCT_Enable => ("tCT_Enable", Feature, "JESD79-4C §4.30.4 Table 94 (200 ns)"),
    tCT_Valid => ("tCT_Valid", Feature, "JESD79-4C §4.30.4 Table 94 (200 ns)"),
    tCT_IS => ("tCT_IS", Feature, "JESD79-4C §4.30.4 Table 94 and Fig 178 (>= 0 ns)"),
    ct_mode => ("CT(mode)", Feature, "JESD79-4C §4.30.1, §4.30.4 (TEN after initialization, reset required after CT, test pin levels)"),
    geardown_mr => ("GEARDOWN(MR)", Feature, "JESD79-4C §4.18 (MR settings for 1/4 rate, CAL and CA parity disabled around the MRS), Table 70 note 1 / Table 71 note 1 (not below DDR4-2666)"),
    dll_off => ("DLL(off)", Feature, "JESD79-4C §4.4.2 step 1, §4.4.3 steps 6-7, §4.5 (CA parity not allowed, CL = 10 / CWL = 9)"),
    freq_change => ("CK(frequency change)", Feature, "JESD79-4C §4.6 (only in self refresh, PL disabled, MR settings updated before leaving idle, grade frequency limits)"),
    temp_range => ("TEMP(range)", Feature, "JESD79-4C §4.8.1-§4.8.2 (TCR ranges), §4.27.1 Tables 86-87 (LP ASR ranges)"),
    rpt_mode => ("RPT(mode)", Feature, "JESD79-4C §4.20.3 (read preamble training only in MPR mode; no other command)"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule (core or feature-owned).
    Rule(Rule),
    /// A latency term (PL) used to compute RL/WL.
    Latency,
    /// A device output timing the model produces at its nominal value (tDQSCK = 0, tDQSQ = 0, ...): not a check.
    DeviceOutput,
    /// Clock-quality statistics (tCK(avg), jitter, tERR) bounding the controller's clock; only the per-edge absolute
    /// values (tCK(abs), tCH(abs), tCL(abs)) are checked.
    ClockStatistic,
    /// tREFI values feeding the refresh rules.
    RefreshInterval,
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{ClockStatistic, DeviceOutput, Latency, RefreshInterval};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tRFC1(min)" | "tRFC2(min)" | "tRFC4(min)" => rule(Rule::tRFC),
        "tREFI(base)" | "tREFI1" | "tREFI2" | "tREFI4" => Some(RefreshInterval),
        "tIS(base)" | "tIS(Vref)" => rule(Rule::tIS),
        "tIH(base)" | "tIH(Vref)" => rule(Rule::tIH),
        "tDQSS2" => rule(Rule::tDQSS),
        "tWPRE2" => rule(Rule::tWPRE),
        "tDAL(min)" => rule(Rule::tDAL),
        "tXS_ABORT(min)" => rule(Rule::tXS_ABORT),
        "tXS_FAST(min)" => rule(Rule::tXS_FAST),
        "PL" => Some(Latency),
        "tCK(avg)" | "tCH(avg)" | "tCL(avg)" | "tJIT(per)_tot" | "tJIT(per)_dj"
        | "tJIT(per,lck)" | "tJIT(cc)" | "tJIT(cc,lck)" | "tERR(nper)" => Some(ClockStatistic),
        n if n.starts_with("tERR(") => Some(ClockStatistic),
        "tDQS2DQ" | "tDQ2DQ" | "tDQSQ" | "tQH" | "tDVWd" | "tDVWp" | "tLZ(DQ)" | "tHZ(DQ)" | "tRPRE" | "tRPRE2"
        | "tRPST" | "tQSH" | "tQSL" | "tLZ(DQS)" | "tHZ(DQS)" => Some(DeviceOutput),
        n if n.starts_with("tDQSCK") => Some(DeviceOutput),
        n => Rule::by_name(n).map(ParamUse::Rule),
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (ps).
    pub t_ps: u64,
    /// CK rising-edge index of the offending event.
    pub cycle: u64,
    /// The offending command (Table 35 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank (bank group, bank), if the rule is bank-scoped.
    pub bank: Option<(u32, u32)>,
    pub detail: String,
    /// JESD79-4C citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DDR4 {} violated at {} ps (cycle {})",
            self.rule.name(),
            self.t_ps,
            self.cycle
        )?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some((g, b)) = self.bank {
            write!(f, " to BG{g} BA{b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
