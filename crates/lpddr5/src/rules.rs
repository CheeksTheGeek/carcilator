// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD209-5C source, and every `timing.toml` parameter is
//! classified ([`classify_param`]) as a checked rule, a derived limit (implied by other rules), a device-output guarantee the model produces,
//! a clock statistic, a latency term, a refresh interval, or an item that is not simulated (with the reason). Rule names use only
//! `[A-Za-z0-9_()]` so the E2E negative-run grep can match them.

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
            /// JESD209-5C citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing (core AC timing, §8.2 Tables 340-346, §9)
    tRCD => ("tRCD", "JESD209-5C §9.2 Table 381 note 2 / §9.3 Table 396 note 2 (ACT-2 to RD / MWR); §8.2 Tables 340-346 (ACTIVE row)"),
    tRCD_WR => ("tRCD_WR", "JESD209-5C §9.3 Table 396 note 1 (ACT-2 to WR; LPDDR5 prints one tRCD, Table 381)"),
    tRPpb => ("tRPpb", "JESD209-5C §9.2 Table 381 (single bank precharge); §8.2 Tables 340-346 (PRECHARGE to ACTIVE)"),
    tRPab => ("tRPab", "JESD209-5C §9.2 Table 381 (all bank precharge); §8.2 Tables 340-346"),
    tRAS => ("tRAS", "JESD209-5C §9.2 Table 381 / §9.3 Table 396 (tRAS min); §8.2 Tables 340-346 (ACTIVE to PRECHARGE)"),
    tRAS_max => ("tRAS_max", "JESD209-5C §9.2 Table 381 (tRAS max = min(9 x tREFI x refresh rate, 70.2 us))"),
    tRRD => ("tRRD", "JESD209-5C §9.2 Table 381 / Table 383; §8.2 Tables 341-346 (ACTIVE to ACTIVE, different bank)"),
    tFAW => ("tFAW", "JESD209-5C §7.3.1.1; §9.2 Table 381 (four activates or per-bank refreshes in a rolling window)"),
    tWR => ("tWR", "JESD209-5C §9.2 Table 381; §8.2 Tables 340-346 (WRITE to PRECHARGE: WL + BL/n + 1 + RU(tWR/tCK)); §7.4.8.3"),
    tRBTP => ("tRBTP", "JESD209-5C §7.4.4 Table 221; §8.2 Tables 340-346 (READ to PRECHARGE: BL/n + 1 + RU(tRBTP/tCK))"),
    tWTR_S => ("tWTR_S", "JESD209-5C §9.2 Table 381; §8.2 Table 342 (WRITE to READ, different bank group)"),
    tWTR_L => ("tWTR_L", "JESD209-5C §9.2 Table 381; §8.2 Tables 340-341 (WRITE to READ, same bank group)"),
    tWTR => ("tWTR", "JESD209-5C §9.2 Tables 382/383; §8.2 Tables 343-346 (WRITE to READ in 16B / 8B mode)"),
    tPPD => ("tPPD", "JESD209-5C §9.2 Table 381; §8.2 Tables 340-346 (PRECHARGE to PRECHARGE: 2 nCK)"),
    tCCD => ("tCCD", "JESD209-5C §8.1 Table 339 (BL/n column to column); §8.2 Tables 340-346 (READ to READ, WRITE to WRITE)"),
    tCCDMW => ("tCCDMW", "JESD209-5C §7.4.9 Table 231 (MASK WRITE to MASK WRITE / WRITE)"),
    tRTW => ("tRTW", "JESD209-5C §8.2.2.1 Tables 347-349 (READ to WRITE: RL + BL/n + RU(tWCK2DQO(max)/tCK) - WL, plus the ODT / RDQS / DFE terms)"),
    ACT_seq => ("ACT_seq", "JESD209-5C §7.1.1 Table 201 note 4 (ACT-1 followed by ACT-2 within 8 clocks, only CAS / WR / MWR / RD / PRE between)"),
    // ---- refresh
    tRFCab => ("tRFCab", "JESD209-5C §7.5.1 Tables 237/238; §7.5.2 Tables 240/241 (tRFCab)"),
    tRFCpb => ("tRFCpb", "JESD209-5C §7.5.1 Tables 237/238; §7.5.2 Tables 240/241 (tRFCpb)"),
    tpbR2pbR => ("tpbR2pbR", "JESD209-5C §7.5.1 Tables 237/238; §7.5.2 Tables 240/241 (REFpb to REFpb, different bank)"),
    tpbR2act => ("tpbR2act", "JESD209-5C §7.5.1 Tables 237/238; §7.5.2 Tables 240/241 (REFpb to ACTIVATE, different bank)"),
    tRFMab => ("tRFMab", "JESD209-5C §7.7.5 Tables 321/322; §7.5.2 Table 240 (tRFMab)"),
    tRFMpb => ("tRFMpb", "JESD209-5C §7.7.5 Tables 321/322; §7.5.2 Table 240 (tRFMpb)"),
    tREFI_postpone => ("tREFI_postpone", "JESD209-5C §7.5.2 Table 239 (at most 8 postponed or pulled-in REFab at 1x; fewer at higher multipliers)"),
    RFM_RAAMMT => ("RFM_RAAMMT", "JESD209-5C §7.7.5.1 (no ACT to a bank whose RAA counter has reached RAAMMT = RAAIMT x RAAMULT, MR27)"),
    REF_state => ("REF_state", "JESD209-5C §7.5.1 Tables 237/238 note 1 (a bank must be idle before it is refreshed)"),
    // ---- state / protocol
    STATE => ("STATE", "JESD209-5C §7.3, §7.4 Tables 340-346 (command not legal in the bank or device state)"),
    CMD_illegal => ("CMD_illegal", "JESD209-5C §7.1.1 Table 201 (command encoding not in the truth table; 8B-only / BG-only commands in the wrong bank mode)"),
    CMD_RFU => ("CMD_RFU", "JESD209-5C §7.1.1 Table 202 (illegal CAS operand combination)"),
    X_cmd => ("X_cmd", "JESD209-5C §7.1.1 Table 201 note 2 (V = H or L: CS / CA must be defined levels)"),
    X_data => ("X_data", "JESD209-5C §7.4.7 (DQ / DMI defined during a write burst)"),
    MRW_seq => ("MRW_seq", "JESD209-5C §7.6.2 (MRW-1 must be followed by MRW-2 consecutively); §7.5.4.5 Table 243 (no MRW-2 first after SRX)"),
    MR_reserved => ("MR_reserved", "JESD209-5C §6.1 Table 58 notes 1, 3 (RFU bits written 1, reserved codes)"),
    MR_latency => ("MR_latency", "JESD209-5C §6.3.1 Tables 63, 65, 66 (the programmed WL / RL / nWR code is only valid inside its data rate band); §7.2.1 Table 205 note 3"),
    MR_combination => ("MR_combination", "JESD209-5C §2.3 Tables 12/13 (data rate / bank architecture / WCK:CK / DVFSC combinations); §2.2.3 (8B mode not on LPDDR5X)"),
    tMRW => ("tMRW", "JESD209-5C §7.6.2 Table 252 (MRW command period)"),
    tMRD => ("tMRD", "JESD209-5C §7.6.2 Table 252 (mode register set command delay)"),
    tMRR => ("tMRR", "JESD209-5C §7.6.1 Table 252 (MRR command period: 4 nCK at 4:1, 8 nCK at 2:1)"),
    tMRRI => ("tMRRI", "JESD209-5C §7.6.1.2 Table 252 (MRR after power-down exit: tRCD + 2nCK)"),
    // ---- initialization
    tINIT1 => ("tINIT1", "JESD209-5C §4.1.1 Table 20 (RESET_n low >= 200 us after the ramp)"),
    tINIT2 => ("tINIT2", "JESD209-5C §4.1.1 Table 20 (CS low >= 10 ns before RESET_n high)"),
    tINIT3 => ("tINIT3", "JESD209-5C §4.1.1 Table 20 (CS low >= 2 ms after RESET_n high)"),
    tINIT4 => ("tINIT4", "JESD209-5C §4.1.1 Table 20 (stable clock >= 5 tCK before the first CS high)"),
    tINIT5 => ("tINIT5", "JESD209-5C §4.1.1 Table 20 (idle >= 2 us before the first MRW / MRR)"),
    tPW_RESET => ("tPW_RESET", "JESD209-5C §4.1.3 Table 21 (RESET_n low >= 100 ns, reset with stable power)"),
    INIT_cmd => ("INIT_cmd", "JESD209-5C §4.1.1 step 6 (only MRW / MRR / DES after tINIT5; no other command before initialization has begun)"),
    // ---- clock
    tCK_avg => ("tCK_avg", "JESD209-5C §15.1.7 Tables 453-457 (tCK(avg) min of the operating frequency; tCK(abs) = tCK(avg)min + tJIT(per)min)"),
    tCH_abs => ("tCH_abs", "JESD209-5C §15.1.7 Tables 453-457 (tCH(abs) 0.43..0.57 tCK(avg))"),
    tCL_abs => ("tCL_abs", "JESD209-5C §15.1.7 Tables 453-457 (tCL(abs) 0.43..0.57 tCK(avg))"),
    // ---- WCK
    WS_next => ("WS_next", "JESD209-5C §8.4 Tables 361/362 (CAS(WS_WR) / CAS(WS_RD) immediately followed by the matching command, min 1 max 1)"),
    WS_state => ("WS_state", "JESD209-5C §7.2.1.1, §7.2.2 (a command needing WCK2CK sync was issued while the device is not synchronized)"),
    WS_dup => ("WS_dup", "JESD209-5C §7.2.2, §8.4 Tables 360-363 (duplicated CAS(WS_*) while synchronized is illegal)"),
    WCK_toggle => ("WCK_toggle", "JESD209-5C §7.2.1.3-7.2.1.5, §7.2.2 (WCK must toggle from tWCKENL + tWCKPRE_static before the data burst through the burst and tWCKPST)"),
    tWCKSTOP => ("tWCKSTOP", "JESD209-5C §7.2.2 Table 210 (valid WCK for max(2nCK, 6 ns) after CAS(WS_OFF))"),
    // ---- power states
    PM_state => ("PM_state", "JESD209-5C §7.5.4, §7.5.7, §7.5.8 (command not legal in self refresh / power down / deep sleep)"),
    tCMDPD => ("tCMDPD", "JESD209-5C §7.5.7.4 Table 245 (valid command to PDE >= 3 nCK)"),
    tCSPD => ("tCSPD", "JESD209-5C §7.5.7.4 Table 245 (PDE to CS high >= 10 ns + 1 tCK)"),
    tXP => ("tXP", "JESD209-5C §7.5.7.4 Table 245 (power-down exit to next valid command)"),
    tCSH => ("tCSH", "JESD209-5C §7.5.7.4 Table 245 (minimum CS high pulse at PDX)"),
    tCSL => ("tCSL", "JESD209-5C §7.5.7.4 Table 245 (minimum CS low at PDX)"),
    tMRWPD => ("tMRWPD", "JESD209-5C §7.5.7.4 Table 245 (MRW to PDE)"),
    tZQPD => ("tZQPD", "JESD209-5C §7.5.7.4 Table 245 (ZQ start / latch to PDE)"),
    tOSCPD => ("tOSCPD", "JESD209-5C §7.5.7.4 Table 245 (MPC oscillator start / stop to PDE)"),
    tESPD => ("tESPD", "JESD209-5C §7.5.4.4 Table 242 (SRE to PDE >= 2 nCK)"),
    tSR => ("tSR", "JESD209-5C §7.5.4.4 Table 242 (minimum self refresh time)"),
    tXSR => ("tXSR", "JESD209-5C §7.5.4.4 Table 242 (SRX to valid commands: tRFCab + max(7.5 ns, 2nCK))"),
    SRX_ref => ("SRX_ref", "JESD209-5C §7.5.3 (at least one REFRESH after SRX before the next SRE)"),
    tPDN => ("tPDN", "JESD209-5C §7.5.8 Table 249 (minimum interval between DSM entry and exit)"),
    tPDN_DSM => ("tPDN_DSM", "JESD209-5C §7.5.8 Table 249 (minimum deep sleep duration; defined here as a reported violation)"),
    tXSR_DSM => ("tXSR_DSM", "JESD209-5C §7.5.8 Table 249 (DSM exit to SRX)"),
    tSRECK => ("tSRECK", "JESD209-5C §7.5.4.3-4 Table 242 (valid clock after SRE: the clock may be stopped no sooner than max(5 ns, 3 nCK) after SRE)"),
    tCKSSR => ("tCKSSR", "JESD209-5C §7.5.4.3-4 Table 242 (valid clock before the SRX command after a clock stop: 2 tCK + tXP)"),
    tCSLCK => ("tCSLCK", "JESD209-5C §7.5.7.1, §7.5.7.4 Table 245 (valid clock after PDE: the clock may be stopped no sooner than max(5 ns, 3 nCK) after PDE)"),
    tCKCSH => ("tCKCSH", "JESD209-5C §7.5.7.4 Table 245 (valid clock for at least 2 nCK before CS goes high at power-down exit)"),
    tXDSM_XP => ("tXDSM_XP", "JESD209-5C §7.5.8 Table 249 (DSM exit to power-down exit)"),
    // ---- ZQ, FSP
    tZQCAL => ("tZQCAL", "JESD209-5C §4.2.1.1 Table 24 (ZQ start to latch: tZQCAL4 / 8 / 16 by NZQ; defined here NZQ <= 4)"),
    tZQLAT => ("tZQLAT", "JESD209-5C §4.2.1.1 Table 24 (ZQ latch quiet time)"),
    tZQRESET => ("tZQRESET", "JESD209-5C §4.2.1.3 Table 24 (ZQ reset time)"),
    ZQ_seq => ("ZQ_seq", "JESD209-5C §4.2.1.1.3-4 (command-based mode: latch needs a preceding start; start ignored in background mode, where the latch needs no start: §4.2.1.1.2)"),
    tFC => ("tFC", "JESD209-5C §7.6.3.1 Tables 256-258 (FSP switching time tFC_Short / tFC_Long)"),
    // ---- training
    CBT_mode => ("CBT_mode", "JESD209-5C §4.2.2 (during command bus training only the CA pattern is captured; MRW exit only after DQ7 low)"),
    tCBTWCKPRE_static => ("tCBTWCKPRE_static", "JESD209-5C §4.2.2.2 Table 28 (static WCK period from CBT entry to WCK toggling)"),
    tCAENT => ("tCAENT", "JESD209-5C §4.2.2.2 Table 28 (DQ7 high to the first CA training pattern)"),
    tCACD => ("tCACD", "JESD209-5C §4.2.2.2 Table 28 (CA training command to command, RU(tADR/tCK))"),
    tXCBT => ("tXCBT", "JESD209-5C §4.2.2.2 Table 28 (CBT exit to next valid command)"),
    WCKSUS_mode => ("WCKSUS_mode", "JESD209-5C §7.7.10 Table 336 note 1, Table 369 note 1 (CAS(WCKSUS) needs MR0 OP[2] = 1B (enhanced WCK always on supported) and MR18 OP[4] = 1B (WCK always on enabled))"),
    WCKSUS_seq => ("WCKSUS_seq", "JESD209-5C §8.4 Tables 369 / 370 (illegal command pairs around CAS(WCKSUS): after PDE, deep sleep entry, MRW-1, WFF, CAS(WS_WR / WS_RD / WS_OFF / DC / WRX / B3); CAS(WS_*) after it is a duplicated sync, note 2)"),
    WCKSUS_sync => ("WCKSUS_sync", "JESD209-5C §7.7.10, §8.4 Table 370 (CAS(WCKSUS) only after the WCK2CK sync of the previous command has expired: RL / WL + BL/n_max + RD(tWCKPST/tCK) + 1; after CAS(WS_FS): tWCKENL_FS + tWCKPRE_static + 2)"),
    tWCKSUS => ("tWCKSUS", "JESD209-5C §7.7.10 Table 337, §8.4 Table 369 (CAS(WCKSUS) to the next RD / WR / MWR / MRR / WFF / RFF / RDC 4 nCK, to a CAS operand command 3 nCK)"),
    WDC_mode => ("WDC_mode", "JESD209-5C §7.7.2.1 Tables 107 / 309 (CAS write data copy operands DC0-DC3 while the function is not enabled (MR21 OP[4]) or not supported (OP[0]))"),
    WRX_mode => ("WRX_mode", "JESD209-5C §7.7.3 Table 311, Table 107 (CAS write X while MR21 OP[6] is 0 or the function is unsupported; WXSA / WXSB high while MR21 OP[7] = 0 (zero only))"),
    DC_seq => ("DC_seq", "JESD209-5C §7.7.2.1 Table 309 notes, §7.7.3 (the DC / WRX operands of a CAS apply to the following WRITE; a read or a masked write in between is illegal; defined here)"),
    tDQ72DQ => ("tDQ72DQ", "JESD209-5C §4.2.2.4 step 3, Table 31 (CBT mode 2: DQ7 high to the first valid DQ[6:0] input for a VREF(CA) setting, 250 ns)"),
    tDStrain => ("tDStrain", "JESD209-5C §4.2.2.4 step 2, Table 31 (CBT mode 2: DQ[6:0] set-up before the DMI[0] strobe, max(5 ns, 12 nWCK))"),
    tDHtrain => ("tDHtrain", "JESD209-5C §4.2.2.4 step 2, Table 31 (CBT mode 2: DQ[6:0] and DMI[0] hold after the DMI[0] strobe, max(5 ns, 12 nWCK))"),
    tCA2DMIL => ("tCA2DMIL", "JESD209-5C §4.2.2.4, Table 31 (CBT mode 2: CBT command input to DMI[0] low, 30 ns)"),
    tCBTRTW => ("tCBTRTW", "JESD209-5C §4.2.2.4, Table 31 (CBT mode 2: DMI[0] low to the next valid DQ[6:0] input for a VREF(CA) setting, max(20 ns, 12 nWCK))"),
    tVREFCA => ("tVREFCA", "JESD209-5C §4.2.2.4 step 4, Table 31 (CBT mode 2: VREF(CA) settles for tVREFCA_long, or tVREFCA_short for a single step, before CA information is latched)"),
    tDQ7LWCK => ("tDQ7LWCK", "JESD209-5C §4.2.2.2 Table 28 (DQ7 low to static WCK / MRW exit)"),
    WL_mode => ("WL_mode", "JESD209-5C §4.2.5.1 (only DESELECT or the exit MRW during WCK2CK leveling; CKR must be 2:1)"),
    tWLMRD => ("tWLMRD", "JESD209-5C §4.2.5.2 Table 32 (first WCK edge after leveling mode is programmed)"),
    tWCKTGGL => ("tWCKTGGL", "JESD209-5C §4.2.5.2 Table 32 (exactly 7.5 WCK cycles per phase detection)"),
    tWCK_INT => ("tWCK_INT", "JESD209-5C §4.2.5.2 Table 32 (WCK toggle interval between phase detections)"),
    FIFO_seq => ("FIFO_seq", "JESD209-5C §4.2.10 (WFF / RFF / RDC need WCK2CK sync like WRITE / READ; at most 8 FIFO entries)"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// Implied by other checked rules (e.g. tRC = tRAS + tRP).
    Derived(&'static str),
    /// A device output timing the model produces at its nominal value (not a check).
    DeviceOutput,
    /// Clock-quality statistic bounding the controller's clock (only the per-edge rules are checked).
    ClockStatistic,
    /// A latency term (RL / WL / nWR / tWCKENL / tWCKPRE) resolved from the mode registers.
    Latency,
    /// tREFI and the refresh window feeding the refresh rules.
    RefreshInterval,
    /// Not simulated, with the reason (electrical, ODT, power ramp, TBD cell, clock stop, PPR, ...).
    NotSimulated(&'static str),
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the catalogue gate fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::*;
    let r = |x: self::Rule| Some(ParamUse::Rule(x));
    match name {
        "tRCD" => r(self::Rule::tRCD),
        "tRCD_WR" => r(self::Rule::tRCD_WR),
        "tRPab" => r(self::Rule::tRPab),
        "tRPpb" => r(self::Rule::tRPpb),
        "tRAS" => r(self::Rule::tRAS),
        "tRAS(max)" => r(self::Rule::tRAS_max),
        "tWR" | "WRITE-to-PRECHARGE" => r(self::Rule::tWR),
        "tRRD" => r(self::Rule::tRRD),
        "tFAW" => r(self::Rule::tFAW),
        "tWTR_S" => r(self::Rule::tWTR_S),
        "tWTR_L" => r(self::Rule::tWTR_L),
        "tWTR" | "WRITE-to-READ" => r(self::Rule::tWTR),
        "tPPD" | "PRECHARGE-to-PRECHARGE" => r(self::Rule::tPPD),
        "tRBTP" | "READ-to-PRECHARGE" => r(self::Rule::tRBTP),
        "tRC" | "tRC(pb)" => Some(Derived("tRAS + tRP, both checked")),
        "tCCDMW(same)" | "tCCDMW(diff)" => r(self::Rule::tCCDMW),
        "tRTW" => r(self::Rule::tRTW),
        "tRFCab" | "tRFCab(edvfsc)" => r(self::Rule::tRFCab),
        "tRFCpb" | "tRFCpb(edvfsc)" => r(self::Rule::tRFCpb),
        "tpbR2pbR" | "tpbR2pbR(edvfsc)" => r(self::Rule::tpbR2pbR),
        "tpbR2act" | "tpbR2act(8B)" => r(self::Rule::tpbR2act),
        "tRFMab" | "tRFMab(edvfsc)" => r(self::Rule::tRFMab),
        "tRFMpb" | "tRFMpb(edvfsc)" => r(self::Rule::tRFMpb),
        "REF(postpone)" => r(self::Rule::tREFI_postpone),
        "tREFW" | "tREFI" | "tREFIpb" | "R" => Some(RefreshInterval),
        "tINIT0" => Some(NotSimulated("power ramp (supply voltages are not modelled)")),
        "tINIT1" => r(self::Rule::tINIT1),
        "tINIT2" => r(self::Rule::tINIT2),
        "tINIT3" => r(self::Rule::tINIT3),
        "tINIT4" => r(self::Rule::tINIT4),
        "tINIT5" => r(self::Rule::tINIT5),
        "tPW_RESET" => r(self::Rule::tPW_RESET),
        "tCKb(min)" => Some(NotSimulated("boot clock quality; the operating-range tCK(avg) check applies from the first edge")),
        "tZQCAL4" | "tZQCAL8" | "tZQCAL16" => r(self::Rule::tZQCAL),
        "tZQLAT" => r(self::Rule::tZQLAT),
        "tZQRESET" => r(self::Rule::tZQRESET),
        "tZQSTOP" => Some(NotSimulated("ZQ resistor sharing between dice (single die)")),
        "tZQINT" => Some(DeviceOutput),
        "tESPD" => r(self::Rule::tESPD),
        "tSR" => r(self::Rule::tSR),
        "tXSR" => r(self::Rule::tXSR),
        "tSRECK" => r(self::Rule::tSRECK),
        "tCKSSR" => r(self::Rule::tCKSSR),
        "tCSLCK" => r(self::Rule::tCSLCK),
        "tCKCSH" => r(self::Rule::tCKCSH),
        "tCKPRECS" | "tCKPSTCS" | "tDQ7HCK" | "tDQ7LCK" | "tCKFSPE" | "tCKFSPX" => {
            Some(NotSimulated("input clock validity windows of CBT and FSP changes (the model's clock is observed edge by edge)"))
        }
        "tCSPD" => r(self::Rule::tCSPD),
        "tCMDPD" => r(self::Rule::tCMDPD),
        "tCACSH" | "tCSCAL" => Some(NotSimulated("analog CA / CS level duration at power-down exit")),
        "tXP" => r(self::Rule::tXP),
        "tCSH" => r(self::Rule::tCSH),
        "tCSL" => r(self::Rule::tCSL),
        "tMRWPD" => r(self::Rule::tMRWPD),
        "tZQPD" => r(self::Rule::tZQPD),
        "tOSCPD" => r(self::Rule::tOSCPD),
        "tPDECSODTOFF" | "tPDXCSODTON" | "tODTon" | "tODToff" | "tODTon_edvfsc" | "tODToff_edvfsc" | "tODT_RDon" | "tODT_RDoff" => Some(DeviceOutput),
        "tPDN" => r(self::Rule::tPDN),
        "tPDN_DSM" => r(self::Rule::tPDN_DSM),
        "tXSR_DSM" => r(self::Rule::tXSR_DSM),
        "tXDSM_XP" => r(self::Rule::tXDSM_XP),
        "tMRRI" => r(self::Rule::tMRRI),
        "tMRR" => r(self::Rule::tMRR),
        "tMRW" => r(self::Rule::tMRW),
        "tMRD" => r(self::Rule::tMRD),
        "tMRW_L" | "tMRD_L" => Some(NotSimulated("stretched MRW for the DFE / VREF registers (those registers are stored, not analog)")),
        "tFC_Short" | "tFC_Long" => r(self::Rule::tFC),
        "tWCKSTOP" => r(self::Rule::tWCKSTOP),
        "tWCKSUS" => r(self::Rule::tWCKSUS),
        "tPGM" | "tPGM_Exit" | "tPGMPST" | "tCKPGM" => Some(NotSimulated("post package repair is not modelled")),
        "tCBTWCKPRE_static" => r(self::Rule::tCBTWCKPRE_static),
        "tWCK2DQ7H" | "tDQ7HWCK" => Some(NotSimulated("DQ7 set-up / hold margin to WCK (DQ7 is sampled at WCK edges)")),
        "tDQ7FSP" | "tCBTWCKODTFIX" => Some(NotSimulated("ODT change latency of the CA / WCK termination (not an output of this model)")),
        "tCBTODTOFF" => Some(DeviceOutput),
        "tCAENT" => r(self::Rule::tCAENT),
        "tADR" | "tMRZ" => Some(DeviceOutput),
        "tCACD" => r(self::Rule::tCACD),
        "tDQ7LWCK" => r(self::Rule::tDQ7LWCK),
        "tXCBT" => r(self::Rule::tXCBT),
        "tDQ72DQ" => r(self::Rule::tDQ72DQ),
        "tDStrain" => r(self::Rule::tDStrain),
        "tDHtrain" => r(self::Rule::tDHtrain),
        "tCA2DMIL" => r(self::Rule::tCA2DMIL),
        "tCBTRTW" => r(self::Rule::tCBTRTW),
        "tVREFCA_long" | "tVREFCA_short" => r(self::Rule::tVREFCA),
        "tCBTNTODTOFF" => Some(DeviceOutput),
        "tWLWCKON" => Some(NotSimulated("WCK drive start before leveling entry (WCK level at entry is not tracked)")),
        "tWLMRD" => r(self::Rule::tWLMRD),
        "tWLO" | "tWLDQOFF" => Some(DeviceOutput),
        "tWCK_INT" => r(self::Rule::tWCK_INT),
        "tWLWCKOFF" => Some(NotSimulated("WCK off delay after leveling exit")),
        "tWCKTGGL" => r(self::Rule::tWCKTGGL),
        "tCK(avg)" => r(self::Rule::tCK_avg),
        "tCK(abs)" => r(self::Rule::tCK_avg),
        "tCH(abs)" => r(self::Rule::tCH_abs),
        "tCL(abs)" => r(self::Rule::tCL_abs),
        "tCH(avg)" | "tCL(avg)" | "tJIT(per)" | "tJIT(cc)" => Some(ClockStatistic),
        "tWCK(avg)" | "tWCKH(avg)" | "tWCKL(avg)" | "tWCKH(abs)" | "tWCKL(abs)" | "tJIT(per)_WCK" | "tJIT(cc)_WCK" => Some(ClockStatistic),
        "tWCK2DQI_HF" | "tWCK2DQI_LF" | "tWCK2DQO_HF" | "tWCK2DQO_LF" => Some(DeviceOutput),
        "tRPRE" | "tRPST" | "tDQSQ" => Some(NotSimulated("TBD cell in the specification")),
        "tVREF_CA_long" => Some(NotSimulated("VREF update timing is TBD / vendor set (the code is stored)")),
        "tCCD" => r(self::Rule::tCCD),
        _ => None,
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
    /// The offending command (Table 201 abbreviation), if any.
    pub command: Option<&'static str>,
    pub bank: Option<u32>,
    pub detail: String,
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LPDDR5 {} violated at {} ps (cycle {})", self.rule.name(), self.t_ps, self.cycle)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to bank {b}")?;
        }
        write!(f, ": {} [{}]", self.detail, self.src)
    }
}
