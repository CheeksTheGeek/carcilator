// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (DD5): every check the model performs is a named [`Rule`] with its JESD79F source, and every `timing.toml` parameter is
//! classified ([`classify_param`]) as a rule, a device-output guarantee that the model produces rather than checks, a clock statistic or a refresh
//! interval.

use std::fmt;

/// Who checks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Checked on the controller's pins by the device core.
    Core,
    /// A device-produced behaviour (read preamble / postamble): produced at a nominal value inside its printed window and tested there; a controller
    /// cannot violate it.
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
            /// JESD79F citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing
    tRCD => ("tRCD", Core, "JESD79F Table 11 (tRCD); Table 12; Functional Description, Active"),
    tRAP => ("tRAP", Core, "JESD79F Table 11 (tRAP = tRCD or tRASmin: READ / WRITE with auto precharge)"),
    tRP => ("tRP", Core, "JESD79F Table 11 (tRP); Functional Description, Precharge"),
    tRAS => ("tRAS", Core, "JESD79F Table 11 (tRAS min); Functional Description, Precharge (not before tRAS after ACTIVE)"),
    tRAS_max => ("tRAS(max)", Core, "JESD79F Table 11 (tRAS max: 70 us for DDR333 / DDR400, 120 us for DDR266 / DDR200)"),
    tRC => ("tRC", Core, "JESD79F Table 11 (tRC: ACTIVE to ACTIVE / AUTO REFRESH)"),
    tRRD => ("tRRD", Core, "JESD79F Table 11 (tRRD), Table 12"),
    tWTR => ("tWTR", Core, "JESD79F Table 11 (tWTR); Table 3 note (WRITE to READ: 1 + BL/2 + tWTR clocks); Writes (Figure 25)"),
    tRTW => ("tRTW", Core, "JESD79F Reads (p.23): a WRITE may be applied after the completion of the READ data output, otherwise a BURST TERMINATE is used"),
    tWR => ("tWR", Core, "JESD79F Table 11 (tWR), Table 12; Writes (Figure 28): PRECHARGE after the end of write data + tWR"),
    tDAL => ("tDAL", Core, "JESD79F Table 11 (tDAL = (tWR / tCK) + (tRP / tCK)), note 27"),
    bst_usage => ("BST(usage)", Core, "JESD79F Table 1 note 8, Table 3 notes 5 and 9 (BURST TERMINATE only truncates a read burst without auto precharge, never a write burst)"),
    // ---- mode register set
    tMRD => ("tMRD", Core, "JESD79F Table 11 (tMRD = 2 tCK)"),
    // ---- refresh
    tRFC => ("tRFC", Core, "JESD79F Table 11 (tRFC)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD79F Table 11 note 18 (at most eight AUTO REFRESH posted: 9 x tREFI between REF); Refresh Requirements"),
    // ---- self refresh / power down
    tXSNR => ("tXSNR", Core, "JESD79F Table 11 (tXSNR: exit self refresh to a non-READ command), note 29"),
    tXSRD => ("tXSRD", Core, "JESD79F Table 11 (tXSRD = 200 tCK: exit self refresh to READ)"),
    tXP => ("tXP", Core, "JESD79F Functional Description, Power-Down (an executable command one clock after the exit)"),
    tPD_max => ("tPD(max)", Core, "JESD79F Table 11 note 18 (power down is limited by the 9 x tREFI refresh interval)"),
    pd_busy => ("PD(busy)", Core, "JESD79F Table 2 note (CKE not low during a MODE REGISTER SET, a read or write burst)"),
    sr_idle => ("SR(banks idle)", Core, "JESD79F Table 2 (self refresh entry only from all banks idle, with AUTO REFRESH)"),
    dll_lock => ("tDLLK", Core, "JESD79F Functional Description, Extended Mode Register (200 clocks after a DLL reset before any executable command)"),
    // ---- initialization
    init_clock => ("INIT(clock stable)", Core, "JESD79F Functional Description, Initialization (200 us of stable power and clock, then NOP / DESELECT and CKE high)"),
    init_order => ("INIT(order)", Core, "JESD79F Functional Description, Initialization (PRECHARGE ALL, EMRS DLL enable, MRS DLL reset, 200 clocks, PRECHARGE ALL, 2 AUTO REFRESH, MRS)"),
    init_refresh => ("INIT(2 REF)", Core, "JESD79F Functional Description, Initialization (two AUTO REFRESH cycles before the MRS without DLL reset)"),
    init_incomplete => ("INIT(incomplete)", Core, "JESD79F Functional Description, Initialization (command before initialization completes)"),
    init_cke => ("INIT(CKE)", Core, "JESD79F Functional Description, Initialization (CKE high through initialization)"),
    // ---- state and protocol
    state => ("STATE", Core, "JESD79F Table 3 and Table 4 (command not legal in the bank / rank state)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD79F Table 1 (encoding not in the truth table)"),
    x_cmd => ("X(command/address)", Core, "DD4; JESD79F Table 1 (X = H or L, a defined level)"),
    x_clock => ("X(clock)", Core, "DD4; JESD79F Table 2 (CK / CK#)"),
    x_data => ("X(write data)", Core, "DD4; JESD79F Writes (DQ / DM / DQS in a write burst)"),
    mr_reserved => ("MR(reserved)", Core, "JESD79F Figures 4 and 6 (RFU bits, reserved codes, register select)"),
    mr_cl => ("MR(CL)", Core, "JESD79F Figure 4; Table 11 / 12 (CL cells of the speed bin)"),
    // ---- clock
    tCK_abs => ("tCK(abs)", Core, "JESD79F Table 11 (tCK per CL, 12 ns maximum)"),
    tCH_abs => ("tCH(abs)", Core, "JESD79F Table 11 (tCH)"),
    tCL_abs => ("tCL(abs)", Core, "JESD79F Table 11 (tCL)"),
    // ---- command/address pin timing
    tIS => ("tIS", Core, "JESD79F Table 11 (tIS, fast slew rate base value)"),
    tIH => ("tIH", Core, "JESD79F Table 11 (tIH, fast slew rate base value)"),
    tIPW => ("tIPW", Core, "JESD79F Table 11 (tIPW), note 22"),
    // ---- write data / strobe
    tDQSS => ("tDQSS", Core, "JESD79F Table 11 (tDQSS: write command to the first DQS latching transition); Writes (Figures 19-21)"),
    tDSS => ("tDSS", Core, "JESD79F Table 11 (tDSS)"),
    tDSH => ("tDSH", Core, "JESD79F Table 11 (tDSH)"),
    tDQSH => ("tDQSH", Core, "JESD79F Table 11 (tDQSH)"),
    tDQSL => ("tDQSL", Core, "JESD79F Table 11 (tDQSL)"),
    tWPRES => ("tWPRES", Core, "JESD79F Table 11 (tWPRES: DQS low at the write command edge), note 17"),
    tWPRE => ("tWPRE", Core, "JESD79F Table 11 (tWPRE)"),
    tWPST => ("tWPST", Core, "JESD79F Table 11 (tWPST), note 16"),
    wr_strobe => ("WR(strobe)", Core, "JESD79F Writes (DQS edges of a write burst missing or extra)"),
    tDS => ("tDS", Core, "JESD79F Table 11 (tDS) at the reference slew rate"),
    tDH => ("tDH", Core, "JESD79F Table 11 (tDH) at the reference slew rate"),
    tDIPW => ("tDIPW", Core, "JESD79F Table 11 (tDIPW), note 22"),
    // ---- device-produced behaviours (limits produced at a nominal value, tested inside the window)
    tRPRE => ("tRPRE", Produced, "JESD79F Table 11 (tRPRE, notes 28, 33)"),
    tRPST => ("tRPST", Produced, "JESD79F Table 11 (tRPST, note 33)"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A device output timing the model produces at its nominal value (tAC = 0, tDQSCK = 0, ...): not a check.
    DeviceOutput,
    /// Clock-quality bounds on the controller's clock; the per-edge absolute values are checked.
    ClockStatistic,
    /// tREFI values feeding the refresh rules.
    RefreshInterval,
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{ClockStatistic, DeviceOutput, RefreshInterval};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tCKMAX" => Some(ClockStatistic),
        "tCH" => rule(Rule::tCH_abs),
        "tCL" => rule(Rule::tCL_abs),
        "tRFC(min)" => rule(Rule::tRFC),
        "tREFI" => Some(RefreshInterval),
        "tIS(base)" => rule(Rule::tIS),
        "tIH(base)" => rule(Rule::tIH),
        "tDS(base)" => rule(Rule::tDS),
        "tDH(base)" => rule(Rule::tDH),
        "tINIT_CK" => rule(Rule::init_clock),
        "tDLLK" => rule(Rule::dll_lock),
        "tAC" | "tDQSCK" | "tDQSQ" | "tQHS" | "tHZ" | "tLZ" => Some(DeviceOutput),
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
    /// The offending command (Table 1 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank-scoped.
    pub bank: Option<u32>,
    pub detail: String,
    /// JESD79F citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DDR1 {} violated at {} ps (cycle {})", self.rule.name(), self.t_ps, self.cycle)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to BA{b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
