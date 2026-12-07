// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (LP5): every check the model performs is a named [`Rule`] with its JESD209B source, and every `timing.toml`
//! parameter is classified ([`classify_param`]) as a checked rule or a device-output / retention guarantee the model produces.
//! Sources marked "defined here" are choices the standard does not make (docs/ref/lpddr1/features.md).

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
            /// JESD209B citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing
    tRCD => ("tRCD", "JESD209B §7 Table 14 (tRCD, notes 24-25); §5.4 Figure 15"),
    tRP => ("tRP", "JESD209B §7 Table 14 (tRP, notes 24-25); §5.7; §5.5.4"),
    tRAS => ("tRAS", "JESD209B §7 Table 14 (tRAS min); §5.5.4 Figure 24 note 5"),
    tRAS_max => ("tRAS(max)", "JESD209B §7 Table 14 (tRAS max 70,000 ns)"),
    tRC => ("tRC", "JESD209B §7 Table 14 (tRC = tRAS + tRP); §5.4"),
    tRRD => ("tRRD", "JESD209B §7 Table 14 (tRRD); §5.4 Figure 15"),
    tWR => ("tWR", "JESD209B §7 Table 14 (tWR); §5.6.3 Figures 34-35"),
    tDAL => ("tDAL", "JESD209B §7 Table 14 (tDAL, note 26); §5.8"),
    tWTR => ("tWTR", "JESD209B §7 Table 14 (tWTR); §5.6.2 Figures 32-33"),
    tRTW => ("RD->WR", "JESD209B §5.5.3 Figure 23; §4 Table 8 note 13, Table 9 note 10 (defined here: WRITE at or after the edge following the last data-out edge)"),
    tMRD => ("tMRD", "JESD209B §7 Table 14 (tMRD); §5.3 Figure 13; §4 Table 8 note 9"),
    tRFC => ("tRFC", "JESD209B §7 Table 14 (tRFC); §5.10 Figure 39; §4 Table 8 note 9"),
    // ---- refresh, self refresh, power down
    tREFI_max => ("tREFI(max)", "JESD209B §7 Table 14 note 30 (max interval 8 x tREFI), Table 2; §5.9; §3.2.4 (x0.25 at 85 degC)"),
    tSR_min => ("tSR(min)", "JESD209B §5.11 (minimum time in self refresh is tRFC)"),
    tXSR => ("tXSR", "JESD209B §7 Table 14 (tXSR, note 27); §5.11 Figure 40; §4 Table 7 note 7 (defined here: measured from the CKE rising transition)"),
    tXSR_clk => ("tXSR(clocks)", "JESD209B §7 Table 14 note 27 (two clock pulses during tXSR); §4 Table 7 note 10"),
    tXP => ("tXP", "JESD209B §7 Table 14 (tXP, note 28); §5.12 Figure 41; §4 Table 7 note 6"),
    tCKE => ("tCKE", "JESD209B §7 Table 14 (tCKE, CKE high and low pulse width); §5.12"),
    CKE_exit => ("CKE(exit command)", "JESD209B §4 Table 7 (exit with NOP or DESELECT)"),
    CKE_clock => ("CKE(clock)", "JESD209B §5.11 (clock stable before CKE high), §5.13 (defined here: a CK rising edge within tCK(max) before CKE rises)"),
    PD_entry => ("PD(entry)", "JESD209B §5.12 (no accesses in progress), Figure 41 (all banks idle and tRP met for precharge power-down); defined here: no burst, refresh, mode register load or bank transition in progress"),
    SR_entry => ("SR(entry)", "JESD209B §4 Table 5 note 9, Table 7 (all banks precharged for AUTO REFRESH / SELF REFRESH), §5.11"),
    DPD_entry => ("DPD(entry)", "JESD209B §5.13 (all banks idle, no activity on the data bus); §4 Table 5 note 5"),
    tcsr_range => ("TCSR(range)", "JESD209B §3.2.2.2 Figure 7 (TCSR max temperature), §5.11 (defined here: device temperature above the programmed maximum in self refresh loses the array)"),
    tDPD => ("tDPD(exit)", "JESD209B §5.13 (CKE high after the clock is stable, NOP for at least 200 us); Figure 42 note 3"),
    // ---- initialization
    tINIT => ("tINIT", "JESD209B §3.1 step 3 (200 us of valid clocks with NOP or DESELECT before any command); defined here: counted from the first CK rising edge with CKE high"),
    init_seq => ("INIT(sequence)", "JESD209B §3.1 steps 4-10 (PRECHARGE ALL first; AUTO REFRESH and the register loads after it)"),
    init_incomplete => ("INIT(incomplete)", "JESD209B §3.1 steps 4-11 (two AUTO REFRESH and both registers before any other command)"),
    init_cke => ("INIT(CKE)", "JESD209B §3.1 step 1 (CKE held high); clock stop and power modes are not available until initialization is done"),
    // ---- state and protocol
    state => ("STATE", "JESD209B §4 Tables 8-9 (command not legal in the bank state); §5.4-5.8"),
    cmd_illegal => ("CMD(illegal)", "JESD209B §4 Table 5 note 1, note 10 (encoding not in the truth tables)"),
    x_cmd => ("X(command/address)", "LP4; JESD209B §4 Table 5 (defined pin levels)"),
    x_clock => ("X(clock)", "LP4; JESD209B §2.2 Table 3 (CK/CK#)"),
    x_data => ("X(write data)", "LP4; JESD209B §5.6 (DQ/DM/DQS in a write burst)"),
    wr_strobe => ("WR(strobe)", "JESD209B §5.6 (one DQS rising and falling edge per data pair of the burst)"),
    mr_reserved => ("MR(reserved)", "JESD209B §3.2.1 Figure 6, §3.2.2 Figure 7 (reserved codes, RFU bits); JESD209A-1 Figure 1 (1.2 V I/O)"),
    mr_cl => ("MR(CL)", "JESD209B §3.2.1.3, §7 Table 14 (tCK rows: CL = 4 has no clock window below LPDDR370)"),
    opt_feature => ("OPT(feature)", "JESD209B §2.1, §3.2.1.1, §3.2.1.3, §3.2.2, §3.2.3, §3.2.4 (optional features)"),
    bst_use => ("BST(use)", "JESD209B §4 Table 5 notes 4-5, §5.5.5 (read bursts without auto precharge only); defined here: legal one clock to BL/2 clocks after the READ"),
    ap_access => ("AP(access)", "JESD209B §4 Table 9 note 5 (only ACTIVE and PRECHARGE to other banks in the access period of an auto-precharge command); Table 8 note 5"),
    srr_seq => ("SRR(sequence)", "JESD209B §3.2.3 (all banks closed, tSRR, READ, only NOP/DESELECT in between, BL = 2); Figure 9"),
    // ---- clock
    tCK => ("tCK", "JESD209B §7 Table 14 (tCK per CL); note 12 (frequency may change only in clock stop, power-down or self refresh)"),
    tCH => ("tCH", "JESD209B §7 Table 14 (tCH)"),
    tCL => ("tCL", "JESD209B §7 Table 14 (tCL)"),
    ck_stop => ("CK(stop)", "JESD209B §5.14 (clock stop conditions), §7 Table 14 (tCK max 100 ns, defined here)"),
    ck_restart => ("CK(restart)", "JESD209B §5.14 (at least one NOP before the next access command after a clock restart)"),
    // ---- input timing
    tIS => ("tIS", "JESD209B §7 Table 14 (tIS fast/slow slew)"),
    tIH => ("tIH", "JESD209B §7 Table 14 (tIH fast/slow slew)"),
    tIPW => ("tIPW", "JESD209B §7 Table 14 (tIPW)"),
    // ---- write strobe and data timing
    tDQSS => ("tDQSS", "JESD209B §7 Table 14 (tDQSS 0.75-1.25 tCK); §5.6 Figure 27"),
    tDQSH => ("tDQSH", "JESD209B §7 Table 14 (tDQSH)"),
    tDQSL => ("tDQSL", "JESD209B §7 Table 14 (tDQSL)"),
    tDSS => ("tDSS", "JESD209B §7 Table 14 (tDSS); §5.6 Figure 27"),
    tDSH => ("tDSH", "JESD209B §7 Table 14 (tDSH); §5.6 Figure 27"),
    tWPRES => ("tWPRES", "JESD209B §7 Table 14 (tWPRES 0 ns, note 21)"),
    tWPRE => ("tWPRE", "JESD209B §7 Table 14 (tWPRE); §5.6"),
    tWPST => ("tWPST", "JESD209B §7 Table 14 (tWPST min; the maximum is not a device limit, note 22); §5.6"),
    tDS => ("tDS", "JESD209B §7 Table 14 (tDS fast/slow slew)"),
    tDH => ("tDH", "JESD209B §7 Table 14 (tDH fast/slow slew)"),
    tDIPW => ("tDIPW", "JESD209B §7 Table 14 (tDIPW)"),
    // ---- SRR timing
    tSRR => ("tSRR", "JESD209B §7 Table 14 (tSRR); §3.2.3 Figure 9"),
    tSRC => ("tSRC", "JESD209B §7 Table 14 (tSRC = CL + 1); §3.2.3 Figure 9"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A device output the model produces at its nominal value (tAC, tDQSCK, tLZ, tHZ, tDQSQ, tQH, tQHS, tRPRE, tRPST, tHP, tTQ): not a check.
    DeviceOutput,
    /// Retention: bounded by the checked refresh interval rule (`tREFI(max)`); the refresh row counter is internal.
    Retention(Rule),
}

/// Classify every `timing.toml` parameter name (`None` = unknown: the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    Some(match name {
        "tAC" | "tDQSCK" | "tHP" | "tLZ" | "tHZ" | "tDQSQ" | "tQH" | "tQHS" | "tRPRE" | "tRPST" | "tTQ" => ParamUse::DeviceOutput,
        "tREF" | "tREFI" => ParamUse::Retention(Rule::tREFI_max),
        "tINIT" => ParamUse::Rule(Rule::tINIT),
        n => ParamUse::Rule(Rule::by_name(n)?),
    })
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Time of the offending event (ps).
    pub t_ps: u64,
    /// CK rising-edge index of the offending event.
    pub cycle: u64,
    /// The offending command (Table 5 name), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank-scoped.
    pub bank: Option<u32>,
    pub detail: String,
    /// JESD209B citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LPDDR1 {} violated at {} ps (cycle {})", self.rule.name(), self.t_ps, self.cycle)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to BA{b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
