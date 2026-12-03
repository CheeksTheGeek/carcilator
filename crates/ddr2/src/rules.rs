// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (DD5): every check the model performs is a named [`Rule`] with its JESD79-2F source, and every `timing.toml` parameter is
//! classified ([`classify_param`]) as a rule, a latency term, a device-output guarantee that the model produces rather than checks, a clock
//! statistic or a refresh interval.

use std::fmt;

/// Who checks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Checked on the controller's pins by the device core.
    Core,
    /// A device-produced behaviour (ODT transitions, read preamble): its limits are produced at a nominal value inside the printed window and tested
    /// there; a controller cannot violate it.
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
            /// JESD79-2F citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing
    tRCD => ("tRCD", Core, "JESD79-2F §6 Table 41 (tRCD); §3.5; §3.6.1 (posted CAS: the internal command is AL later)"),
    tRP => ("tRP", Core, "JESD79-2F §6 Table 41 (tRP); §3.7"),
    tRPA => ("tRPA", Core, "JESD79-2F §6 Table 41 note 1 (tRP + 1 tCK for PRECHARGE ALL of an 8-bank device); §3.7"),
    tRAS => ("tRAS", Core, "JESD79-2F §6 Table 41 (tRAS min); §3.7"),
    tRAS_max => ("tRAS(max)", Core, "JESD79-2F §6 Table 41 (tRAS max 70000 ns)"),
    tRC => ("tRC", Core, "JESD79-2F §6 Table 41 (tRC: ACT to ACT or REF)"),
    tRRD => ("tRRD", Core, "JESD79-2F §6 Tables 42/43 (tRRD by page size); §3.5"),
    tFAW => ("tFAW", Core, "JESD79-2F §6 Tables 42/43 (tFAW by page size)"),
    tCCD => ("tCCD", Core, "JESD79-2F §6 Tables 42/43 (tCCD = 2 nCK); §3.6.2"),
    tWTR => ("tWTR", Core, "JESD79-2F §6 Tables 42/43 (tWTR), note 24; §3.6.4 (write to read = CL - 1 + BL/2 + tWTR)"),
    tRTW => ("tRTW", Core, "JESD79-2F §3.6.3 (read to write: 4 clocks at BL4, 6 at BL8 = BL/2 + 2)"),
    tRTP => ("tRTP", Core, "JESD79-2F §6 Tables 42/43 (tRTP), note 3; §3.7 (PRE at AL + BL/2 + max(tRTP, 2 tCK) - 2 after RD)"),
    tWR => ("tWR", Core, "JESD79-2F §6 Tables 42/43 (tWR); §3.7 (PRE after WL + BL/2 + tWR)"),
    tDAL => ("tDAL", Core, "JESD79-2F §6 Tables 42/43 (tDAL = WR + tnRP), note 14/33; §3.8"),
    rd_interrupt => ("RD(interrupt)", Core, "JESD79-2F §3.6.3.1 (a BL4 read is not interrupted; a BL8 read only by a READ exactly 2 clocks later; never a READ with auto precharge)"),
    wr_interrupt => ("WR(interrupt)", Core, "JESD79-2F §3.6.4.1 (a BL4 write is not interrupted; a BL8 write only by a WRITE exactly 2 clocks later; never a WRITE with auto precharge)"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD79-2F §3.4.1; §6 Tables 42/43 (tMRD = 2 nCK)"),
    tMOD => ("tMOD", Core, "JESD79-2F §3.4.5.1 Figure 23 (ODT low from before the EMRS until tMOD,max); §6 Tables 42/43 (tMOD)"),
    // ---- refresh
    tRFC => ("tRFC", Core, "JESD79-2F §3.9; §6 Table 40 (tRFC)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD79-2F §3.9 (at most eight REF posted: 9 x tREFI between REF); §6 Table 40"),
    srx_extra_ref => ("SRX(extra REF)", Core, "JESD79-2F §3.10 (one extra REF after SRX before the next self refresh entry)"),
    // ---- self refresh / power down
    tXSNR => ("tXSNR", Core, "JESD79-2F §3.10; §6 Tables 42/43 (tXSNR = tRFC + 10 ns)"),
    tXSRD => ("tXSRD", Core, "JESD79-2F §3.10; §6 Tables 42/43 (tXSRD = 200 nCK: READ after self refresh exit)"),
    tCKE => ("tCKE", Core, "JESD79-2F §4.2 Table 14 note 11; §3.10 (minimum time in self refresh = tCKE); §6 Tables 42/43 (tCKE = 3 nCK)"),
    tXP => ("tXP", Core, "JESD79-2F §3.11; §6 Tables 42/43 (tXP)"),
    tXARD => ("tXARD", Core, "JESD79-2F §3.11; §6 Tables 42/43 (tXARD: READ after fast-exit active power down)"),
    tXARDS => ("tXARDS", Core, "JESD79-2F §3.11; §6 Tables 42/43 (tXARDS = n - AL: READ after slow-exit active power down)"),
    tPD_max => ("tPD(max)", Core, "JESD79-2F §3.11 (power down limited to 9 x tREFI by the refresh requirement)"),
    pd_busy => ("PD(busy)", Core, "JESD79-2F §3.11, §4.2 Table 14 note 10 (CKE not low during an MRS, a read or write burst, or a precharge)"),
    sr_idle => ("SR(banks idle)", Core, "JESD79-2F §4.2 Table 14 note 6 (self refresh entry only from all banks idle)"),
    tANPD => ("tANPD", Core, "JESD79-2F §6 Tables 42/43 (tANPD = 3 nCK); §3.4.5 Figure 27 (ODT change before power-down entry)"),
    tAXPD => ("tAXPD", Core, "JESD79-2F §6 Tables 42/43 (tAXPD = 8 nCK); §3.4.5 Figure 28 (ODT change after power-down exit)"),
    odt_sr => ("ODT(self refresh)", Core, "JESD79-2F §3.10 (ODT off tAOFD before self refresh entry and during tXSRD); §3.4.4"),
    dll_lock => ("tDLLK", Core, "JESD79-2F §3.4.2.2; §6 Tables 42/43 (200 clocks after DLL enable / reset before a READ)"),
    // ---- initialization
    init_clock => ("INIT(clock stable)", Core, "JESD79-2F §3.3.1 steps b-c (stable clock and 200 us before CKE high; NOP / deselect at CKE high)"),
    init_pall => ("INIT(400 ns)", Core, "JESD79-2F §3.3.1 step d (400 ns of NOP / deselect before the first PRECHARGE ALL)"),
    init_order => ("INIT(order)", Core, "JESD79-2F §3.3.1 steps d-m (PRECHARGE ALL, EMR(2), EMR(3), DLL enable, DLL reset, PRECHARGE ALL, 2 REF, MRS, OCD)"),
    init_refresh => ("INIT(2 REF)", Core, "JESD79-2F §3.3.1 step j (two or more auto-refresh commands before the MRS without DLL reset)"),
    init_ocd => ("INIT(OCD)", Core, "JESD79-2F §3.3.1 step l (OCD calibration / default + exit at least 200 clocks after the DLL reset)"),
    init_incomplete => ("INIT(incomplete)", Core, "JESD79-2F §3.3.1 steps d-m (command before initialization completes)"),
    init_cke => ("INIT(CKE)", Core, "JESD79-2F §3.3.1 (CKE high through initialization)"),
    // ---- OCD
    ocd_usage => ("OCD(usage)", Core, "JESD79-2F §3.4.3 Figure 19 (only EMRS, NOP and DES in OCD calibration mode; CKE high, §4.2 Table 14 note 14)"),
    ocd_adjust => ("OCD(adjust)", Core, "JESD79-2F §3.4.3.2 (adjust mode needs BL = 4 programmed beforehand)"),
    // ---- state and protocol
    state => ("STATE", Core, "JESD79-2F §3.1; §4.1 Table 13; §3.5-§3.11 (command not legal in the bank / rank state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD79-2F §4.1 Table 13 (encoding not in the truth table)"),
    x_cmd => ("X(command/address)", Core, "DD4; JESD79-2F §4.1 Table 13 note 6 (X = H or L, a defined level)"),
    x_clock => ("X(clock)", Core, "DD4; JESD79-2F §2.3 Table 1 (CK / CK#)"),
    x_data => ("X(write data)", Core, "DD4; JESD79-2F §3.6.4 (DQ / DM / DQS in a write burst)"),
    mr_reserved => ("MR(reserved)", Core, "JESD79-2F §3.4 Figures 15-18 (RFU bits, reserved codes, register select)"),
    mr_cl => ("MR(CL)", Core, "JESD79-2F §3.4.1 Figure 15; §6 Table 41 (CL cells of the speed bin)"),
    mr_wr => ("MR(WR)", Core, "JESD79-2F §3.4.1 Figure 15 note 2 (programmed WR >= RU(tWR / tCK))"),
    mr_al => ("MR(AL)", Core, "JESD79-2F §3.4.2.3 Figure 16 (additive latency 0-5; AL <= CL is not required)"),
    mr_combination => ("MR(combination)", Core, "JESD79-2F §3.4.2.3 Figure 16 notes (RDQS only on x8 with DM; Qoff; EMR(2) / EMR(3) reserved bits)"),
    // ---- clock
    tCK_abs => ("tCK(abs)", Core, "JESD79-2F §6 Tables 42/43 (tCK; tCK(avg) +- tJIT(per))"),
    tCH_abs => ("tCH(abs)", Core, "JESD79-2F §6 Tables 42/43 (tCH, tCH(avg))"),
    tCL_abs => ("tCL(abs)", Core, "JESD79-2F §6 Tables 42/43 (tCL, tCL(avg))"),
    // ---- command/address pin timing
    tIS => ("tIS", Core, "JESD79-2F §6 Tables 42/43 (tIS(base) at the reference slew rate)"),
    tIH => ("tIH", Core, "JESD79-2F §6 Tables 42/43 (tIH(base) at the reference slew rate)"),
    tIPW => ("tIPW", Core, "JESD79-2F §6 Tables 42/43 (tIPW)"),
    // ---- write data / strobe
    tDQSS => ("tDQSS", Core, "JESD79-2F §6 Tables 42/43 (tDQSS, note 30); §3.6.4 Figure 42"),
    tDSS => ("tDSS", Core, "JESD79-2F §6 Tables 42/43 (tDSS, note 30)"),
    tDSH => ("tDSH", Core, "JESD79-2F §6 Tables 42/43 (tDSH, note 30)"),
    tDQSH => ("tDQSH", Core, "JESD79-2F §6 Tables 42/43 (tDQSH)"),
    tDQSL => ("tDQSL", Core, "JESD79-2F §6 Tables 42/43 (tDQSL)"),
    tWPRE => ("tWPRE", Core, "JESD79-2F §6 Tables 42/43 (tWPRE)"),
    tWPST => ("tWPST", Core, "JESD79-2F §6 Tables 42/43 (tWPST, note 10)"),
    wr_strobe => ("WR(strobe)", Core, "JESD79-2F §3.6.4 (DQS edges of a write burst missing or extra)"),
    tDS => ("tDS", Core, "JESD79-2F §6 Tables 42/43 (tDS(base), tDS1(base)) at the reference slew rate"),
    tDH => ("tDH", Core, "JESD79-2F §6 Tables 42/43 (tDH(base), tDH1(base)) at the reference slew rate"),
    tDIPW => ("tDIPW", Core, "JESD79-2F §6 Tables 42/43 (tDIPW)"),
    // ---- ODT
    odt_mrs => ("ODT(MRS)", Core, "JESD79-2F §3.4.5.1 (tAOFD before the EMRS that changes Rtt and ODT low until tMOD,max after it)"),
    // ---- device-produced behaviours (limits produced at a nominal value, tested inside the window)
    tAOND => ("tAOND", Produced, "JESD79-2F §3.4.5.2 Figure 25; §6 Tables 42/43 (tAOND = 2 nCK)"),
    tAOFD => ("tAOFD", Produced, "JESD79-2F §3.4.5.2 Figure 25; §6 Tables 42/43 (tAOFD = 2.5 nCK)"),
    tAON => ("tAON", Produced, "JESD79-2F §3.4.5.2 Figure 25; §6 Tables 42/43 (tAON)"),
    tAOF => ("tAOF", Produced, "JESD79-2F §3.4.5.2 Figure 25; §6 Tables 42/43 (tAOF)"),
    tAONPD => ("tAONPD", Produced, "JESD79-2F §3.4.5.2 Figure 26; §6 Tables 42/43 (tAONPD)"),
    tAOFPD => ("tAOFPD", Produced, "JESD79-2F §3.4.5.2 Figure 26; §6 Tables 42/43 (tAOFPD)"),
    tOIT => ("tOIT", Produced, "JESD79-2F §3.4.3.1 Figure 21; §6 Tables 42/43 (tOIT: OCD drive-mode outputs on / off within 0 .. 12 ns)"),
    tRPRE => ("tRPRE", Produced, "JESD79-2F §6 Tables 42/43 (tRPRE, note 19)"),
    tRPST => ("tRPST", Produced, "JESD79-2F §6 Tables 42/43 (tRPST, note 19)"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A latency term computed from the mode registers.
    Latency,
    /// A device output timing the model produces at its nominal value (tAC = 0, tDQSCK = 0, ...): not a check.
    DeviceOutput,
    /// Clock-quality statistics bounding the controller's clock; only the per-edge absolute values are checked.
    ClockStatistic,
    /// tREFI values feeding the refresh rules.
    RefreshInterval,
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{ClockStatistic, DeviceOutput, RefreshInterval};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tCK" | "tJIT(per)" | "tJIT(cc)" | "tDelay" => Some(ClockStatistic),
        "tCH" => rule(Rule::tCH_abs),
        "tCL" => rule(Rule::tCL_abs),
        "tRFC(min)" => rule(Rule::tRFC),
        "tREFI" => Some(RefreshInterval),
        "tIS(base)" => rule(Rule::tIS),
        "tIH(base)" => rule(Rule::tIH),
        "tDS(base)" | "tDS1(base)" => rule(Rule::tDS),
        "tDH(base)" | "tDH1(base)" => rule(Rule::tDH),
        "tDAL" => rule(Rule::tDAL),
        "tINIT_CK" => rule(Rule::init_clock),
        "tINIT_PALL" => rule(Rule::init_pall),
        "tINIT_OCD" => rule(Rule::init_ocd),
        "tDLLK" => rule(Rule::dll_lock),
        "tAC" | "tDQSCK" | "tDQSQ" | "tQHS" | "tHZ" | "tLZ(DQS)" | "tLZ(DQ)" => Some(DeviceOutput),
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
    /// The offending command (Table 13 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank-scoped.
    pub bank: Option<u32>,
    pub detail: String,
    /// JESD79-2F citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DDR2 {} violated at {} ps (cycle {})", self.rule.name(), self.t_ps, self.cycle)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to BA{b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
