// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD209-4E citation. The `timing.toml` rows
//! map to rules through [`for_param`]; `tests/api.rs` pins that every row is used and every rule is reachable.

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
            /// JESD209-4E citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- protocol, state, four-state
    cmd_seq => ("CMD(sequence)", "JESD209-4E §4.46.1 Table 175 notes 9-12 (ACT-1/ACT-2, MRW-1/MRW-2 and the CAS-2 commands follow each other directly; CS LOW in the 2nd cycle)"),
    cmd_rfu => ("CMD(RFU)", "JESD209-4E §4.46.1 Table 175 (RFU rows)"),
    cmd_illegal => ("CMD(illegal)", "JESD209-4E §4.46.1 Table 175 notes 5, 8 (MWR CA5, write C[3:2], MPC operand codes), §4.35 Table 156"),
    state => ("STATE", "JESD209-4E §3.2 Figures 6-7 (command not legal in the channel / bank state)"),
    x_cmd => ("X(command/address)", "JESD209-4E §4.46.1 Table 175 note 2 (V = a defined level); CS, CKE and CA of an executed command must be known"),
    x_clock => ("X(clock)", "JESD209-4E §2.6 Table 1 (CK_t/CK_c, RESET_n are driven)"),
    x_data => ("X(write data)", "JESD209-4E §4.10 (DQ/DMI/DQS of a write burst must be known)"),
    mr_reserved => ("MR(reserved)", "JESD209-4E §3.4.1 Tables 14-87 (reserved codes, RFU values)"),
    mr_freq => ("MR(frequency)", "JESD209-4E §4.12 Tables 100/101 note 1 (RL, WL, nWR, nRTP only inside their frequency band)"),
    mr_dm => ("MR(DM)", "JESD209-4E §3.4.1 Table 43 note 6 (MR13 OP5 = 1: masked write is illegal)"),
    // ---- bank timing
    tRCD => ("tRCD", "JESD209-4E §4.3 Table 88 (p.76)"),
    tRPpb => ("tRPpb", "JESD209-4E §4.3 Table 88 (p.76)"),
    tRPab => ("tRPab", "JESD209-4E §4.2, §4.3 Table 88 (p.76)"),
    tRAS => ("tRAS", "JESD209-4E §4.3 Table 88 (p.76)"),
    tRAS_max => ("tRAS(max)", "JESD209-4E §4.3 Table 88 note 4 (min(9 x tREFI x refresh rate, 70.2 us))"),
    tRC => ("tRC", "JESD209-4E §4.3 Table 88 (p.76) (tRAS + tRPab / tRPpb)"),
    tRRD => ("tRRD", "JESD209-4E §4.3 Table 88 (p.76)"),
    tFAW => ("tFAW", "JESD209-4E §4.2 Figure 11, Table 88 (no more than 4 ACT or REFpb in a rolling tFAW window)"),
    tPPD => ("tPPD", "JESD209-4E §4.3 Table 88 note 1 (PRE to PRE, not auto-precharge)"),
    tCCD => ("tCCD", "JESD209-4E §4.3 Table 88 note 3, Tables 105-108 (BL/2 clocks between column commands)"),
    tCCDMW => ("tCCDMW", "JESD209-4E §4.15 Tables 105-108 (masked write to the same bank: 32 tCK)"),
    tRTP => ("tRTP", "JESD209-4E §4.17.1 Table 112 (READ to PRECHARGE, BL32 + 8 tCK)"),
    tWR => ("tWR", "JESD209-4E §4.17.2 Table 105 (WL + 1 + BL/2 + RU(tWR/tCK) from WRITE to PRECHARGE)"),
    tWTR => ("tWTR", "JESD209-4E §4.10 Figure 28, Table 105 (WL + 1 + BL/2 + RU(tWTR/tCK) from WRITE to READ)"),
    tRTW => ("tRTW", "JESD209-4E §4.6 Figure 15, Table 112 (RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) - WL + tWPRE from READ to WRITE)"),
    ap_precharge => ("AP(precharge)", "JESD209-4E §4.17.5-4.17.6, Table 112 (READ w/AP: nRTP + tRPpb; WRITE w/AP: WL + 1 + BL/2 + nWR + tRPpb before the next ACT)"),
    // ---- refresh
    tRFCab => ("tRFCab", "JESD209-4E §4.19 Table 115, Table 118 (p.153)"),
    tRFCpb => ("tRFCpb", "JESD209-4E §4.19 Table 115, Table 118 (p.153)"),
    tpbR2pbR => ("tpbR2pbR", "JESD209-4E §4.19 Table 115, Table 118 (p.153)"),
    tRFMab => ("tRFMab", "JESD209-4E §4.47.1 Table 176 (p.270) (cycle time of an RFMab; the REF separations apply to the other commands, §4.47.1 p.271)"),
    tRFMpb => ("tRFMpb", "JESD209-4E §4.47.1 Table 176 (p.270) (cycle time of an RFMpb to its bank)"),
    refpb_order => ("REFpb(order)", "JESD209-4E §4.19 (a REFpb to the same bank is illegal until all eight banks were refreshed)"),
    tREFI_postpone => ("tREFI(postpone)", "JESD209-4E §4.19.2 Tables 116/117 (at most 8 refresh commands postponed: 9 x tREFI between two REFab)"),
    tREFI_burst => ("tREFI(burst)", "JESD209-4E §4.19.2 Tables 116/117 (at most 16 REFab within max(2 x tREFI x refresh rate, 16 x tRFC))"),
    srx_ref => ("SRX(extra REF)", "JESD209-4E §4.20.1 (at least one REFRESH (8 per bank or 1 all bank) after SRX before the next SRE)"),
    rfm_raa => ("RFM(RAAMMT)", "JESD209-4E §4.47.1 Tables 71, 83, 176 (no ACT to a bank whose RAA counter reached RAAMMT)"),
    // ---- mode registers, set points
    tMRD => ("tMRD", "JESD209-4E §4.24 Table 123 (p.164)"),
    tMRW => ("tMRW", "JESD209-4E §4.24 Table 123 (p.164)"),
    tMRR => ("tMRR", "JESD209-4E §4.23 Table 123 (p.164), Table 125"),
    tMRRI => ("tMRRI", "JESD209-4E §4.23.2 Table 123 (p.164) (tXP + tRCD + 3 nCK before an MRR after power-down exit)"),
    tFC => ("tFC", "JESD209-4E §4.29.1 Tables 141-143 (p.209) (no command until the set point switch settled)"),
    tCKFSPE => ("tCKFSPE", "JESD209-4E §4.29.1 Table 141 (p.209)"),
    tCKFSPX => ("tCKFSPX", "JESD209-4E §4.29.1 Table 141 (p.209)"),
    tVRCG => ("tVRCG", "JESD209-4E §4.25 Table 127 (p.169)"),
    // ---- self refresh, power down
    tSR => ("tSR", "JESD209-4E §4.20.4 Table 121 (p.158)"),
    tXSR => ("tXSR", "JESD209-4E §4.20.4 Table 121 (p.158) (max(tRFCab + 7.5 ns, 2 nCK))"),
    tXSR_abort => ("tXSR_abort", "JESD209-4E §4.21, Table 118 note 2 (tRFCpb + 17.5 ns)"),
    tESCKE => ("tESCKE", "JESD209-4E §4.20.4 Table 121 (p.158)"),
    tCKE => ("tCKE", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCMDCKE => ("tCMDCKE", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCKELCK => ("tCKELCK", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCKELCS => ("tCKELCS", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCSCKE => ("tCSCKE", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCKCKEH => ("tCKCKEH", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCSCKEH => ("tCSCKEH", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tCKEHCS => ("tCKEHCS", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tXP => ("tXP", "JESD209-4E §4.44.1 Table 174 (p.265), Table 88"),
    tMRWCKEL => ("tMRWCKEL", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    tZQCKE => ("tZQCKE", "JESD209-4E §4.44.1 Table 174 (p.265)"),
    pd_illegal => ("PD(illegal)", "JESD209-4E §4.44.1 (CKE must not go LOW during a VREF, CBT, VRCG MRW or the DQS oscillator)"),
    // ---- initialization and reset
    tINIT1 => ("tINIT1", "JESD209-4E §3.3.1 step 3, Table 9 (p.41)"),
    tINIT2 => ("tINIT2", "JESD209-4E §3.3.1 step 3, Table 9 (p.41)"),
    tINIT3 => ("tINIT3", "JESD209-4E §3.3.1 step 4, Table 9 (p.41)"),
    tINIT4 => ("tINIT4", "JESD209-4E §3.3.1 step 4, Table 9 (p.41)"),
    tINIT5 => ("tINIT5", "JESD209-4E §3.3.1 step 5, Table 9 (p.41)"),
    tPW_RESET => ("tPW_RESET", "JESD209-4E §3.3.2, Table 10 (p.42)"),
    // ---- ZQ
    tZQCAL => ("tZQCAL", "JESD209-4E §4.38, Table 159 (p.244) (ZQCal Latch before tZQCAL latches the previous result)"),
    tZQLAT => ("tZQLAT", "JESD209-4E §4.38, Table 159 (p.244)"),
    tZQRESET => ("tZQRESET", "JESD209-4E §4.38.1, Table 159 (p.244)"),
    zq_pucal => ("ZQ(PU-CAL)", "JESD209-4E §3.4.1 Table 23 note 4 (PU-CAL equal on both channels before ZQCal Start); §4.38.2 (ZQ calibrations of the channels must not overlap)"),
    // ---- training
    tCAENT => ("tCAENT", "JESD209-4E §4.28.1 Table 132 (p.188)"),
    tCKPRECS => ("tCKPRECS", "JESD209-4E §4.28.1 Table 132 (p.188) (2 tCK + tXP)"),
    tCKPSTCS => ("tCKPSTCS", "JESD209-4E §4.28.1 Table 132 (p.188)"),
    tCS_VREF => ("tCS_VREF", "JESD209-4E §4.28.1 Table 132 (p.188)"),
    tXCBT => ("tXCBT", "JESD209-4E §4.28.1 Table 132 (p.188) (tXCBT_Short/Middle/Long)"),
    tDQSCKE => ("tDQSCKE", "JESD209-4E §4.28.1 Table 132 (p.188)"),
    tDTRAIN => ("tDStrain/tDHtrain", "JESD209-4E §4.28.1 Table 132 (p.188) (DQ setup/hold to DQS in VREF training)"),
    cbt_mode => ("CBT(mode)", "JESD209-4E §4.28.1 Table 132 (VREF(CA) settling tVREFCA_SHORT/LONG before CS high and before the MRW that leaves training; CKE HIGH before clearing MR13 OP0)"),
    tCACD => ("tCACD", "JESD209-4E §4.28.2.2.5 Table 138 (p.206) (CBT mode 2: CA training command to CA training command)"),
    tDQSICYC => ("tDQSICYC", "JESD209-4E §4.28.2.2 step 4 and note 1 of Figure 114, Table 138 (p.205) (DQS input period 5-100 ns; at least two consecutive pulses per VREF(CA) update)"),
    tHZ2VREF => ("tHZ2VREF", "JESD209-4E §4.28.2.2.5 Table 138 (p.205) (CBT mode 2: Hi-Z to VREF(CA) data)"),
    tCBTRTW => ("tCBTRTW", "JESD209-4E §4.28.2.2.5 Table 138 (p.205), Figure 116 note 3 (CBT mode 2: read to write delay; CKE stays LOW until it is satisfied)"),
    tWLDQSEN => ("tWLDQSEN", "JESD209-4E §4.30.1 Table 144 (p.214)"),
    tWLMRD => ("tWLMRD", "JESD209-4E §4.30.1 Table 144 (p.214)"),
    tWLS => ("tWLS", "JESD209-4E §4.30.3 Table 145 (p.215)"),
    tWLH => ("tWLH", "JESD209-4E §4.30.3 Table 145 (p.215)"),
    wl_mode => ("WL(mode)", "JESD209-4E §4.30.1 Table 21 note 2 (only a write leveling exit MRW is allowed in write leveling mode)"),
    tRTRRD => ("tRTRRD", "JESD209-4E §4.35 Table 157 note 3 (p.241)"),
    tWRWTR => ("tWRWTR", "JESD209-4E §4.35 Table 157 note 1 (p.241)"),
    tMPCWR => ("tMPCWR", "JESD209-4E §4.35 Table 151 (p.229)"),
    fifo_usage => ("FIFO(usage)", "JESD209-4E §4.32, Table 157 (no READ/WRITE between MPC WR FIFO and MPC RD FIFO; FIFO commands are BL16)"),
    tOSCO => ("tOSCO", "JESD209-4E §4.33.2 Table 153 (p.234)"),
    dqsosc_usage => ("DQSOSC(usage)", "JESD209-4E §4.33, Table 68-69 note 2 (Stop DQS Osc with MR23 != 0 is illegal; a run is started before it is stopped)"),
    rpt_mode => ("RPT(mode)", "JESD209-4E §4.34 (read preamble training: only RD DQ calibration commands)"),
    // ---- write data and strobe, clock
    tDQSS => ("tDQSS", "JESD209-4E §4.10, §4.11 Table 99 (p.96)"),
    tDQSH => ("tDQSH", "JESD209-4E §4.11 Table 99 (p.96)"),
    tDQSL => ("tDQSL", "JESD209-4E §4.11 Table 99 (p.96)"),
    tDSS => ("tDSS", "JESD209-4E §4.11 Table 99 (p.96)"),
    tDSH => ("tDSH", "JESD209-4E §4.11 Table 99 (p.96)"),
    tWPRE => ("tWPRE", "JESD209-4E §4.9, §4.11 Table 99 (p.96)"),
    tWPST => ("tWPST", "JESD209-4E §4.9, §4.11 Table 99 (p.96)"),
    dqs_diff => ("DQS(differential)", "JESD209-4E §2.6 Table 1 (DQS_t and DQS_c are a differential strobe pair), §4.11 Table 99 (the strobe timings are measured at the crossing of DQS_t and DQS_c): DQS_c is the complement of DQS_t at every write strobe edge"),
    wr_strobe => ("WR(strobe)", "JESD209-4E §4.10 (DQS edges of a write burst missing or extra)"),
    TdIVW => ("TdIVW", "JESD209-4E §10.6 Table 222 (p.329) (DQ transition inside the Rx mask around its DQS latching edge)"),
    tCK_abs => ("tCK(abs)", "JESD209-4E §10.1.2, §10.2 Table 218 (p.317) (tCK(avg)min - tJIT(per))"),
    tCH_abs => ("tCH(abs)", "JESD209-4E §10.1.4, §10.2 Table 218 (p.317)"),
    tCL_abs => ("tCL(abs)", "JESD209-4E §10.1.4, §10.2 Table 218 (p.317)"),
}

/// A `timing.toml` row name -> the rule that checks it (None: a device output / statistic the model produces, not a check).
pub fn for_param(name: &str) -> Option<Rule> {
    Some(match name {
        "tSR" => Rule::tSR,
        "tXSR_base" => Rule::tXSR,
        "tXSR_abort_add" => Rule::tXSR_abort,
        "tXP" => Rule::tXP,
        "tCCD" => Rule::tCCD,
        "tRTP" => Rule::tRTP,
        "tRCD" => Rule::tRCD,
        "tRPpb" => Rule::tRPpb,
        "tRPab" => Rule::tRPab,
        "tRAS" => Rule::tRAS,
        "tRAS(max)" => Rule::tRAS_max,
        "tWR" => Rule::tWR,
        "tWTR" => Rule::tWTR,
        "tRRD" => Rule::tRRD,
        "tPPD" => Rule::tPPD,
        "tFAW" => Rule::tFAW,
        "tCCDMW" => Rule::tCCDMW,
        "tRFCab" => Rule::tRFCab,
        "tRFCpb" => Rule::tRFCpb,
        "tpbR2pbR" => Rule::tpbR2pbR,
        "tREFI" | "tREFW" | "tREFIpb" => Rule::tREFI_postpone,
        "tRFMab" => Rule::tRFMab,
        "tRFMpb" => Rule::tRFMpb,
        "tESCKE" => Rule::tESCKE,
        "tMRR" => Rule::tMRR,
        "tMRW" => Rule::tMRW,
        "tMRD" => Rule::tMRD,
        "tMRRI_add" => Rule::tMRRI,
        "tVRCG_ENABLE" | "tVRCG_DISABLE" => Rule::tVRCG,
        "tCKELCK" => Rule::tCKELCK,
        "tDStrain" | "tDHtrain" => Rule::tDTRAIN,
        "tVREFCA_LONG" | "tVREFCA_SHORT" | "tVREFCA2_LONG" | "tVREFCA2_MIDDLE" | "tVREFCA2_SHORT" => Rule::cbt_mode,
        "tCACD_m2" => Rule::tCACD,
        "tDQSICYC_min" | "tDQSICYC_max" => Rule::tDQSICYC,
        "tHZ2VREF" => Rule::tHZ2VREF,
        "tCBTRTW" => Rule::tCBTRTW,
        "tDQSCKE" => Rule::tDQSCKE,
        "tCAENT" => Rule::tCAENT,
        "tCKPRECS_add" => Rule::tCKPRECS,
        "tCKPSTCS" => Rule::tCKPSTCS,
        "tCS_VREF" => Rule::tCS_VREF,
        "tCKCKEH" => Rule::tCKCKEH,
        "tXCBT_Short" | "tXCBT_Middle" | "tXCBT_Long" => Rule::tXCBT,
        "tFC_Short" | "tFC_Middle" | "tFC_Long" => Rule::tFC,
        "tCKFSPE" => Rule::tCKFSPE,
        "tCKFSPX" => Rule::tCKFSPX,
        "tWLDQSEN" => Rule::tWLDQSEN,
                "tWLMRD" => Rule::tWLMRD,
        "tWLH" => Rule::tWLH,
        "tWLS" => Rule::tWLS,
        "tMPCWR_add" => Rule::tMPCWR,
        "tOSCO" => Rule::tOSCO,
        "tWRWTR_add" => Rule::tWRWTR,
        "tRTRRD_add" => Rule::tRTRRD,
        "tZQCAL" => Rule::tZQCAL,
        "tZQLAT" => Rule::tZQLAT,
        "tZQRESET" => Rule::tZQRESET,
        "tCKE" => Rule::tCKE,
        "tCMDCKE" => Rule::tCMDCKE,
        "tCSCKE" => Rule::tCSCKE,
        "tCKELCS" => Rule::tCKELCS,
        "tCSCKEH" => Rule::tCSCKEH,
        "tCKEHCS" => Rule::tCKEHCS,
        "tMRWCKEL" => Rule::tMRWCKEL,
        "tZQCKE" => Rule::tZQCKE,
        "tINIT1" => Rule::tINIT1,
        "tINIT2" => Rule::tINIT2,
        "tINIT3" => Rule::tINIT3,
        "tINIT4" => Rule::tINIT4,
        "tINIT5" => Rule::tINIT5,
        "tPW_RESET" => Rule::tPW_RESET,
        "tDQSS" => Rule::tDQSS,
        "tDQSH" => Rule::tDQSH,
        "tDQSL" => Rule::tDQSL,
        "tDSS" => Rule::tDSS,
        "tDSH" => Rule::tDSH,
        "tWPRE" => Rule::tWPRE,
        "tWPST" | "tWPSTE" => Rule::tWPST,
        "tCK(avg)" | "tJIT(per)" | "tJIT(cc)" => Rule::tCK_abs,
        "tCH(abs)" => Rule::tCH_abs,
        "tCL(abs)" => Rule::tCL_abs,
        "TdIVW_total" => Rule::TdIVW,
        // Not checks: device outputs and statistics (tADR, tMRZ, tSDO, tWLO, tCKEHDQS, tODTon/off, tRPRE...), power-supply / boot
        // parameters outside the pin model (tINIT0, tCKb), controller-side detail the model does not observe (tWLWPRE, tCKPRDQS,
        // tCKPSTDQS, tCKELODTon/off) and post package repair (tPGM*, tCKPGM: not modelled, docs/ref/lpddr4/README.md gaps).
        "TdIPW" | "tDQS2DQ" | "tDQ2DQ" | "tADR" | "tMRZ" | "tSDO" | "tWLO" | "tCKEHDQS" | "tCKELODTon" | "tCKELODToff" | "tODTon" | "tODToff" | "tAD2DQ7" | "tADSPW" | "tDQ7SH" | "tADVW" | "tODToffCBT" | "tODTonCBT" | "tCKELODTon_m2" | "tCKELODToff_m2" | "tCKEHODToff" | "tINIT0" | "tCKb"
        | "tWLWPRE" | "tCKPRDQS" | "tCKPSTDQS" | "tPGM" | "tPGM_Exit" | "tPGMPST" | "tCKPGM" | "tCH(avg)" | "tCL(avg)" | "tRPRE" | "tRPST" | "tRPSTE" | "tDQSQ" | "tDQSCK" | "tDQSCK_rank2rank" | "tRCD_derate"
        | "tRC_derate" | "tRAS_derate" | "tRP_derate" | "tRRD_derate" => return None,
        _ => return None,
    })
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (ps).
    pub t_ps: u64,
    /// Channel (0 = A, 1 = B).
    pub ch: usize,
    /// The offending command (Table 175 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank scoped.
    pub bank: Option<u32>,
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LPDDR4 {} violated at {} ps (ch{})", self.rule.name(), self.t_ps, self.ch)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to bank {b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.rule.src())
    }
}
