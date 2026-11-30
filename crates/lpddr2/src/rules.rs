// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (docs/design/lpddr2.md LP4): every check the model performs is a named [`Rule`] with its JESD209-2F
//! source, and every `timing.toml` parameter is classified ([`classify_param`]) as a rule, a device-output guarantee, a clock
//! statistic, a configuration value or something a digital model cannot observe.

use std::fmt;

/// Who implements a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Command / bank / data path checks.
    Core,
    /// NVM overlay window (software interface, JESD209-2F 4).
    Overlay,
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
            /// JESD209-2F citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- initialization and clock
    tINIT1 => ("tINIT1", Core, "JESD209-2F 3.4.1 Table 15 (CKE low >= 100 ns after the power ramp)"),
    tINIT2 => ("tINIT2", Core, "JESD209-2F 3.4.1 Table 15 (stable clock >= 5 tCK before the first CKE high)"),
    tINIT3 => ("tINIT3", Core, "JESD209-2F 3.4.1 Table 15 (>= 200 us of NOPs after CKE high before the MRW Reset)"),
    tINIT4 => ("tINIT4", Core, "JESD209-2F 3.4.1 Table 15 (>= 1 us of NOPs after the Reset)"),
    init_order => ("init_order", Core, "JESD209-2F 3.4.1 steps 3-6 (only NOP / MRW Reset before the Reset, only MRR and power down until Device Auto-Initialization completes)"),
    tCKb => ("tCKb", Core, "JESD209-2F 3.4.1 Table 15 (clock period 18..100 ns while Mode Register Reads are issued during boot)"),
    tCK_abs => ("tCK(abs)", Core, "JESD209-2F 12.4 Table 103 (tCK(abs) >= tCK(avg)min + tJIT(per)min), 12.1.8 Table 100"),
    tCH_abs => ("tCH(abs)", Core, "JESD209-2F 12.4 Table 103 (tCH(abs) 0.43..0.57 tCK(avg))"),
    tCL_abs => ("tCL(abs)", Core, "JESD209-2F 12.4 Table 103 (tCL(abs) 0.43..0.57 tCK(avg))"),
    clock_stable => ("clock_stable", Core, "JESD209-2F 5.11 / 5.14 / 5.16 (the clock is stable for 2 tCK before CKE is registered high)"),
    // ---- CKE / CA input timing
    tCKE => ("tCKE", Core, "JESD209-2F 12.4 Table 103 (CKE minimum pulse width 3 tCK)"),
    tISCKE => ("tISCKE", Core, "JESD209-2F 12.4 Table 103 (CKE setup 0.25 tCK; boot 2.5 ns), 5.2.2 Fig 23"),
    tIHCKE => ("tIHCKE", Core, "JESD209-2F 12.4 Table 103 (CKE hold 0.25 tCK; boot 2.5 ns), 5.2.2 Fig 23"),
    tIS => ("tIS", Core, "JESD209-2F 12.4 Table 103 (CA / CS_n setup; boot 1150 ps), 5.2.1 Fig 22"),
    tIH => ("tIH", Core, "JESD209-2F 12.4 Table 103 (CA / CS_n hold; boot 1150 ps), 5.2.1 Fig 22"),
    tIPW => ("tIPW", Core, "JESD209-2F 12.4 Table 103 (CA / CS_n input pulse width 0.40 tCK)"),
    // ---- mode registers, ZQ
    tMRW => ("tMRW", Core, "JESD209-2F 12.4 Table 103 (MRW 5 tCK), 5.13"),
    tMRR => ("tMRR", Core, "JESD209-2F 12.4 Table 103 (MRR 2 tCK), 5.12"),
    MRR_seq => ("MRR_seq", Core, "JESD209-2F 5.12 (MRR >= BL/2 after a read, WL + 1 + BL/2 + RU(tWTR) after a write; bursts are never truncated by MRR)"),
    MRW_seq => ("MRW_seq", Core, "JESD209-2F 5.13.2 (NVM: MRW >= RL + RU(tDQSCKmax) + BL/2 after a read, WL + 1 + BL/2 + RU(tWTR) after a write); 5.12 notes 6-7"),
    mr_state => ("mr_state", Core, "JESD209-2F 5.13.1 / 5.13.2 Table 59 (SDRAM MRW / MRW Reset only with all banks idle; MRR not during a burst)"),
    mr_value => ("mr_value", Core, "JESD209-2F 3.5.1 Tables 17-20 notes 1-4 (reserved values and RFU bits are never written)"),
    RL_WL => ("RL_WL", Core, "JESD209-2F 3.5.1 MR2, 12.4 Table 103 (RL / WL programmed at least the bin's minimum); MR1 nWR >= RU(tWR/tCK)"),
    tZQINIT => ("tZQINIT", Core, "JESD209-2F 5.13.4, 12.4 Table 103 (tZQINIT 1 us)"),
    tZQCL => ("tZQCL", Core, "JESD209-2F 5.13.4, 12.4 Table 103 (tZQCL max(6 tCK, 360 ns))"),
    tZQCS => ("tZQCS", Core, "JESD209-2F 5.13.4, 12.4 Table 103 (tZQCS max(6 tCK, 90 ns))"),
    tZQRESET => ("tZQRESET", Core, "JESD209-2F 5.13.4, 12.4 Table 103 (tZQRESET max(3 tCK, 50 ns))"),
    zq_state => ("zq_state", Core, "JESD209-2F 5.13.4 (S4: ZQ calibration only with all banks idle; CKE high throughout; nothing else during the calibration)"),
    // ---- bank / command sequencing
    bank_state => ("bank_state", Core, "JESD209-2F 5.19 Tables 62/63 and 5.20 Tables 65/66 (command legal in the bank's state)"),
    ap_busy => ("ap_busy", Core, "JESD209-2F 5.19 Table 62 note 10, Tables 51/52 note 3 (no command to a bank with auto precharge in progress; RDA / WRA are not interrupted)"),
    tRCD => ("tRCD", Core, "JESD209-2F 12.4 Table 103 (tRCD Fast/Typ/Slow), 5.1.1"),
    tRPpb => ("tRPpb", Core, "JESD209-2F 12.4 Table 103 (tRPpb), 5.9, Tables 51/52"),
    tRPab => ("tRPab", Core, "JESD209-2F 12.4 Table 103 (tRPab 4-bank / 8-bank), 5.9"),
    tRAS => ("tRAS", Core, "JESD209-2F 12.4 Table 103 (tRAS min), 5.9.1"),
    tRAS_max => ("tRAS(max)", Core, "JESD209-2F 12.4 Table 103 (tRAS max 70 us)"),
    tRC => ("tRC", Core, "JESD209-2F 12.4 Table 103 (tRC = tRAS + tRPab / tRPpb), 5.1.1"),
    tRRD => ("tRRD", Core, "JESD209-2F 12.4 Table 103 (tRRD), 5.1.1, 5.10 Table 53"),
    tFAW => ("tFAW", Core, "JESD209-2F 12.4 Table 103 (tFAW), 5.1.1 Fig 20 (8-bank devices; REFpb counts as an activation)"),
    tCCD => ("tCCD", Core, "JESD209-2F 12.4 Table 103 (tCCD S4 = 2, S2 = 1, NVM = 2), 5.3"),
    tRTP => ("tRTP", Core, "JESD209-2F 5.9.1, Tables 51/52 (read to precharge; read with AP to activate)"),
    tWR => ("tWR", Core, "JESD209-2F 5.9.2, Tables 51/52 (WL + BL/2 + RU(tWR) + 1 write to precharge)"),
    BST_PRE => ("BST_PRE", Core, "JESD209-2F 5.9.3 Tables 51/52 (BST to Precharge: 1 clk for reads, WL + RU(tWR) + 1 for writes)"),
    tWTR => ("tWTR", Core, "JESD209-2F 12.4 Table 103 (tWTR), 5.5 Fig 45 (WL + 1 + BL/2 + RU(tWTR))"),
    tRTW => ("tRTW", Core, "JESD209-2F 5.4 (read to write: RL + RU(tDQSCKmax) + BL/2 + 1 - WL), Tables 51/52"),
    burst_interrupt => ("burst_interrupt", Core, "JESD209-2F 5.4.1 / 5.5.1 (S4 / NVM: only BL8 / BL16 on even clocks, S2 any clock; RDA / WRA never)"),
    bst_state => ("bst_state", Core, "JESD209-2F 5.6 (BST only inside a read / write burst, BL/2 - 1 clocks after it, S4 / NVM on an even clock)"),
    burst_nowrap => ("burst_nowrap", Core, "JESD209-2F 3.5.1 Tables 21/22 (no-wrap BL4 crosses neither the page nor the sub page boundary)"),
    // ---- NVM
    tRP_NVM => ("tRP(NVM)", Core, "JESD209-2F 12.4 Table 103 NVM (tRP = 3 tCK), 5.8"),
    tRCD_NVM => ("tRCD(NVM)", Core, "JESD209-2F 12.4 Table 103 NVM (tRCD, MR21), 5.1.2"),
    tRRD_NVM => ("tRRD(NVM)", Core, "JESD209-2F 12.4 Table 103 NVM (tRRD <= tRCD, note 7), 5.1.2"),
    tRC_NVM => ("tRC(NVM)", Core, "JESD209-2F 12.4 Table 103 NVM (tRC), 5.1.2"),
    tRAS_NVM => ("tRAS(NVM)", Core, "JESD209-2F 12.4 Table 103 NVM (Activate to Preactive)"),
    tWRA => ("tWRA", Core, "JESD209-2F 5.8.2, 12.4 Table 103 NVM (WL + BL/2 + 1 + RU(tWRA) write to activate)"),
    RD_ACT => ("RD_ACT", Core, "JESD209-2F 5.8.1 (NVM: Activate >= BL/2 after a read)"),
    nvm_state => ("nvm_state", Core, "JESD209-2F 5.20 Tables 65/66 (NVM: READ / WRITE need an active row buffer, tRCD after Activate, none after Preactive until tRP)"),
    // ---- refresh
    tRFCab => ("tRFCab", Core, "JESD209-2F 5.10 Table 53, 12.3 Tables 101/102 (tRFCab)"),
    tRFCpb => ("tRFCpb", Core, "JESD209-2F 5.10 Table 53, 12.3 Tables 101/102 (tRFCpb)"),
    tREFW => ("tREFW", Core, "JESD209-2F 5.10.1 (R refresh commands in any rolling tREFW; MR4 multiplier; R* with self refresh), 12.3 Tables 101/102"),
    tREFBW => ("tREFBW", Core, "JESD209-2F 5.10.1 (no more than 8 REFab in any rolling tREFBW = 4 x 8 x tRFCab)"),
    refpb_bank => ("refpb_bank", Core, "JESD209-2F 5.10 (REFpb needs the round-robin bank idle; 8-bank devices only)"),
    sr_reentry_refresh => ("sr_reentry_refresh", Core, "JESD209-2F 5.11 (a refresh between self refresh exit and the next entry)"),
    // ---- power states
    tXP => ("tXP", Core, "JESD209-2F 12.4 Table 103 (exit power down to the next valid command), 5.14"),
    tXSR => ("tXSR", Core, "JESD209-2F 12.4 Table 103 (tXSR = tRFCab + 10 ns), 5.11"),
    tCKESR => ("tCKESR", Core, "JESD209-2F 12.4 Table 103 (CKE low during self refresh max(3 tCK, 15 ns)), 5.11"),
    tDPD => ("tDPD", Core, "JESD209-2F 12.4 Table 103 (minimum deep power-down time 500 us), 5.15"),
    sr_entry => ("sr_entry", Core, "JESD209-2F 5.11 (self refresh entry: all banks idle, no operation in progress)"),
    dpd_entry => ("dpd_entry", Core, "JESD209-2F 5.15 (deep power-down entry: all banks idle, no activity on the data bus)"),
    pd_nop => ("pd_nop", Core, "JESD209-2F 5.14 / 5.11 / 5.15 (a NOP follows a power-down / self refresh / deep power-down entry)"),
    pd_entry => ("pd_entry", Core, "JESD209-2F 5.14 Figs 95-104 (CKE low only after read / write / MRR / MRW completion)"),
    pd_exit_cs => ("pd_exit_cs", Core, "JESD209-2F 5.14 (CS_n high with CKE high on power-down exit); 5.17 (commands only after tXP)"),
    // ---- data path
    tDQSS => ("tDQSS", Core, "JESD209-2F 12.4 Table 103 (first DQS latching edge 0.75..1.25 tCK after WL), 5.5"),
    tDQSH => ("tDQSH", Core, "JESD209-2F 12.4 Table 103 (DQS input high pulse >= 0.4 tCK)"),
    tDQSL => ("tDQSL", Core, "JESD209-2F 12.4 Table 103 (DQS input low pulse >= 0.4 tCK)"),
    tDSS => ("tDSS", Core, "JESD209-2F 12.4 Table 103 (DQS falling edge to CK setup >= 0.2 tCK), 5.5 Fig 42"),
    tDSH => ("tDSH", Core, "JESD209-2F 12.4 Table 103 (DQS falling edge hold from CK >= 0.2 tCK), 5.5 Fig 42"),
    tWPRE => ("tWPRE", Core, "JESD209-2F 12.4 Table 103 (write preamble >= 0.35 tCK)"),
    tWPST => ("tWPST", Core, "JESD209-2F 12.4 Table 103 (write postamble >= 0.4 tCK)"),
    tDS => ("tDS", Core, "JESD209-2F 12.4 Table 103 (DQ / DM setup to DQS), 5.5 Fig 41"),
    tDH => ("tDH", Core, "JESD209-2F 12.4 Table 103 (DQ / DM hold from DQS), 5.5 Fig 41"),
    tDIPW => ("tDIPW", Core, "JESD209-2F 12.4 Table 103 (DQ / DM input pulse width 0.35 tCK)"),
    x_on_pin => ("x_on_pin", Core, "docs/design/lpddr2.md LP3 (X / Z on a sampled CA, CS_n, CKE, DQ, DM or DQS pin is a protocol error)"),
    // ---- NVM overlay window
    ow_busy => ("ow_busy", Overlay, "JESD209-2F 4.7 (overlay window busy: only Suspend and Abort may be written; commands only when DRB = 1)"),
    ow_command => ("ow_command", Overlay, "JESD209-2F 4.3 Table 35, 4.1.1.5 (Command Execute = 0x0001 only, valid command codes, command sequence errors set SR.4 / SR.5)"),
    ow_state => ("ow_state", Overlay, "JESD209-2F 4.7 (overlay window register accesses need the window enabled; reserved registers are written 0)"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by the named rule.
    Rule(Rule),
    /// A guarantee of the device's outputs (the model produces it; the shell may delay the outputs).
    DeviceOutput,
    /// A clock statistic (jitter, average period / duty) the digital model cannot judge cycle by cycle.
    ClockStatistic,
    /// A speed-bin latency (RL / WL), applied by the mode registers (`RL_WL`).
    Latency,
    /// A vendor / configuration value (`Options`).
    Config,
    /// Temperature de-rating of core timings (applied by the checker from MR4).
    Derating,
    /// Supply ramps: not pins.
    NotObservable(&'static str),
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the catalogue test fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{ClockStatistic, Config, DeviceOutput, Derating, Latency, NotObservable};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tINIT0" | "tPOFF" => Some(NotObservable("power supply ramp times: supplies are not pins")),
        "tINIT5" => Some(DeviceOutput),
        "tCK(avg)" | "tCH(avg)" | "tCL(avg)" | "tJIT(per)" | "tJIT(cc)" | "tJIT(duty)" | "tERR(nper)" => Some(ClockStatistic),
        n if n.starts_with("tERR(") => Some(ClockStatistic),
        "tDQSCK" | "tDQSCKDS" | "tDQSCKDM" | "tDQSCKDL" | "tDQSQ" | "tQHS" | "tQSH" | "tQSL" | "tQHP" | "tQH" | "tRPRE"
        | "tRPST" | "tLZ(DQS)" | "tLZ(DQ)" | "tHZ(DQS)" | "tHZ(DQ)" | "tDQSCKb" | "tDQSQb" | "tQHSb" | "tDQSCK(derated)" => {
            Some(DeviceOutput)
        }
        "tISCKEb" => rule(Rule::tISCKE),
        "tIHCKEb" => rule(Rule::tIHCKE),
        "tISb" => rule(Rule::tIS),
        "tIHb" => rule(Rule::tIH),
        "RL(SDRAM)" | "WL(SDRAM)" | "RL(NVM)" | "WL(NVM)" => Some(Latency),
        "tRCDMIN" => Some(Config),
        "tDERATE(SDRAM)" | "tNVMDERATING" => Some(Derating),
        n if n.starts_with("tRCD(") && matches!(&n[5..], "Fast)" | "Typ)" | "Slow)") => rule(Rule::tRCD),
        n if n.starts_with("tRPpb(") => rule(Rule::tRPpb),
        n if n.starts_with("tRPab4(") || n.starts_with("tRPab8(") => rule(Rule::tRPab),
        "tCCD(S4)" | "tCCD(S2)" | "tCCD(NVM)" => rule(Rule::tCCD),
        "tWTR(NVM)" => rule(Rule::tWTR),
        "tXP(NVM)" => rule(Rule::tXP),
        n => Rule::by_name(n).map(ParamUse::Rule),
    }
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Simulation time in ps.
    pub t_ps: u64,
    /// The clock (rising edge) index.
    pub cycle: u64,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} violated at {} ps (cycle {}): {} [{}]", self.rule.name(), self.t_ps, self.cycle, self.msg, self.rule.src())
    }
}
