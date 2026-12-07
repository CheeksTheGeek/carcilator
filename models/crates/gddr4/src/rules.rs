// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (GD6): every check the model performs is a named [`Rule`] with its 3.11.5.8 R16.01 source and the basis of its limit
//! (`Spec`: printed or stated by the standard; `Formula`: follows from a stated formula; `Defined`: the standard names the parameter but gives
//! no value, defined here). [`classify_param`] maps every docs/ref/gddr4/timing.toml parameter to a rule or to "produced" / "note" (the
//! catalogue gate: no parameter is left unclassified).

use std::fmt;

/// Basis of a rule's limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    Spec,
    Formula,
    Defined,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $basis:ident, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            /// The printed parameter name or the rule label.
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn basis(self) -> Basis { match self { $(Rule::$id => Basis::$basis),* } }
            /// 3.11.5.8 R16.01 citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing
    tRCDRD => ("tRCDRD", Defined, "s9.2 Table 21 (tRCDRD, no value printed); s6.4"),
    tRCDWR => ("tRCDWR", Defined, "s9.2 Table 21 (tRCDWR, no value printed); s6.4"),
    tRP => ("tRP", Defined, "s9.2 Table 21 (tRP); s6.10, s6.4"),
    tRAS => ("tRAS", Defined, "s9.2 Table 21 (tRAS), note 34; s4.3.1 (EMR2 RAS)"),
    tRC => ("tRC", Defined, "s9.2 Table 21 (tRC); s6.4"),
    tRRD => ("tRRD", Defined, "s9.2 Table 21 (tRRD); s6.4 Figure 9"),
    tFAW => ("tFAW", Defined, "s9.2 Table 21 (tFAW); s6.6 (no more than 4 banks activated in a rolling tFAW; eight-bank devices)"),
    tCCD => ("tCCD", Spec, "s6.7, s6.9 (a new READ / WRITE at least 4 cycles after the first), Table 10 (BL/2)"),
    tRTP => ("tRTP", Spec, "s6.7 (a PRECHARGE has the same 4-cycle restriction as a new READ), Table 9 note 3a"),
    tWR => ("tWR", Defined, "s9.2 Table 21 (tWR); s6.9, Table 9 note 3a (tWR measured from the last data)"),
    tWTR => ("tWTR", Spec, "s9.2 Table 21 (tWTR); Figure 18 notes 3 and 7; Table 10 (WL + BL/2 tCK + tWTR)"),
    tRTW => ("tRTW", Formula, "s6.7 (WRITE after READ once the bus has turned around); Table 10 (CL + BL/2 + 1 - WL)"),
    tDAL => ("tDAL", Formula, "s9.2 Table 21 (tDAL: auto precharge write recovery + precharge time); s6.11, Table 9 note 3a"),
    // ---- mode register set
    tMRD => ("tMRD", Defined, "s6.3, s4.1 (tMRD before any subsequent operation); s9.2 Table 21 (tMRD)"),
    tDL => ("tDL", Defined, "s4.2.4, s6.8, s7.3.2 steps 6a-6b; s9.2 Table 21 (tDL)"),
    // ---- refresh / self refresh / power down
    tRFC => ("tRFC", Defined, "s6.12 Figure 20; s9.2 Table 21 (tRFC); Table 8 note 5"),
    tREFC => ("tREFC", Defined, "s6.12 (average periodic interval tREFI); s5.1 Table 4; s9.2 Table 21 (tREFC)"),
    tXSNR => ("tXSNR", Defined, "s6.13 Figure 22; s9.2 Table 21 (tXSNR)"),
    tXSRD => ("tXSRD", Defined, "s6.13 Figure 22; s9.2 Table 21 (tXSRD)"),
    tCKE => ("tCKE", Defined, "s6.14 Figures 22, 23 note 1; s9.2 Table 21 (tCKE)"),
    tPDIX => ("tPDIX", Defined, "s6.14 (a valid command tPDEX cycles after the exit); s9.2 Table 21 (tPDIX)"),
    CKE_access => ("CKE(access)", Spec, "s6.14 (CKE# must be low from a READ / WRITE until the burst completes: postamble satisfied)"),
    CKE_entry => ("CKE(entry)", Spec, "s6.14 Table 7 (power-down / self-refresh entry only with NOP / DESELECT / AUTO REFRESH at the registering edge)"),
    CKE_exit => ("CKE(exit)", Spec, "s6.13, s6.14 Tables 5 and 7 (exit with NOP or DESELECT)"),
    SRE_state => ("SRE(state)", Spec, "s6.13 Figure 22 note 1 (all banks idle prior to entering self refresh)"),
    // ---- clock
    tCK => ("tCK", Spec, "s9.2 Table 21 (tCK DLL on <= 2.0 ns, DLL off 6.0-20.0 ns), notes 9, 10, 32"),
    tCH => ("tCH", Defined, "s9.2 Table 21 (tCH, tCK units), note 30"),
    tCL => ("tCL", Defined, "s9.2 Table 21 (tCL, tCK units), note 30"),
    FREQ => ("FREQ", Spec, "s7.3 (clock frequency change: banks idle, only NOP / DESELECT / AREF, DLL reset and tDL afterwards)"),
    X_clock => ("X(clock)", Spec, "GD5; s2.2 (differential clock CK / CK#)"),
    // ---- command / address pins
    tIS => ("tIS", Defined, "s9.2 Table 21 (tIS), note 17"),
    tIH => ("tIH", Defined, "s9.2 Table 21 (tIH), note 17"),
    tIPW => ("tIPW", Defined, "s9.2 Table 21 (tIPW), note 42"),
    CMD_cycle2 => ("CMD(cycle 2)", Spec, "s5.1 (it is prohibited to issue any other command at the second clock cycle of a command)"),
    CMD_reserved => ("CMD(reserved)", Spec, "s5.2 Table 5 (CS# low, RAS# high, CAS# high, WE# low is not a command)"),
    X_command => ("X(command)", Spec, "GD5; s5.2 Table 5 (defined levels on CS#, RAS#, CAS#, WE#, CKE# and the used address pins)"),
    ADDR_a20 => ("ADDR(A2:A0)", Spec, "s4.1.1 (the start address is a multiple of 8: A2-A0 must be set to zero)"),
    ADDR_range => ("ADDR(range)", Spec, "s5.1 Table 4 (row and column address ranges of the configuration)"),
    STATE => ("STATE", Spec, "s6.14 Tables 8 and 9 (command not legal in the bank / device state)"),
    DTD_state => ("DTD(state)", Spec, "s5.2 Table 5 note 8 (DATA TERMINATOR DISABLE cannot be used during power-down or self refresh)"),
    // ---- mode registers
    MR_select => ("MR(select)", Spec, "s5.2 Table 5 note 2 (BA2:BA0 other than 000, 001, 010, 011 are reserved)"),
    MR_reserved => ("MR(reserved)", Spec, "s4.1-4.4 (RFU bits must be programmed to 0; reserved states should not be used)"),
    MR_cl => ("MR(CL)", Defined, "s4.1.2 (CAS latency 7-22); the bin's CL(min) is defined here"),
    MR_wl => ("MR(WL)", Spec, "s4.1.3 (WL 1-7; code 000 reserved)"),
    MR_wr => ("MR(WR)", Spec, "s4.1.4 (WR >= RU{tWR/tCK})"),
    MR_ras => ("MR(RAS)", Spec, "s4.3.1 (RAS >= RU{tRAS/tCK})"),
    MR_lpterm => ("MR(LPTERM)", Spec, "s8.4 (LPTERM can only be enabled when DQ termination is ZQ/2 or ZQ/4)"),
    tWL => ("tWL", Spec, "s9.2 Table 21 note 41 (WL x tCK >= 2 ns for WL 1-2; >= 5 ns for the large latencies 6 and 7)"),
    // ---- initialization
    INIT_reset => ("INIT(reset)", Spec, "s3 step 6 (RESET held low for a minimum of 200 us)"),
    INIT_wait => ("INIT(wait)", Spec, "s3 step 9 (at least 200 us referenced from the beginning of tATS)"),
    INIT_order => ("INIT(order)", Spec, "s3 steps 10-14 (NOPs, PRECHARGE ALL, MRS x4, two AUTO REFRESH)"),
    INIT_incomplete => ("INIT(incomplete)", Spec, "s3 step 14 (ready for operation after tRFC of the second AUTO REFRESH and tDL)"),
    INIT_termination => ("INIT(termination)", Spec, "s3 Table 1 (CKE# low with A0 low is RFU)"),
    tATS => ("tATS", Defined, "s3 step 7, Figure 2; s9.2 Table 21 (tATS)"),
    tATH => ("tATH", Defined, "s3 step 7, Figure 2; s9.2 Table 21 (tATH)"),
    // ---- data path
    tDQSS => ("tDQSS", Spec, "s6.9 (first valid WDQS edge at the write latency +-0.25 CK); s9.2 Table 21 (tDQSS)"),
    tWPRE => ("tWPRE", Spec, "s4.2.3, s6.9 (write preamble of the programmed 1-5 tCK); s9.2 Table 21 (tWPRE)"),
    tWPST => ("tWPST", Defined, "s6.9 (the postamble must be driven high by the controller); s9.2 Table 21 (tWPST), note 35"),
    tDQSH => ("tDQSH", Defined, "s9.2 Table 21 (tDQSH); Figure 17"),
    tDQSL => ("tDQSL", Defined, "s9.2 Table 21 (tDQSL); Figure 17"),
    tDSS => ("tDSS", Defined, "s9.2 Table 21 (tDSS)"),
    tDSH => ("tDSH", Defined, "s9.2 Table 21 (tDSH)"),
    tDS => ("tDS", Defined, "s9.2 Table 21 (tDS), note 26, 31; Figure 17"),
    tDH => ("tDH", Defined, "s9.2 Table 21 (tDH), note 26, 31; Figure 17"),
    X_data => ("X(write data)", Spec, "GD5; s6.9 (DQ, DM and the DBI flag in a write burst)"),
    VID_access => ("VID(access)", Defined, "s12.1 (the DQ bus is driven with the vendor ID / PERR_INFO until the MRS that clears EMR A11)"),
    // ---- scan
    tSCK => ("tSCK", Spec, "s12.3.1 Table 36"),
    tSES => ("tSES", Spec, "s12.3.1 Table 36, note 2"),
    tSEH => ("tSEH", Spec, "s12.3.1 Table 36"),
    tSCS => ("tSCS", Spec, "s12.3.1 Table 36"),
    tSCH => ("tSCH", Spec, "s12.3.1 Table 36"),
    tSDS => ("tSDS", Spec, "s12.3.1 Table 36"),
    tSDH => ("tSDH", Spec, "s12.3.1 Table 36"),
}

/// What a timing.toml parameter is to the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Checked by this rule (or these, when several rules share a row).
    Checked(&'static [Rule]),
    /// A device output characteristic the model produces (tested by the output tests), not a check.
    Produced,
    /// Recorded, not checked.
    Note(&'static str),
}

/// Classify a timing.toml parameter id.
pub fn classify_param(id: &str) -> Class {
    use Class::*;
    match id {
        "tCK_on" | "tCK_off" | "tJIT" => Checked(&[Rule::tCK]),
        "tCH" => Checked(&[Rule::tCH]),
        "tCL" => Checked(&[Rule::tCL]),
        "tRCDRD" => Checked(&[Rule::tRCDRD]),
        "tRCDWR" => Checked(&[Rule::tRCDWR]),
        "tRP" => Checked(&[Rule::tRP]),
        "tRAS" => Checked(&[Rule::tRAS, Rule::MR_ras]),
        "tRC" => Checked(&[Rule::tRC]),
        "tRRD" => Checked(&[Rule::tRRD]),
        "tFAW" => Checked(&[Rule::tFAW]),
        "tCCD" => Checked(&[Rule::tCCD]),
        "tRTP" => Checked(&[Rule::tRTP]),
        "tWR" => Checked(&[Rule::tWR, Rule::MR_wr]),
        "tWTR" => Checked(&[Rule::tWTR]),
        "tDAL" => Checked(&[Rule::tDAL]),
        "tMRD" => Checked(&[Rule::tMRD]),
        "tRFC" => Checked(&[Rule::tRFC]),
        "tREFC" | "tREFI_4K" | "tREFI_8K" | "tREFI_16K" => Checked(&[Rule::tREFC]),
        "tRET" => Note(
            "the 32 ms whole-array refresh period of Table 4 is met through the tREFC rule (9 x tREFI); retention is not simulated",
        ),
        "tXSNR" => Checked(&[Rule::tXSNR]),
        "tXSRD" => Checked(&[Rule::tXSRD]),
        "tCKE" => Checked(&[Rule::tCKE]),
        "tPDIX" => Checked(&[Rule::tPDIX]),
        "tDL" => Checked(&[Rule::tDL]),
        "tSRE_NOP" => Note("subsumed by tCKE (>= 3 clocks of CKE# high)"),
        "tCMD" => Checked(&[Rule::CMD_cycle2]),
        "tWL" | "tWL_big" => Checked(&[Rule::tWL]),
        "tDQSS" => Checked(&[Rule::tDQSS]),
        "tWPRE" => Checked(&[Rule::tWPRE]),
        "tWPST" => Checked(&[Rule::tWPST]),
        "tDQSH" => Checked(&[Rule::tDQSH]),
        "tDQSL" => Checked(&[Rule::tDQSL]),
        "tDSS" => Checked(&[Rule::tDSS]),
        "tDSH" => Checked(&[Rule::tDSH]),
        "tDS" => Checked(&[Rule::tDS]),
        "tDH" => Checked(&[Rule::tDH]),
        "tWPRES" => {
            Note("no minimum is printed and the maximum is not a device limit (Table 21 note 20)")
        }
        "tIS" => Checked(&[Rule::tIS]),
        "tIH" => Checked(&[Rule::tIH]),
        "tIPW" => Checked(&[Rule::tIPW]),
        "tATS" => Checked(&[Rule::tATS]),
        "tATH" => Checked(&[Rule::tATH]),
        "tRPRE" | "tRPST" | "tWRIDON" | "tWRIDOFF" | "tPD" | "tAC_off" | "tAC" | "tDQSCK"
        | "tDQSQ" | "tQH" | "tQHS" | "tHP" | "tHZ" | "tLZ" | "tSAC" | "tSOH" => Produced,
        "tPWR_RESET" => Checked(&[Rule::INIT_reset]),
        "tPWR_CKE" => Checked(&[Rule::INIT_wait]),
        "tZQCAL" => {
            Note("fewer than 350 clocks do not violate; optimal impedance is not guaranteed (s8.1)")
        }
        "tSCK" => Checked(&[Rule::tSCK]),
        "tSES" => Checked(&[Rule::tSES]),
        "tSEH" => Checked(&[Rule::tSEH]),
        "tSCS" => Checked(&[Rule::tSCS]),
        "tSCH" => Checked(&[Rule::tSCH]),
        "tSDS" => Checked(&[Rule::tSDS]),
        "tSDH" => Checked(&[Rule::tSDH]),
        _ => panic!("gddr4: timing parameter `{id}` is not classified"),
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Simulation time of the offending event, ps.
    pub t_ps: u64,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} violated at {} ps: {} [{}]",
            self.rule.name(),
            self.t_ps,
            self.msg,
            self.rule.src()
        )
    }
}
