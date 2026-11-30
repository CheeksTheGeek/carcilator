// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (SD7): every check the model performs is a named [`Rule`] with its JESD330-4 source, and every
//! `timing.toml` parameter is classified ([`classify_param`]) as a rule, a latency term, a device-output guarantee, an
//! eye-covered input offset, a refresh interval, a clock statistic or an item that cannot be checked in simulation
//! (with the reason).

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
            /// JESD330-4 citation (or "defined here: ..." with the reason).
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

const T89: &str = "JESD330-4 §10 Table 89 (p.190)";
const T90: &str = "JESD330-4 §10 Table 90 (p.191-195)";

rules! {
    // ---- WCK clock and input eye (the physical interface)
    tWCK => ("tWCK", "JESD330-4 §10 Table 89 (p.190), note 4 (every period is checked, defined here)"),
    tWCKH => ("tWCKH", "JESD330-4 §10 Table 89 (p.190), note 42 (every pulse is checked, defined here)"),
    tWCKL => ("tWCKL", "JESD330-4 §10 Table 89 (p.190), note 42 (every pulse is checked, defined here)"),
    EW_CA => ("EW(CA)", "JESD330-4 §8 Table 77 (p.167) EW >= 0.65 UI; sampling instant defined here (features.md M5)"),
    EW_DQ => ("EW(DQ)", "JESD330-4 §8 Table 77 (p.167) EW >= 0.65 UI; sampling instant defined here (features.md M5)"),
    X_clock => ("X(clock)", "JESD330-4 §4.1 (WCK static or toggling), Table 89; four-state SD5"),
    X_ca => ("X(CA)", "JESD330-4 §6.3.1 Tables 37-38 note 1 (V = valid level); four-state SD5"),
    X_data => ("X(write data)", "JESD330-4 §6.3.3.3 (write burst lanes valid); four-state SD5"),
    FEC_UE => ("FEC(UE)", "JESD330-4 §6.4 (p.118) Table 51: uncorrectable CA codeword (frame dropped, defined here)"),
    bus_contention => ("BUS(contention)", "JESD330-4 §11.1 Table 91 (p.196): the 18 lanes of a channel are shared by both PCs; a write burst overlapping a read burst (+turnaround) drives the lanes from both sides"),
    // ---- bank / command sequencing
    tRCDRD => ("tRCDRD", "JESD330-4 §10 Table 90 (p.191); §6.3.2.2"),
    tRCDWR => ("tRCDWR", "JESD330-4 §10 Table 90 (p.191); §6.3.2.2"),
    tRP => ("tRP", "JESD330-4 §10 Table 90 (p.191); §6.3.2.3; Table 81"),
    tRAS => ("tRAS", "JESD330-4 §10 Table 90 (p.191); §6.3.2.4 rounding; Table 81"),
    tRAS_max => ("tRAS(max)", "JESD330-4 §10 Table 90 (p.191): 9 x tREFI"),
    tRC => ("tRC", "JESD330-4 §10 Table 90 (p.191); §6.3.2.2 Fig 22; Table 81"),
    tRRDS => ("tRRDS", "JESD330-4 §10 Table 90 (p.191); §3.2.1 Table 6; §6.3.2.2"),
    tRRDL => ("tRRDL", "JESD330-4 §10 Table 90 (p.191); §3.2.1 Table 6; §6.3.2.2"),
    tFAW => ("tFAW", "JESD330-4 §10 Table 90 (p.191), note 10; §6.3.2.2.1 Fig 23"),
    tPPD => ("tPPD", "JESD330-4 §10 Table 90 (p.191); §6.3.2.3 Table 40"),
    tCCDS => ("tCCDS", "JESD330-4 §10 Table 90 (p.191); §3.2.1 Table 6"),
    tCCDL => ("tCCDL", "JESD330-4 §10 Table 90 (p.191); §3.2.1 Table 6"),
    tCCDR => ("tCCDR", "JESD330-4 §10 Table 90 (p.191), note 17; §3.2.1 Table 6 note 2"),
    tWTRS => ("tWTRS", "JESD330-4 §6.3.2.3.1 Table 40 (p.67): WL + 2 + tWTR; §10 Table 90"),
    tWTRL => ("tWTRL", "JESD330-4 §6.3.2.3.1 Table 40 (p.67): WL + 2 + tWTR; §10 Table 90"),
    tRTW => ("tRTW", "JESD330-4 §10 Table 90 (p.191) note 18: (RL + BL/4 - WL + DW_L + DR_L + 0.5) x tCK; Table 40"),
    tRTP => ("tRTP", "JESD330-4 §6.3.2.3.1 Table 40 (p.67); §10 Table 90 note 11; MR5"),
    tWR => ("tWR", "JESD330-4 §6.3.2.3.1 Table 40 (p.67): WL + 2 + RU(tWR/tCK); MR3"),
    tDAL => ("tDAL", "JESD330-4 §6.3.2.3.1 Table 40 (p.67): ACT after WRA = WL + 2 + WR + RU(tRP/tCK); RDA = RTP + RU(tRP/tCK)"),
    // ---- mode register set
    tMRD => ("tMRD", "JESD330-4 §6.3.3.4 (p.105); §10 Table 90 (p.194)"),
    tMOD => ("tMOD", "JESD330-4 §6.3.3.4 (p.105); §10 Table 90 (p.194)"),
    tRDMRS => ("tRDMRS", "JESD330-4 §6.3.3.4 (p.105); §10 Table 90 (p.194)"),
    tWRMRS => ("tWRMRS", "JESD330-4 §6.3.3.4 (p.105); §10 Table 90 (p.194)"),
    mr_reserved => ("MR(reserved)", "JESD330-4 §5.1 Tables 9-30 (RFU bits, reserved codes, HBM4-only bits: §2, §6.1.7, §6.2, §6.4; errata E1-E2)"),
    mr_wl => ("MR(WL)", "JESD330-4 §5.1 Table 11 (p.24): WL 4..19 nCK; Fig 11 AW_L/DW_L"),
    mr_rl => ("MR(RL)", "JESD330-4 §5.1 Table 12 (p.25): RL 17..90 nCK"),
    mr_wr => ("MR(WR)", "JESD330-4 §5.1 Table 13 (p.25) note 2: WR >= RU(tWR/tCK)"),
    mr_ras => ("MR(RAS)", "JESD330-4 §5.1 Table 14 (p.25) note 2: RAS >= RU(tRAS/tCK)"),
    mr_rtp => ("MR(RTP)", "JESD330-4 §5.1 Table 15 (p.26) note 2: RTP >= RU(tRTP/tCK)"),
    // ---- refresh
    tRFCab => ("tRFCab", "JESD330-4 §6.3.2.5.1 (p.69-70); §10 Table 90 (p.192); Table 42"),
    tRFCpb => ("tRFCpb", "JESD330-4 §6.3.2.5.2 (p.71-73); §10 Table 90 (p.193); Table 42"),
    tRREFD => ("tRREFD", "JESD330-4 §6.3.2.5.2 (p.71-73); §10 Table 90 (p.193); Table 42"),
    tREFI_postpone => ("tREFI(postpone)", "JESD330-4 §6.3.2.5.1 Fig 27-28 (p.70); §10 Table 90 note 23: at most 8 REFab postponed, 9 x tREFI"),
    refpb_order => ("REFpb(order)", "JESD330-4 §6.3.2.5.2 (p.72): it is illegal to send another REFpb to a bank unless all banks of the SID have been refreshed"),
    raa_max => ("RAA(max)", "JESD330-4 §6.3.2.5.3 (p.76-77): no ACTIVATE to a bank whose RAA count has reached RAAMMT"),
    tDRFM2PRE => ("tDRFM2PRE", "JESD330-4 §6.3.2.5.5 Fig 35, Table 45 (p.81-82); §10 Table 90 (min TBD, defined here)"),
    tDRFM => ("tDRFM", "JESD330-4 §6.3.2.5.5.1 Table 46 (p.83): DRFMpb duration 2 x tRRF x BRC (a DRFM refresh is an RFMpb: tRFCpb applies; defined here as the longer)"),
    drfm_act => ("DRFM(ACT)", "JESD330-4 §6.3.2.5.5 (p.80-82): an ACTIVATE with DRFM = 1 to an open bank must target the open row"),
    // ---- power
    tCPDED => ("tCPDED", "JESD330-4 §6.3.4.1 (p.107-109), §6.3.4.2 (p.113); §10 Table 90 (p.191)"),
    tPD => ("tPD", "JESD330-4 §6.3.4.1; §10 Table 90 (p.191): minimum power-down duration"),
    tPD_max => ("tPD(max)", "JESD330-4 §10 Table 90 (p.191): 9 x tREFI"),
    tXP => ("tXP", "JESD330-4 §6.3.4.1 (p.109); §10 Table 90 (p.191)"),
    tACTPDE => ("tACTPDE", T90),
    tPRPDER => ("tPRPDER", T90),
    tPRPDEF => ("tPRPDEF", T90),
    tREFPDE => ("tREFPDE", T90),
    tREFPBPDE => ("tREFPBPDE", T90),
    tMRSPDE => ("tMRSPDE", T90),
    tRDPDE => ("tRDPDE", "JESD330-4 §6.3.4.1 Fig 56 (p.110); §10 Table 90 (p.192)"),
    tWRPDE => ("tWRPDE", "JESD330-4 §6.3.4.1 Fig 57 (p.111); §10 Table 90 (p.192)"),
    tWRAPDE => ("tWRAPDE", "JESD330-4 §6.3.4.1 Fig 57 (p.111); §10 Table 90 (p.192)"),
    tCKSR => ("tCKSR", "JESD330-4 §6.3.4.2 (p.113); §10 Table 90 (p.192)"),
    tRDSRE => ("tRDSRE", "JESD330-4 §6.3.4.2 Fig 63 (p.115); §10 Table 90 (p.192)"),
    tWRSRE => ("tWRSRE", "JESD330-4 §6.3.4.2 Fig 63; §10 Table 90 (p.192)"),
    tWRASRE => ("tWRASRE", "JESD330-4 §6.3.4.2 Fig 63; §10 Table 90 (p.192)"),
    tXS => ("tXS", "JESD330-4 §6.3.4.2 (p.114); §10 Table 90 (p.192)"),
    tXSMRS => ("tXSMRS", "JESD330-4 §6.3.4.2 Fig 63; §10 Table 90 (p.192)"),
    tXSMRSF => ("tXSMRSF", "JESD330-4 §6.3.4.2 Fig 63, §6.5; §10 Table 90 (p.192)"),
    tCKSRX => ("tCKSRX", "JESD330-4 §6.3.4.2 (p.113-114); §10 Table 90 (p.192): WCK stable (CK = WCK/8) before SELF REFRESH exit"),
    pd_content => ("PD(content)", "JESD330-4 §6.3.4.1 Fig 55 note 1, §6.3.4.2 Fig 63 note 1: only PDE/CNOP during tCPDED, only RNOP/CNOP during tXP/tXS; 2nd/3rd PDE are RNOP"),
    // ---- state and protocol
    state => ("STATE", "JESD330-4 §3.3 Fig 3; §6.3.2-§6.3.4 (command not legal in the bank / channel state)"),
    cmd_rfu => ("CMD(RFU)", "JESD330-4 §6.3.1 Table 37 note 4, Table 38 note 4 (all other encodings reserved)"),
    cmd_illegal => ("CMD(illegal)", "JESD330-4 §6.3.1 Tables 37-39 (pairing of PRE on the falling edge, ACT continuation edges, MRS needs RNOP)"),
    // ---- initialization and reset
    tINIT1 => ("tINIT1", "JESD330-4 §4.1 Table 7 (p.14): RESET_n LOW at power-up"),
    tINIT2 => ("tINIT2", "JESD330-4 §4.1 Table 7 (p.14): WCK static before RESET_n HIGH"),
    tINIT3 => ("tINIT3", "JESD330-4 §4.1 Table 7 (p.14): WRST_n LOW / precharged power-down after RESET_n HIGH"),
    tINIT4 => ("tINIT4", "JESD330-4 §4.1 Table 7 (p.14): CK stable before R[3:0] HIGH (counted in valid PDE frames)"),
    tINIT5 => ("tINIT5", "JESD330-4 §4.1 Table 7 (p.14): idle time before the first MRS"),
    tINIT7 => ("tINIT7", "JESD330-4 §4.1 Table 7 (p.14): R[3:0] = PDE and C[2:0] = CNOP from the first decoded frame"),
    tINIT10 => ("tINIT10", "JESD330-4 §4.1 Table 7 (p.14): WCK toggling before CA frames"),
    tPW_RESET => ("tPW_RESET", "JESD330-4 §4.1 Table 7 (p.14), §4.2: RESET_n LOW time with stable power"),
    init_incomplete => ("INIT(incomplete)", "JESD330-4 §5.1: latency and recovery registers are programmed before ACT/RD/WR (no defaults)"),
    // ---- IEEE 1500
    tCKTP => ("tCKTP", "JESD330-4 §13.7 Table 130 (p.261)"),
    tCKTPH => ("tCKTPH", "JESD330-4 §13.7 Table 130 (p.261)"),
    tCKTPL => ("tCKTPL", "JESD330-4 §13.7 Table 130 (p.261)"),
    tWRSTL => ("tWRSTL", "JESD330-4 §13.7 Table 130 (p.261)"),
    tWINIT1 => ("tWINIT1", "JESD330-4 §13.7 Table 130 (p.261)"),
    tRES => ("tRES", "JESD330-4 §13.7 Table 130 (p.261), note 8: HBM_RESET active >= tPW_RESET"),
    tMRSS => ("tMRSS", "JESD330-4 §13.5.13 (p.237), Table 130: MODE_REGISTER_DUMP_SET capture >= tMOD after MRS"),
    ieee1500_seq => ("1500(sequence)", "JESD330-4 §13.2.3 Fig 99 (p.210): SelectWIR/CaptureWR/ShiftWR/UpdateWR must not change coincident; §13.5.16 CHANNEL_DISABLE conditions"),
}

/// How a `timing.toml` parameter id is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A latency term (AW_L, DW_L, DR_L) configuring the pins/latency model.
    Latency,
    /// A device output timing the model produces at its nominal value: not a check.
    DeviceOutput,
    /// A host-launched input offset covered by the RX eye rule EW(CA)/EW(DQ) (choice M5).
    EyeCovered,
    /// tREFI values feeding the refresh rules.
    RefreshInterval,
    /// Statistical or analog parameter, or a training/ECS procedure that cannot be checked in a digital pin simulation (reason in the string).
    NotChecked(&'static str),
    /// Internal clock domain parameter: derived from WCK (CK = WCK/8), the host cannot violate it independently of WCK.
    InternalClock(&'static str),
    /// A derived formula whose terms are the checked rules.
    Derived,
}

/// Classify every `timing.toml` parameter id. `None` = an unknown id (the catalogue gate fails on it).
pub fn classify_param(id: &str) -> Option<ParamUse> {
    use ParamUse as P;
    let r = |x: Rule| Some(P::Rule(x));
    let base = id.split(':').next().unwrap_or(id);
    match base {
        "fWCK" | "tWCK" => r(self::Rule::tWCK),
        "tWCKH" => r(self::Rule::tWCKH),
        "tWCKL" => r(self::Rule::tWCKL),
        "fCK" | "tCK" | "tWDQS" | "tRDQS" => Some(P::InternalClock("internal CK/WDQS/RDQS = WCK/8, /4, /4 (Table 89 notes 5, 41): derived from WCK, checked as tWCK")),
        "tWCK2DQ_I" | "tDQ2DQtra_I" | "tDQ2DQter_I" => Some(P::EyeCovered),
        "EW" => Some(P::EyeCovered),
        "EH" | "BER_DQ" | "BER_CA_FEC" => Some(P::NotChecked("voltage / statistical: not simulated (digital model)")),
        "tRCK" | "tRCKH" | "tRCKL" | "tDQW" | "tRCK2DQ_O" | "tDQ2DQtra_O" | "tDQ2DQter_O" | "tWCK2DQ_O" => Some(P::DeviceOutput),
        "WGAT_RANGE" | "WGAT_STEP" | "WLT_T_RANGE" | "WLT_T_STEP" | "WLT_V_RANGE" | "WLT_V_STEP" => Some(P::NotChecked("training sweep ranges: the host's search space, the model only maps the lane codes (WLT_T_STEP) to its sampling instant")),
        "tINIT0" => Some(P::NotChecked("power supply ramp (analog)")),
        "tINIT1" => r(self::Rule::tINIT1),
        "tINIT2" => r(self::Rule::tINIT2),
        "tINIT3" => r(self::Rule::tINIT3),
        "tINIT4" => r(self::Rule::tINIT4),
        "tINIT5" => r(self::Rule::tINIT5),
        "tINIT6" => Some(P::DeviceOutput),
        "tINIT7" => r(self::Rule::tINIT7),
        "tINIT10" => r(self::Rule::tINIT10),
        "tINIT11" | "tINIT12" | "tINIT13" => Some(P::NotChecked("duration of vendor-implemented training sweeps: the host procedure; the model has no sweep to time")),
        "tPW_RESET" => r(self::Rule::tPW_RESET),
        "AW_L" | "DW_L" | "DR_L" => Some(P::Latency),
        "tRC" => r(self::Rule::tRC),
        "tRAS" => r(self::Rule::tRAS),
        "tRAS_max" => r(self::Rule::tRAS_max),
        "tRP" => r(self::Rule::tRP),
        "tRCDRD" => r(self::Rule::tRCDRD),
        "tRCDWR" => r(self::Rule::tRCDWR),
        "tRRDS" => r(self::Rule::tRRDS),
        "tRRDL" => r(self::Rule::tRRDL),
        "tFAW" => r(self::Rule::tFAW),
        "tRTP" => r(self::Rule::tRTP),
        "tWR" => r(self::Rule::tWR),
        "tDAL" => r(self::Rule::tDAL),
        "tPPD" => r(self::Rule::tPPD),
        "tRRF" => r(self::Rule::tDRFM),
        "tCCDL" => r(self::Rule::tCCDL),
        "tCCDS" => r(self::Rule::tCCDS),
        "tCCDR" => r(self::Rule::tCCDR),
        "tWTRS" => r(self::Rule::tWTRS),
        "tWTRL" => r(self::Rule::tWTRL),
        "tRTW" => r(self::Rule::tRTW),
        "tCPDED" => r(self::Rule::tCPDED),
        "tPD" => r(self::Rule::tPD),
        "tPD_max" => r(self::Rule::tPD_max),
        "tXP" => r(self::Rule::tXP),
        "tCKPDE" | "tCKPDX" | "tCKSRE" => Some(P::InternalClock("the internal CK cannot be stopped by the host: WCK runs continuously (§6.1.1); frame decoding continues through power-down")),
        "tACTPDE" => r(self::Rule::tACTPDE),
        "tPRPDER" => r(self::Rule::tPRPDER),
        "tPRPDEF" => r(self::Rule::tPRPDEF),
        "tREFPDE" => r(self::Rule::tREFPDE),
        "tREFPBPDE" => r(self::Rule::tREFPBPDE),
        "tMRSPDE" => r(self::Rule::tMRSPDE),
        "tRDPDE" => r(self::Rule::tRDPDE),
        "tWRPDE" => r(self::Rule::tWRPDE),
        "tWRAPDE" => r(self::Rule::tWRAPDE),
        "tCKSR" => r(self::Rule::tCKSR),
        "tCKSRX" => r(self::Rule::tCKSRX),
        "tRDSRE" => r(self::Rule::tRDSRE),
        "tXS" => r(self::Rule::tXS),
        "tXSMRS" => r(self::Rule::tXSMRS),
        "tXSMRSF" => r(self::Rule::tXSMRSF),
        "tWRSRE" => r(self::Rule::tWRSRE),
        "tWRASRE" => r(self::Rule::tWRASRE),
        "tRFCab" => r(self::Rule::tRFCab),
        "tRFCpb" => r(self::Rule::tRFCpb),
        "tRREFD" => r(self::Rule::tRREFD),
        "tREFI" | "tREFI_half" | "tREFI_quarter" | "tREFIpb" => Some(P::RefreshInterval),
        "tREFI_postpone" => r(self::Rule::tREFI_postpone),
        "tRAASRF" => Some(P::NotChecked("minimum self-refresh time after which the device may reset the per-bank RAA counters: a device freedom, the model resets them (the host may not rely on it before this time)")),
        "tDRFM2PRE" => r(self::Rule::tDRFM2PRE),
        "tDRFMi" => Some(P::NotChecked("DRFM sample interval per row/bank address (statistical over 2 x tREFI windows, the device may drop additional samples)")),
        "tDRFM" => r(self::Rule::tDRFM),
        "tDQSS" => Some(P::InternalClock("internal WDQS/2 to CK offset, both derived from WCK (Table 90 note 26); no WDQS-to-CK training in SPHBM4 (§6.1.7)")),
        "tMOD" => r(self::Rule::tMOD),
        "tMRD" => r(self::Rule::tMRD),
        "tRDMRS" => r(self::Rule::tRDMRS),
        "tWRMRS" => r(self::Rule::tWRMRS),
        "tFECAC" => Some(P::DeviceOutput),
        "fCKDCA" | "tDCMM" => Some(P::NotChecked("DCA/DCM are state-only features (analog duty cycle)")),
        "tECSint" => Some(P::NotChecked("average ECS interval over a 24 h scrub period: not simulated")),
        "tCKTP" => r(self::Rule::tCKTP),
        "tCKTPH" => r(self::Rule::tCKTPH),
        "tCKTPL" => r(self::Rule::tCKTPL),
        "tWRSTL" => r(self::Rule::tWRSTL),
        "tWINIT1" => r(self::Rule::tWINIT1),
        "tRES" => r(self::Rule::tRES),
        "tMRSS" => r(self::Rule::tMRSS),
        "tUPDMRS" => Some(P::DeviceOutput),
        _ => None,
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (fs).
    pub t_fs: u64,
    /// UI index (WCK edge number) of the offending event, if the device is synchronised.
    pub ui: u64,
    /// Local channel (0..3) and pseudo channel, when the rule is channel-scoped.
    pub chan: Option<(u8, u8)>,
    /// The offending command abbreviation, if any.
    pub command: Option<&'static str>,
    pub detail: String,
    /// JESD330-4 citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SPHBM4 {} violated at {} fs (UI {})", self.rule.name(), self.t_fs, self.ui)?;
        if let Some((c, p)) = self.chan {
            write!(f, " ch{c} pc{p}")?;
        }
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}

/// Reference to Table 89 (used by the generated tables' tests).
pub const SRC_T89: &str = T89;
