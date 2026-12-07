// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (DD5): every check the model performs is a named [`Rule`] with its JESD79-3F source, and every `timing.toml` parameter is
//! classified ([`classify_param`]) as a rule, a latency term, a device-output guarantee that the model produces rather than checks, a clock
//! statistic or a refresh interval.

use std::fmt;

/// Who checks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Checked on the controller's pins by the device core.
    Core,
    /// A device-produced behaviour (write-leveling feedback, ODT transitions): its limits are produced at the spec value and tested at the limit,
    /// a controller cannot violate it.
    Produced,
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
            /// JESD79-3F citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

const T68: &str = "JESD79-3F §13 Tables 68/69";

rules! {
    // ---- bank / command sequencing
    tRCD => ("tRCD", Core, "JESD79-3F §12.3 Tables 62-67 (tRCD); §3.4.3.4 (AL); §4.11"),
    tRP => ("tRP", Core, "JESD79-3F §12.3 Tables 62-67 (tRP); §4.12"),
    tRAS => ("tRAS", Core, "JESD79-3F §12.3 Tables 62-67 (tRAS min); §4.13.3"),
    tRAS_max => ("tRAS(max)", Core, "JESD79-3F §12.3 Tables 62-67 (tRAS max = 9 x tREFI)"),
    tRC => ("tRC", Core, "JESD79-3F §12.3 Tables 62-67 (tRC: ACT to ACT or REF); §4.13.3"),
    tRRD => ("tRRD", Core, "JESD79-3F §13 Tables 68/69 (tRRD by page size)"),
    tFAW => ("tFAW", Core, "JESD79-3F §13 Tables 68/69 (tFAW by page size)"),
    tCCD => ("tCCD", Core, "JESD79-3F §13 Tables 68/69 (tCCD = 4 nCK); §4.13.1 Figures 33-35, 52-53"),
    tWTR => ("tWTR", Core, "JESD79-3F §13 Tables 68/69 (tWTR), note 18; §4.14 Figures 49-56"),
    tRTW => ("tRTW", Core, "JESD79-3F §4.13.1 Figures 36-41 (read to write: RL + tCCD (BC4: tCCD/2) + 2 tCK - WL)"),
    tRTP => ("tRTP", Core, "JESD79-3F §13 Tables 68/69 (tRTP); §4.13.3 (PRE at AL + tRTP after RD)"),
    tWR => ("tWR", Core, "JESD79-3F §13 Tables 68/69 (tWR), note 18; §4.14 Figures 50, 51"),
    tDAL => ("tDAL", Core, "JESD79-3F §13 Tables 68/69 (tDAL(min) = WR + RU(tRP/tCK)); §3.4.2.5"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD79-3F §3.4.1 Figure 7; §13 Tables 68/69 (tMRD)"),
    tMOD => ("tMOD", Core, "JESD79-3F §3.4.1 Figure 8; §13 Tables 68/69 (tMOD)"),
    // ---- refresh
    tRFC => ("tRFC", Core, "JESD79-3F §4.15 Figure 59; §12.2 Table 61 (tRFC)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD79-3F §4.15 Figure 60 (at most 8 REF postponed, 9 x tREFI); §12.2 Table 61"),
    tREFI_burst => ("tREFI(burst)", Core, "JESD79-3F §4.15 (at most 16 REF within 2 x tREFI)"),
    srx_extra_ref => ("SRX(extra REF)", Core, "JESD79-3F §4.16 (one extra REF after SRX before the next self refresh entry)"),
    // ---- self refresh
    tXS => ("tXS", Core, "JESD79-3F §4.16 Figure 62; §13 Tables 68/69 (tXS)"),
    tXSDLL => ("tXSDLL", Core, "JESD79-3F §4.16 Figure 62; §13 Tables 68/69 (tXSDLL)"),
    tCKESR => ("tCKESR", Core, "JESD79-3F §4.16; §13 Tables 68/69 (tCKESR)"),
    tCKSRE => ("tCKSRE", Core, "JESD79-3F §4.16; §13 Tables 68/69 (tCKSRE)"),
    tCKSRX => ("tCKSRX", Core, "JESD79-3F §4.16; §13 Tables 68/69 (tCKSRX)"),
    // ---- power down
    tCKE => ("tCKE", Core, "JESD79-3F §4.17.1; §4.2 Table 7 note 6; §13 Tables 68/69 (tCKE)"),
    tPD => ("tPD", Core, "JESD79-3F §4.17.2; §13 Tables 68/69 (tPD min = tCKE)"),
    tPD_max => ("tPD(max)", Core, "JESD79-3F §4.17.1; §13 Tables 68/69 (tPD max = 9 x tREFI)"),
    tXP => ("tXP", Core, "JESD79-3F §4.17.1 Figures 63, 67; §13 Tables 68/69 (tXP)"),
    tXPDLL => ("tXPDLL", Core, "JESD79-3F §4.17.1 Figure 68, §4.17.3 Figure 74; §13 Tables 68/69 (tXPDLL)"),
    tCPDED => ("tCPDED", Core, "JESD79-3F §4.17.1 (NOP/DES while CKE switches); §13 Tables 68/69 (tCPDED)"),
    tACTPDEN => ("tACTPDEN", Core, "JESD79-3F §4.17.1 Figure 70; §13 Tables 68/69"),
    tPRPDEN => ("tPRPDEN", Core, "JESD79-3F §4.17.1 Figure 71; §13 Tables 68/69"),
    tREFPDEN => ("tREFPDEN", Core, "JESD79-3F §4.17.1 Figure 69; §13 Tables 68/69"),
    tMRSPDEN => ("tMRSPDEN", Core, "JESD79-3F §4.17.1 Figure 72; §13 Tables 68/69"),
    tRDPDEN => ("tRDPDEN", Core, "JESD79-3F §4.17.1 Figure 64; §13 Tables 68/69 (RL + 4 + 1)"),
    tWRPDEN => ("tWRPDEN", Core, "JESD79-3F §4.17.1 Figure 66; §13 Tables 68/69 (WL + 4 + tWR/tCK, note 9)"),
    tWRAPDEN => ("tWRAPDEN", Core, "JESD79-3F §4.17.1 Figure 65; §13 Tables 68/69 (WL + 4 + WR + 1, note 10)"),
    tWRPBC4DEN => ("tWRPBC4DEN", Core, "JESD79-3F §4.17.1; §13 Tables 68/69 (tWRPDEN, BC4MRS: WL + 2 + tWR/tCK)"),
    tWRAPBC4DEN => ("tWRAPBC4DEN", Core, "JESD79-3F §4.17.1; §13 Tables 68/69 (tWRAPDEN, BC4MRS: WL + 2 + WR + 1)"),
    // ---- ZQ and DLL
    tZQinit => ("tZQinit", Core, "JESD79-3F §5.5.1; §13 Tables 68/69 (tZQinit)"),
    tZQoper => ("tZQoper", Core, "JESD79-3F §5.5.1; §13 Tables 68/69 (tZQoper)"),
    tZQCS => ("tZQCS", Core, "JESD79-3F §5.5.1; §13 Tables 68/69 (tZQCS)"),
    tDLLK => ("tDLLK", Core, "JESD79-3F §3.4.2.4, §3.4.3.1; §13 Tables 68/69 (tDLLK)"),
    // ---- initialization
    init_no_reset => ("INIT(no reset)", Core, "JESD79-3F §3.3.1 step 1 (RESET# low at power-up)"),
    init_reset_pulse => ("INIT(RESET# pulse)", Core, "JESD79-3F §3.3.1 step 1 (200 us); §3.3.2 step 1 (100 ns)"),
    init_cke_before_reset => ("INIT(CKE low before RESET#)", Core, "JESD79-3F §3.3.1 step 1, §3.3.2 step 1 (CKE low at least 10 ns before RESET# high)"),
    init_reset_to_cke => ("INIT(RESET# to CKE)", Core, "JESD79-3F §3.3.1 step 2 (500 us)"),
    init_clock => ("INIT(clock stable)", Core, "JESD79-3F §3.3.1 step 3 (clock stable 10 ns or 5 tCK before CKE high; NOP/DES at CKE high)"),
    tXPR => ("tXPR", Core, "JESD79-3F §3.3.1 step 5; §13 Tables 68/69 (tXPR)"),
    init_mrs_order => ("INIT(MRS order)", Core, "JESD79-3F §3.3.1 steps 6-9 (MR2, MR3, MR1, MR0, then ZQCL)"),
    init_incomplete => ("INIT(incomplete)", Core, "JESD79-3F §3.3.1 steps 6-12 (command before initialization completes)"),
    init_cke => ("INIT(CKE)", Core, "JESD79-3F §3.3.1 step 3 (CKE high until tDLLK and tZQinit expire)"),
    // ---- state and protocol
    state => ("STATE", Core, "JESD79-3F §4.1 Table 6, §4.2 Table 7; §4.11-§4.17 (command not legal in the bank/rank state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD79-3F §4.1 Table 6, §4.2 Table 7 (encoding not in the truth tables)"),
    x_cmd => ("X(command/address)", Core, "DD4; JESD79-3F §4.1 Table 6 note 4 (V = defined level)"),
    x_clock => ("X(clock)", Core, "DD4; JESD79-3F §2.10 Table 1 (CK/CK#, RESET#)"),
    x_data => ("X(write data)", Core, "DD4; JESD79-3F §4.14 (DQ/DM/DQS in a write burst)"),
    mr_reserved => ("MR(reserved)", Core, "JESD79-3F §3.4 Figures 9-12 (RFU bits, reserved codes, MR select)"),
    mr_cl => ("MR(CL)", Core, "JESD79-3F §12.3 Tables 62-67, notes 1-4 p.165"),
    mr_cwl => ("MR(CWL)", Core, "JESD79-3F §12.3 Tables 62-67; §3.4.4 Figure 11"),
    mr_wr => ("MR(WR)", Core, "JESD79-3F §3.4.2 Figure 9 note *2 (programmed WR >= RU(tWR / tCK))"),
    mr_combination => ("MR(combination)", Core, "JESD79-3F §3.4.3.1 (dynamic ODT and RTT_Nom not supported with the DLL off), §3.4.3.7 Table 5 (TDQS x8 only), §4.9 Table 11 (ASR with SRT), §4.8.1 (write leveling RTT_Nom)"),
    // ---- clock
    tCK_abs => ("tCK(abs)", Core, "JESD79-3F §12.1.2; §13 Tables 68/69 (tCK(abs))"),
    tCH_abs => ("tCH(abs)", Core, "JESD79-3F §13 Tables 68/69 (tCH(abs), note 25)"),
    tCL_abs => ("tCL(abs)", Core, "JESD79-3F §13 Tables 68/69 (tCL(abs), note 26)"),
    // ---- command/address pin timing
    tIS => ("tIS", Core, "JESD79-3F §13 Tables 68/69 and 70 (tIS(base) at the reference slew rate)"),
    tIH => ("tIH", Core, "JESD79-3F §13 Tables 68/69 and 70 (tIH(base) at the reference slew rate)"),
    tIPW => ("tIPW", Core, "JESD79-3F §13 Tables 68/69 (tIPW, note 28)"),
    // ---- write data / strobe
    tDQSS => ("tDQSS", Core, "JESD79-3F §13 Tables 68/69 (tDQSS, note c); §4.14 Figure 44"),
    tDSS => ("tDSS", Core, "JESD79-3F §13 Tables 68/69 (tDSS, notes c, 32); §4.14 Figure 44"),
    tDSH => ("tDSH", Core, "JESD79-3F §13 Tables 68/69 (tDSH, notes c, 32); §4.14 Figure 44"),
    tDQSH => ("tDQSH", Core, "JESD79-3F §13 Tables 68/69 (tDQSH, notes 30, 31)"),
    tDQSL => ("tDQSL", Core, "JESD79-3F §13 Tables 68/69 (tDQSL, notes 29, 31)"),
    tWPRE => ("tWPRE", Core, "JESD79-3F §13 Tables 68/69 (tWPRE, note 1); §4.14.4 Figure 45"),
    tWPST => ("tWPST", Core, "JESD79-3F §13 Tables 68/69 (tWPST, note 1); §4.14.5 Figure 46"),
    wr_strobe => ("WR(strobe)", Core, "JESD79-3F §4.14.2.3 (DQS edges of a write burst missing or extra)"),
    tDS => ("tDS", Core, "JESD79-3F §13 Tables 68/69, 76 (tDS(base)) with the slew derating of §13.6 Tables 77-80 (crate::eye)"),
    tDH => ("tDH", Core, "JESD79-3F §13 Tables 68/69, 76 (tDH(base)) with the slew derating of §13.6 Tables 77-80 (crate::eye)"),
    tDIPW => ("tDIPW", Core, "JESD79-3F §13 Tables 68/69 (tDIPW, note 28)"),
    dq_setup_hold => ("DQ(setup/hold)", Core, "JESD79-3F §4.14.2.2 (DQ/DM changing at its DQS edge), §13.6"),
    // ---- write leveling, MPR, ODT
    tWLMRD => ("tWLMRD", Core, "JESD79-3F §4.8.2 Figure 18; §13 Tables 68/69 (tWLMRD)"),
    tWLDQSEN => ("tWLDQSEN", Core, "JESD79-3F §4.8.2 Figure 18; §13 Tables 68/69 (tWLDQSEN)"),
    tWLS => ("tWLS", Core, "JESD79-3F §4.8.2 Figure 18; §13 Tables 68/69 (tWLS)"),
    tWLH => ("tWLH", Core, "JESD79-3F §4.8.2 Figure 18; §13 Tables 68/69 (tWLH)"),
    wl_usage => ("WL(usage)", Core, "JESD79-3F §4.8.2-§4.8.3 (only NOP/DES, the Qoff MRS and the exit MRS in write leveling mode)"),
    tMPRR => ("tMPRR", Core, "JESD79-3F §4.10.3, §4.10.4; §13 Tables 68/69 (tMPRR, note 22)"),
    mpr_usage => ("MPR(usage)", Core, "JESD79-3F §3.4.5.1, §4.10.1-§4.10.2 (only RD/RDA in MPR mode; A[1:0] = 00, MR3 A[1:0] = 00)"),
    odth => ("ODTH", Core, "JESD79-3F §5.2.2, §5.3.1 Table 16 (ODT high for at least ODTH4 / ODTH8)"),
    odt_mrs => ("ODT(MRS)", Core, "JESD79-3F §3.4.1 Figures 7, 8 (ODT low ODTLoff + 1 before an MRS while RTT_Nom is enabled, until tMOD after)"),
    odt_low => ("ODT(low)", Core, "JESD79-3F §4.16 (ODT off before self refresh entry), §4.8.3, §5.5.2 Figure 89 note 2 (ODT off during ZQ), §4.7"),
    odt_read => ("ODT(read)", Core, "JESD79-3F §5.2.3 (RTT disabled from before the read preamble to the end of the postamble)"),
    dll_off => ("DLL(off)", Core, "JESD79-3F §3.4.3.1, §4.5 (no ODT / dynamic ODT with the DLL off; tCK(DLL_OFF) >= 8 ns)"),
    freq_change => ("CK(frequency change)", Core, "JESD79-3F §4.7 (only in self refresh or precharge power-down, within the speed grade, else DLL off)"),
    // ---- device-produced behaviours (limits produced at the spec value, tested at the limit)
    tWLO => ("tWLO", Produced, "JESD79-3F §4.8.2 Figure 18; §13 Tables 68/69 (tWLO)"),
    tWLOE => ("tWLOE", Produced, "JESD79-3F §4.8.2; §13 Tables 68/69 (tWLOE)"),
    tAON => ("tAON", Produced, "JESD79-3F §5.2.2 Figure 76; §13 Tables 68/69 (tAON)"),
    tAOF => ("tAOF", Produced, "JESD79-3F §5.2.2 Figure 76; §13 Tables 68/69 (tAOF)"),
    tADC => ("tADC", Produced, "JESD79-3F §5.3.1 Table 16; §13 Tables 68/69 (tADC)"),
    tAONPD => ("tAONPD", Produced, "JESD79-3F §5.4 Table 18; §13 Tables 68/69 (tAONPD)"),
    tAOFPD => ("tAOFPD", Produced, "JESD79-3F §5.4 Table 18; §13 Tables 68/69 (tAOFPD)"),
    tANPD => ("tANPD", Produced, "JESD79-3F §5.4.2 (tANPD = WL - 1)"),
}

const _: &str = T68;

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A latency term (RL/WL/ODTL) computed from the mode registers.
    Latency,
    /// A device output timing the model produces at its nominal value (tDQSCK = 0, tDQSQ = 0, ...): not a check.
    DeviceOutput,
    /// Clock-quality statistics (tCK(avg), jitter, tERR) bounding the controller's clock; only the per-edge absolute values are checked.
    ClockStatistic,
    /// tREFI values feeding the refresh rules.
    RefreshInterval,
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{ClockStatistic, DeviceOutput, Latency, RefreshInterval};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tRFC(min)" => rule(Rule::tRFC),
        "tREFI" => Some(RefreshInterval),
        "tIS(base)" => rule(Rule::tIS),
        "tIH(base)" => rule(Rule::tIH),
        "tDS(base)" => rule(Rule::tDS),
        "tDH(base)" => rule(Rule::tDH),
        "tDAL(min)" => rule(Rule::tDAL),
        "ODTLon" | "ODTLoff" => Some(Latency),
        "ODTH4" | "ODTH8" => rule(Rule::odth),
        "tPW_RESET" | "tPW_RESET(stable)" => rule(Rule::init_reset_pulse),
        "tRESET_to_CKE" => rule(Rule::init_reset_to_cke),
        "tCKE_before_RESET" => rule(Rule::init_cke_before_reset),
        "tCK_stable" => rule(Rule::init_clock),
        "tCK(DLL_OFF)" => rule(Rule::dll_off),
        "tCK(avg)" | "tCH(avg)" | "tCL(avg)" | "tJIT(per)" | "tJIT(per,lck)" | "tJIT(cc)"
        | "tJIT(cc,lck)" | "tERR(nper)" => Some(ClockStatistic),
        n if n.starts_with("tERR(") => Some(ClockStatistic),
        "tDQSQ" | "tQH" | "tLZ(DQ)" | "tHZ(DQ)" | "tRPRE" | "tRPST" | "tQSH" | "tQSL"
        | "tLZ(DQS)" | "tHZ(DQS)" | "tDQSCK" => Some(DeviceOutput),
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
    /// The offending command (Table 6 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank-scoped.
    pub bank: Option<u32>,
    pub detail: String,
    /// JESD79-3F citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "DDR3 {} violated at {} ps (cycle {})",
            self.rule.name(),
            self.t_ps,
            self.cycle
        )?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to BA{b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
