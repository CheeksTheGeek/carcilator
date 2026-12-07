// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD209-6 source, and every
//! `timing.toml` parameter is classified ([`classify_param`]) as a rule, a device-output / clock-quality guarantee
//! the model produces rather than checks, or information. Values printed TBD are never rules (the catalogue test
//! checks that).

use std::fmt;

/// Who implements a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Core,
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
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn owner(self) -> Owner { match self { $(Rule::$id => Owner::$owner),* } }
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing (§7.4, §8, Tables 383-393, 414-423)
    tRCDr => ("tRCDr", Core, "JESD209-6 Table 383 (ACT to READ), Tables 414/419-423 (tRCDr)"),
    tRCDw => ("tRCDw", Core, "JESD209-6 Table 383 (ACT to WRITE), Tables 414/419-423 (tRCDw)"),
    tRAS => ("tRAS", Core, "JESD209-6 Table 383 (ACT to PRE), Tables 414/419-423 (tRAS min)"),
    tRAS_max => ("tRAS(max)", Core, "JESD209-6 Tables 414/419-423 (tRAS max = Min(9 x tREFI x multiplier, 70.2 us) - tACU)"),
    tRC => ("tRC", Core, "JESD209-6 Tables 414/419-423 (tRC = tRAS + tRP); Table 391 (auto precharge)"),
    tRPpb => ("tRPpb", Core, "JESD209-6 Table 383 (PRE to ACT), Tables 414/419-423 (tRPpb = nACU + ...)"),
    tRPab => ("tRPab", Core, "JESD209-6 Tables 414/419-423 (tRPab = nACU + ...); Table 267"),
    tRRD => ("tRRD", Core, "JESD209-6 Tables 384/385 (ACT to ACT), Tables 414/419-423 (tRRD)"),
    tFAW => ("tFAW", Core, "JESD209-6 Tables 414/419-423 (tFAW = 4 x tRRD)"),
    tPPD => ("tPPD", Core, "JESD209-6 Table 383 (PRE to PRE), Tables 414/419-423 (tPPD)"),
    tCCD => ("tCCD", Core, "JESD209-6 Tables 381/382 (BL/n), Tables 383-385 (RD to RD, WR to WR)"),
    tWTR_S => ("tWTR_S", Core, "JESD209-6 Table 385 (WR to RD, different bank group), Tables 414/416-423 (tWTR_S)"),
    tWTR_L => ("tWTR_L", Core, "JESD209-6 Tables 383/384 (WR to RD, same bank group), Tables 414/416-423 (tWTR_L)"),
    tRTW => ("tRTW", Core, "JESD209-6 Tables 389/390 (RD to WR, ODT disabled: RL + BL/n + RU(tWCK2DQO(max)/tCK) - WL; +1 with DFE)"),
    nRTP => ("nRTP", Core, "JESD209-6 Table 383 (RD to PRE), Table 49-72 (nRTP)"),
    nWTP => ("nWTP", Core, "JESD209-6 Table 383 (WR to PRE: WL + BL/n_max + nWTP), Tables 49-72 (nWTP)"),
    RDA_ACT => ("RDA->ACT", Core, "JESD209-6 Table 391 (READ with AP to ACTIVATE: nRTP + RU(tRPpb/tCK))"),
    WRA_ACT => ("WRA->ACT", Core, "JESD209-6 Table 391 (WRITE with AP to ACTIVATE: WL + BL/n_max + nWTP + RU(tRPpb/tCK))"),
    cmd_gap => ("CMD(gap)", Core, "JESD209-6 7.2, Tables 383-388 note 2 (even nCK command gap, every other cycle command input)"),
    act_pair => ("ACT(pair)", Core, "JESD209-6 Table 254 note 4 (ACT-1 must be followed by ACT-2, ACT-2 only after ACT-1)"),
    // ---- mode registers
    tMRD => ("tMRD", Core, "JESD209-6 Table 310 (tMRD), 7.8.2 note 1 (only DES during tMRW and tMRD)"),
    tMRW => ("tMRW", Core, "JESD209-6 Table 310 (tMRW), Figure 150"),
    tMRR => ("tMRR", Core, "JESD209-6 Table 310 (tMRR = 12 nCK), Table 399"),
    mr_reserved => ("MR(reserved)", Core, "JESD209-6 6.2 (RFU bits, reserved codes, write to read-only register)"),
    mr_band => ("MR(band)", Core, "JESD209-6 Table 289, 7.4.2.2 (operation outside the CK range of the MR1 OP[4:0] band is illegal)"),
    mr_tbd_band => ("MR(TBD band)", Core, "JESD209-6 Tables 49-72 (bands 14-16 are TBD: not specified)"),
    mr_combination => ("MR(combination)", Core, "JESD209-6 Tables 5, 292, 293 (read DBI with link protection, write DBI with link EDC/ECC are prohibited); Table 23 note 2"),
    // ---- refresh
    tRFCab => ("tRFCab", Core, "JESD209-6 Table 300/302 (tRFCab: after REFab to ACT, REFab, REFdb)"),
    tRFCdb => ("tRFCdb", Core, "JESD209-6 Table 300/302 (tRFCdb: after REFdb to ACT of the same bank pair, REFab)"),
    tdbR2dbR_S => ("tdbR2dbR_S", Core, "JESD209-6 7.6.2, Table 302 (REFdb to REFdb, same refresh counter value)"),
    tdbR2dbR_L => ("tdbR2dbR_L", Core, "JESD209-6 7.6.2, Table 302 (REFdb to REFdb, different refresh counter value)"),
    tdbR2act => ("tdbR2act", Core, "JESD209-6 Table 300/302 (REFdb to ACT of another bank pair)"),
    ref_bank_busy => ("REF(bank not idle)", Core, "JESD209-6 7.6.1 (a bank must be idle before it is refreshed; REFab needs all banks idle)"),
    ref_order => ("REFdb(order)", Core, "JESD209-6 7.6.1 (illegal to repeat a bank pair or use BG/dBG equal before all 16 banks are refreshed; Table 299)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD209-6 7.6.1 Table 301 (at most 8 REF postponed: 9 x tREFIe between REFab)"),
    tREFI_burst => ("tREFI(burst)", Core, "JESD209-6 7.6.1 Table 301 (at most 16 REF within 2 x tREFIe)"),
    srx_extra_ref => ("SRX(extra REF)", Core, "JESD209-6 7.6.4/7.6.5 (one REFab or 8 REFdb after SRX before the next SRE)"),
    // ---- self refresh
    tSR => ("tSR", Core, "JESD209-6 Table 303 (minimum self refresh time)"),
    tXSR => ("tXSR", Core, "JESD209-6 Table 303 (exit self refresh to valid commands)"),
    tSRX_MR => ("tSRX_MR", Core, "JESD209-6 Table 304 (SRX to MRR/MRW-1/WFF/RFF/RDC/MPC: 2 nCK; MRW-2 illegal)"),
    sr_cmd => ("SR(command)", Core, "JESD209-6 7.6.5 (only PDE, MRR, CAS, DES, SRX, MPC, RFF, WFF, RDC, MRW in self refresh; SRE only when idle)"),
    // ---- power down
    tCSPD => ("tCSPD", Core, "JESD209-6 Table 306 (PDE to CS high)"),
    tCMDPD => ("tCMDPD", Core, "JESD209-6 Table 306/307 (valid command to PDE)"),
    tCKCSH => ("tCKCSH", Core, "JESD209-6 Table 306 (valid clock before CS high)"),
    tWCKSTOP => ("tWCKSTOP", Core, "JESD209-6 Table 262 (WCK stays valid for Max(2 nCK, 6 ns) after CAS(WS_OFF); a clock with no WCK edge inside the window is a violation; `Options::clock_stop`)"),
    tVREFCA => ("tVREFCA", Core, "JESD209-6 Table 339 (VREF(CA) step time: Long 250 ns + 0.5 tCK for a change of two or more codes, Short 200 ns + 0.5 tCK for one; between writes of MR12)"),
    tVREFDQ => ("tVREFDQ", Core, "JESD209-6 Table 340 (VREF(DQ) step time Long / Short; between writes of MR14)"),
    tVREFCS => ("tVREFCS", Core, "JESD209-6 Table 338 (VREF(CS) step time Long / Short; between writes of MR15)"),
    tSRECK => ("tSRECK", Core, "JESD209-6 Table 303 (valid clock after SRE: the clock may stop no sooner than Max(5 ns, 3 nCK) after SRE; `Options::clock_stop`)"),
    tCKSSR => ("tCKSSR", Core, "JESD209-6 Table 303 (valid clock before the SRX command after a clock stop: 2 x tCK + tXP; `Options::clock_stop`)"),
    tCSLCK => ("tCSLCK", Core, "JESD209-6 Table 306 note 1 (valid clock after PDE: no stop sooner than Max(5 ns, 4 nCK) after PDE; `Options::clock_stop`)"),
    tXP => ("tXP", Core, "JESD209-6 Table 306 (exit power-down to the next NOP)"),
    tCSH => ("tCSH", Core, "JESD209-6 Table 306 (minimum CS high pulse at PDX)"),
    tCSL => ("tCSL", Core, "JESD209-6 Table 306 (minimum CS low duration at PDX)"),
    tMRWPD => ("tMRWPD", Core, "JESD209-6 Table 306/308 (MRW to PDE)"),
    tZQPD => ("tZQPD", Core, "JESD209-6 Table 306 (ZQ latch to PDE)"),
    PDE_read => ("PDE(read)", Core, "JESD209-6 Table 307 (READ/MRR/RFF/RDC to PDE: RL + RU(tWCK2DQO(max)/tCK) + BL/n_max + RU(tWCKPST/tCK))"),
    PDE_write => ("PDE(write)", Core, "JESD209-6 Table 307 (WRITE to PDE: WL + RU(tWCK2DQI(max)/tCK) + BL/n_max + nWTP + nACU)"),
    PDE_pre => ("PDE(pre)", Core, "JESD209-6 Table 307 (PRE to PDE: nACU + tCMDPD)"),
    // ---- CK sync and WCK
    tCKSNCPRE => ("tCKSNCPRE", Core, "JESD209-6 Table 255 (CK toggle before the sync NOP)"),
    tCKSNC => ("tCKSNC", Core, "JESD209-6 Table 255 (after NOP only DES for 1 + EVEN(3ns/tCK))"),
    tCKSNOFF => ("tCKSNOFF", Core, "JESD209-6 Table 255 (MPC CK sync off to NOP)"),
    ck_sync => ("CK(sync)", Core, "JESD209-6 7.2.2 (only DES, then a NOP, before CK is in sync; a command on an odd edge)"),
    ws_dup => ("WS(duplicate)", Core, "JESD209-6 7.3.1.1 (WS=1 while WCK2CK is synced is prohibited), Table 394 note 1"),
    ws_missing => ("WS(missing)", Core, "JESD209-6 7.3.1.1 (data commands need WCK2CK sync: WS=1 or a synced state)"),
    wck_toggle => ("WCK(toggle)", Core, "JESD209-6 7.3.3 (WCK toggles through the burst and tWCKPST; 7.5.1, 7.5.2)"),
    tCASOFF2WS => ("tCASOFF2WS", Core, "JESD209-6 Table 262 (CAS(WS_OFF) to CAS WS)"),
    cas_cmd => ("CAS(illegal)", Core, "JESD209-6 Tables 394-396 (illegal CAS combinations)"),
    mpc_cksync => ("MPC(CK sync off)", Core, "JESD209-6 Table 397 (MPC CK sync off timing constraints)"),
    // ---- initialization, FSP, VREF
    tINIT1 => ("tINIT1", Core, "JESD209-6 4.1.1 step 3, Table 18 (RESET_n low >= 200 us after the ramp)"),
    tPW_RESET => ("tPW_RESET", Core, "JESD209-6 4.1.2, Table 19 (RESET_n low >= 100 ns)"),
    tINIT2 => ("tINIT2", Core, "JESD209-6 Table 18 (CS low >= 10 ns before RESET_n high)"),
    tINIT3 => ("tINIT3", Core, "JESD209-6 Table 18 (CS low >= 4 ms after RESET_n high)"),
    tINIT4 => ("tINIT4", Core, "JESD209-6 Table 18 (CK stable >= 5 tCK before the first CS)"),
    tINIT5 => ("tINIT5", Core, "JESD209-6 Table 18 (idle >= 2 us before the first MRW/MRR)"),
    tZQLAT => ("tZQLAT", Core, "JESD209-6 Table 18 (ZQ latch quiet time)"),
    tFC => ("tFC", Core, "JESD209-6 Table 314 (FSP switching time: tFC_Short / tFC_Long)"),
    tVRCG => ("tVRCG", Core, "JESD209-6 Table 337 (VRCG enable / disable time)"),
    // ---- PRAC, RFM, alert back-off
    tRFMab => ("tRFMab", Feature, "JESD209-6 Table 367 (RFMab duration: (4+1) x tRRFab)"),
    tRFMpb => ("tRFMpb", Feature, "JESD209-6 Table 367 (RFMpb duration: (4+1) x tRRFpb)"),
    abo_cmd => ("ABO(command)", Feature, "JESD209-6 7.8.27.5.1.2 (ABO recovery: only RFMab, REFab/REFdb, PDE, PDX, SRE, PREab, MRR)"),
    tABO_ACT => ("tABO_ACT", Feature, "JESD209-6 Table 368 (bounded ACTs after ALERT, then RFMab)"),
    aci_cmd => ("ACI(command)", Feature, "JESD209-6 7.8.27.2 (only REF and MRR during activation counter initialization)"),
    // ---- features
    wr_dbi_ones => ("WR-DBI(ones)", Feature, "JESD209-6 Table 292 note 1 (<= 8 ones per two-byte group on the wire with write DBI)"),
    wfifo_cmd => ("FIFO(command)", Feature, "JESD209-6 Table 398 note 2 (only DES, NOP, REF and training MRW between WFF and RFF)"),
    tWRWTR => ("tWRWTR", Feature, "JESD209-6 Table 398 (WFF to RFF: WL + BL/n_max + Max(RU(7.5ns/tCK), 6nCK))"),
    tRTRRD => ("tRTRRD", Feature, "JESD209-6 Table 398 (RD/RFF/RDC to RDC/WFF: RL + BL/n_max + Max(RU(7.5ns/tCK), 6nCK))"),
    train_mode => ("TRAIN(mode)", Feature, "JESD209-6 4.2.1/4.2.3 (CS training and CBT: only NOP and the exit MRW)"),
    train_seq => ("TRAIN(sequence)", Feature, "JESD209-6 4.2.1.7 / 4.2.3.10 (exit MRW only after DQ[11] low and the CK sync NOP; at least one VREF(CA) / VREF(CS) setting before the first pattern)"),
    tCBTWCKPRE => ("tCBTWCKPRE", Feature, "JESD209-6 Table 23 / 4.2.3.2.1 (CBT / CST entry MRW-2 to the first WCK toggle: Max(20 ns, 2 nCK))"),
    tWCK2DQ11H => ("tWCK2DQ11H", Feature, "JESD209-6 Table 23 (DQ[11] set-up margin to the WCK sampling edge: Max(5 ns, 12 nWCK))"),
    tDQ11HWCK => ("tDQ11HWCK", Feature, "JESD209-6 Table 23 (DQ[11] hold margin after the WCK sampling edge: Max(5 ns, 12 nWCK))"),
    tDQ11HCK => ("tDQ11HCK", Feature, "JESD209-6 4.2.3.11 Table (CBT: Clock and command valid after DQ[11] high: Max(5 ns, 4 nCK); the clock may stop after it; `Options::clock_stop`)"),
    tDQ11FSP => ("tDQ11FSP", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (FSP change latency after DQ[11] high or low, 20 ns: the first CS after the transition)"),
    tDQ112DQ => ("tDQ112DQ", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (DQ[11] high to a valid DQ[6:0] input for the VREF setting, 250 ns: DQ[10] strobe)"),
    tDStrain => ("tDStrain", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (DQ[10] / DQ[9] / DQ[6:0] set-up margin to the WCK sampling edge: Max(5 ns, 12 nWCK))"),
    tDHtrain => ("tDHtrain", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (DQ[10] / DQ[9] / DQ[6:0] hold margin after the WCK sampling edge: Max(5 ns, 12 nWCK))"),
    tDQ9PW => ("tDQ9PW", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (DQ[9] reset pulse width: Max(10 ns, 12 nWCK))"),
    tRST2CBT => ("tRST2CBT", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (reset (DQ[9] high) to the first CS toggle pattern / CA pattern: Max(20 ns, 24 nWCK))"),
    tCBTRTW => ("tCBTRTW", Feature, "JESD209-6 Table 23 / 4.2.3.11 Table (DQ read-out mode disable: DQ[10] low to the next DQ[10] strobe: Max(20 ns, 24 nWCK))"),
    tCA2DQ10L => ("tCA2DQ10L", Feature, "JESD209-6 4.2.3.11 Table (CBT: last PRBS CA beat to DQ[10] low: Max(tADR, 4 nCK), tADR = 2 nCK + 18 ns)"),
    tVREFCA_trn => ("tVREFCA(train)", Feature, "JESD209-6 4.2.3.4 / Table 339 (CBT: the VREF(CA) set through DQ[6:0] settles 250 ns + 0.5 tCK (two or more codes) or 200 ns + 0.5 tCK before the next CA pattern)"),
    tVREFCS_trn => ("tVREFCS(train)", Feature, "JESD209-6 4.2.1.5 / Table 338 (CST: the VREF(CS) set through DQ[6:0] settles 250 ns + 0.5 tCK (two or more codes) or 200 ns + 0.5 tCK before the next CS toggle pattern)"),
    tWLVWCKON => ("tWLVWCKON", Feature, "JESD209-6 Table 29 (WCK driven at least 2 tCK before the WCK2CK leveling entry MRW)"),
    tWLV_Write => ("tWLV_Write", Feature, "JESD209-6 Table 29 (WFF to the next command in WCK2CK leveling: WL + tWLV_Pulse_Width + tWLVO(max) + 2 nCK)"),
    tWLVWCKOFF => ("tWLVWCKOFF", Feature, "JESD209-6 Table 29 (WCK stays driven for Max(14 ns, 5 tCK) after the WCK2CK leveling exit MRW)"),
    osc_state => ("OSC(state)", Feature, "JESD209-6 7.8.14 (WCK2DQI and WCK2DQO oscillators cannot run simultaneously; stop needs a running oscillator; MPC stop is illegal with a non-zero MR37 / MR40 interval timer, Tables 146 / 152 note 2)"),
    osc_lost => ("OSC(lost)", Feature, "JESD209-6 7.7.1 (a PDE while the oscillator runs, or within tOSCPD of its MPC, loses the count in MR35/MR36 / MR38/MR39: reading it is undefined)"),
    tXPNT => ("tXPNT", Core, "JESD209-6 Table 306 (PDX-NT to the next valid command: Max(10 ns, 4 nCK))"),
    ca_parity_error => ("CA(parity)", Feature, "JESD209-6 7.8.26 (CA parity error is detected, logged in MR97 OP[5] and alerted)"),
    // ---- X handling
    x_cmd => ("X(command/address)", Core, "JESD209-6 Table 254 note 2 (V = defined level; CS/CA unknown at a command edge)"),
    x_clock => ("X(clock)", Core, "JESD209-6 §2.2.1 Table 1 (CK_t/CK_c differential; RESET_n)"),
    x_data => ("X(write data)", Core, "JESD209-6 §7.5.2 (DQ unknown at a write sampling edge)"),
    cmd_illegal => ("CMD(illegal)", Core, "JESD209-6 7.1 (operation or timing not specified is illegal), Table 254"),
    cmd_rfu => ("CMD(RFU)", Core, "JESD209-6 Table 254 (RFU row)"),
    state => ("STATE", Core, "JESD209-6 7.4, Figure 49 (command not legal in the bank / device state)"),
}

/// A violation: the rule, the simulation time (ps) and a message naming the command, bank and numbers.
#[derive(Clone, Debug)]
pub struct Violation {
    pub rule: Rule,
    pub t_ps: u64,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} violated at {} ps: {} [{}]", self.rule.name(), self.t_ps, self.msg, self.rule.src())
    }
}

/// What a `timing.toml` parameter name maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by the named rule.
    Checked(Rule),
    /// The model produces this guarantee (device output timing, clock quality of the model's own outputs) rather than checking it.
    Output,
    /// Clock quality of the controller's CK / WCK: the digital model resolves the period only (CK/WCK period is measured).
    Clock,
    /// Electrical / analog: recorded, not simulated (eye, jitter, voltage, MBIST and oscillator durations).
    Analog,
    /// Used as a number inside another rule or as configuration (nACU, tREFI, tREFW, ...), not a separate check.
    Input,
}

/// Classify a timing.toml `[[param]]` name. `None` = unclassified (the catalogue test fails).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::*;
    use Rule as R;
    Some(match name {
        "tWCK2DQ11H" => Checked(R::tWCK2DQ11H),
        "tDQ11HWCK" => Checked(R::tDQ11HWCK),
        "tDQ11HCK" => Checked(R::tDQ11HCK),
        "tCBTWCKPRE_static" => Checked(R::tCBTWCKPRE),
        "tDQ112DQ" => Checked(R::tDQ112DQ),
        "tADR" => Output,
        "tDStrain" => Checked(R::tDStrain),
        "tDHtrain" => Checked(R::tDHtrain),
        // the DQ input-to-output switch margin has no signal that marks it in the pin model (the output mode is driven from the DQ[10] sample on): not checked
        "tDHtrain_max" | "tMRZ" => Analog,
        "tCBTRTW" => Checked(R::tCBTRTW),
        "tRST2CBT" => Checked(R::tRST2CBT),
        "tDQ9PW" => Checked(R::tDQ9PW),
        "tDQ11FSP" => Checked(R::tDQ11FSP),
        "tCA2DQ10L" => Checked(R::tCA2DQ10L),
        "tWLVWCKON" => Checked(R::tWLVWCKON),
        "tWLVPEN" | "tWLV_Pulse_Width" | "tWLVO" | "tWLVDQOFF" => Output,
        "tWLVWCKOFF" => Checked(R::tWLVWCKOFF),
        "tWLV_Write" => Checked(R::tWLV_Write),
        "tWCK2CK" => Analog,
        "tRC" => Checked(R::tRC),
        "tRCDw" => Checked(R::tRCDw),
        "tRCDr" => Checked(R::tRCDr),
        "tRPab" => Checked(R::tRPab),
        "tRPpb" => Checked(R::tRPpb),
        "tRAS" => Checked(R::tRAS),
        "tWTP" => Checked(R::nWTP),
        "tRRD" => Checked(R::tRRD),
        "tFAW" => Checked(R::tFAW),
        "tRTP" => Checked(R::nRTP),
        "tWTR_S" => Checked(R::tWTR_S),
        "tWTR_L" => Checked(R::tWTR_L),
        "tPPD" => Checked(R::tPPD),
        "tACU" | "tREFW" | "tREFI" | "tREFIdb" | "tCKb" | "tINIT0" | "BAT" | "ABO_Delay" | "tABO_PW" | "tRRFab" | "tRRFpb" | "ODTLoff" | "tODTUP" | "tPDECSODTOFF" | "tPDXCSODTON"
        | "tODTon" | "tODToff" | "tFC_Short" => match name {
            "tFC_Short" => Checked(R::tFC),
            "tODTUP" | "tPDECSODTOFF" | "tPDXCSODTON" | "tODTon" | "tODToff" | "ODTLoff" => Analog,
            _ => Input,
        },
        "tFC_Long" => Checked(R::tFC),
        "tCKFSPE" | "tCKFSPX" => Checked(R::tFC),
        "tRFCab" | "tRFCdb" => Input, // per-density values (Table 300) live in generated::TRFC_NS; the [[param]] row is TBD
        "tdbR2dbR_S" => Checked(R::tdbR2dbR_S),
        "tdbR2dbR_L" => Checked(R::tdbR2dbR_L),
        "tdbR2act" => Checked(R::tdbR2act),
        "REF(postpone)" => Checked(R::tREFI_postpone),
        "tESPD" => Input,
        "tSR" => Checked(R::tSR),
        "tXSR" => Checked(R::tXSR),
        "tSRECK" => Checked(R::tSRECK),
        "tCKSSR" => Checked(R::tCKSSR),
        "tCSLCK" => Checked(R::tCSLCK),
        "tWCKSTOP" => Checked(R::tWCKSTOP),
        "tXPNT" => Checked(R::tXPNT),
        "tCKRESNC" => Analog,
        "tSRX_MR" => Checked(R::tSRX_MR),
        "tCSPD" => Checked(R::tCSPD),
        "tCMDPD" => Checked(R::tCMDPD),
        "tCKCSH" => Checked(R::tCKCSH),
        "tCACSH" | "tCSCAL" => Analog,
        "tXP" => Checked(R::tXP),
        "tCSH" => Checked(R::tCSH),
        "tCSL" => Checked(R::tCSL),
        "tMRWPD" => Checked(R::tMRWPD),
        "tZQPD" => Checked(R::tZQPD),
        "tOSCPD" => Checked(R::osc_lost),
        "tOSCODQI" | "tOSCODQO" | "tOSCINT" => Analog,
        "PDE(read)" => Checked(R::PDE_read),
        "PDE(write)" => Checked(R::PDE_write),
        "PDE(pre)" => Checked(R::PDE_pre),
        "tMRRI" => Input,
        "tMRR" => Checked(R::tMRR),
        "tMRW" => Checked(R::tMRW),
        "tMRD" => Checked(R::tMRD),
        "tCKSNCPRE" => Checked(R::tCKSNCPRE),
        "tCKSNC" => Checked(R::tCKSNC),
        "tCKSNOFF" => Checked(R::tCKSNOFF),
        "tCASOFF2WS" => Checked(R::tCASOFF2WS),
        "tVRCG_ENABLE" | "tVRCG_DISABLE" => Checked(R::tVRCG),
        "tVREFCS_Short" | "tVREFCS_Long" => Checked(R::tVREFCS),
        "tVREFCA_Short" | "tVREFCA_Long" => Checked(R::tVREFCA),
        "tVREFDQ_Short" | "tVREFDQ_Long" => Checked(R::tVREFDQ),
        "tVREFCS_Weak" | "tVREFCA_Weak" | "tVREFDQ_Weak" => Analog,
        "tINIT1" => Checked(R::tINIT1),
        "tINIT2" => Checked(R::tINIT2),
        "tINIT3" => Checked(R::tINIT3),
        "tINIT4" => Checked(R::tINIT4),
        "tINIT5" => Checked(R::tINIT5),
        "tZQLAT" => Checked(R::tZQLAT),
        "tPW_RESET" => Checked(R::tPW_RESET),
        "tCKPGM" | "tPGM" | "tPGM_Exit" | "tPGMPST" | "tPGM_sPPR" | "tPGM_EXT" | "tPGMPST_sPPR" => Analog,
        "tRFMab" => Checked(R::tRFMab),
        "tRFMpb" => Checked(R::tRFMpb),
        "tABO_ACT" => Checked(R::tABO_ACT),
        "PRAC(limit alert)" | "tPAR_Alert_ON" => Output,
        "tSELF_TEST" | "tSELF_REPAIR" | "tLBDLY" => Analog,
        "tWCK2DQI_HF" | "tWCK2DQI_LF" | "tWCK2DQI_LF_L" | "tWCK2DQI_temp" | "tWCK2DQI_volt" => Analog,
        "tWCK2DQO_HF" | "tWCK2DQO_LF" | "tWCK2DQO_LF_L" | "tWCK2DQO_temp" | "tWCK2DQO_volt" => Output,
        "tDQSQ" | "tQW" | "tjitRDQS" => Output,
        "tCK(avg)" | "tCH(avg)" | "tCL(avg)" | "tCK(abs)" | "tCH(abs)" | "tCL(abs)" | "tJIT(per)" | "tJIT(cc)" | "tWCK(avg)" | "tWCKH(avg)" | "tWCKL(avg)" | "tWCKH(abs)" | "tWCKL(abs)"
        | "tJIT(per)_WCK" | "tJIT(cc)_WCK" => Clock,
        _ => return None,
    })
}
