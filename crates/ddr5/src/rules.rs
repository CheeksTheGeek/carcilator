// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check is a named [`Rule`] with its JESD79-5 source, and every `timing.toml` parameter is classified
//! ([`classify_param`]) as checked by a rule, produced by the device (an output guarantee), or an input-quality / unmodelled row
//! with a stated reason. The catalogue gate (`tests/catalogue.rs`) fails when a parameter is unclassified.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Bank/command sequencing and refresh/power.
    Core,
    /// Training, CRC, PDA, ... features.
    Feature,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $owner:ident, $src:expr)),* $(,)?) => {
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
    // ---- bank / command sequencing
    tRCD => ("tRCD", Core, "JESD79-5 (2020 Jul) 10 Tables 467-475 (tRCD); 4.7"),
    tRP => ("tRP", Core, "JESD79-5 (2020 Jul) 10 Tables 467-475 (tRP); 4.7.2"),
    tRAS => ("tRAS", Core, "JESD79-5 (2020 Jul) 10 Tables 467-475 (tRAS min)"),
    tRAS_max => ("tRAS(max)", Core, "JESD79-5 (2020 Jul) 10 Tables 467-475 (tRAS max = 5 x tREFI1)"),
    tRC => ("tRC", Core, "JESD79-5 (2020 Jul) 10 Tables 467-475 (tRC)"),
    tRRD_S => ("tRRD_S", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tRRD_S)"),
    tRRD_L => ("tRRD_L", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tRRD_L)"),
    tFAW => ("tFAW", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tFAW_1K/2K)"),
    tCCD_S => ("tCCD_S", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tCCD_S); 4.7.4 Tables 254, 257"),
    tCCD_L => ("tCCD_L", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tCCD_L); 4.7.4 Table 253; MR13 Table 53"),
    tCCD_L_WR => ("tCCD_L_WR", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tCCD_L_WR); 4.7.4 Tables 255-256; MR13 Table 53"),
    tCCD_L_WR2 => ("tCCD_L_WR2", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tCCD_L_WR2); 4.7.4 Table 256 (x8/x16 BL16 non-partial write)"),
    tCCD_BL32 => ("tCCD(BL32)", Core, "JESD79-5 (2020 Jul) 4.7.4 Tables 253-257 (BL32 followed by any: 16 clocks)"),
    tWTR_S => ("tWTR_S", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tWTR_S); 4.7.4 Table 252"),
    tWTR_L => ("tWTR_L", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tWTR_L); 4.7.4 Table 252"),
    tWTRA => ("tWTRA", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tWTRA = tWR - tRTP); 4.7.4 Table 252 note 5"),
    tRTW => ("tRTW", Core, "JESD79-5 (2020 Jul) 4.7.4 Table 252 (read to write)"),
    tRTP => ("tRTP", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tRTP); MR6 Table 38"),
    tWR => ("tWR", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tWR); MR6 Table 38; 4.7 Fig 39 note 3"),
    tPPD => ("tPPD", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tPPD)"),
    // ---- mode registers and MPC
    tMRD => ("tMRD", Core, "JESD79-5 (2020 Jul) 3.4 Table 20 (tMRD); Table 22"),
    tMRW => ("tMRW", Core, "JESD79-5 (2020 Jul) 3.4 Table 20 (tMRW); Table 22"),
    tMRR => ("tMRR", Core, "JESD79-5 (2020 Jul) 3.4 Table 20 (tMRR); Table 22"),
    tMPC_Delay => ("tMPC_Delay", Core, "JESD79-5 (2020 Jul) 4.15.3 Table 293 (tMPC_Delay = tMRD)"),
    tVrefCA_Delay => ("tVrefCA_Delay", Core, "JESD79-5 (2020 Jul) 4.24 Table 331 (tVrefCA_Delay = tMRD)"),
    tVrefCS_Delay => ("tVrefCS_Delay", Core, "JESD79-5 (2020 Jul) 4.25 Table 333 (tVrefCS_Delay = tMRD)"),
    mr_all_idle => ("MRW(all banks idle)", Core, "JESD79-5 (2020 Jul) 3.4 Table 20 note 1 (MRR and MRW are not allowed with pages open)"),
    mr_reserved => ("MR(reserved)", Core, "JESD79-5 (2020 Jul) 3.5 Tables 26-120 (reserved codes, read-only registers)"),
    mr_cl => ("MR(CL)", Core, "JESD79-5 (2020 Jul) 3.5.2 Table 26; 10 Tables 467-475 (CL of the bin)"),
    mr_wr => ("MR(WR)", Core, "JESD79-5 (2020 Jul) 3.5.8 Table 38 (WR codes); tWR = 30 ns (note 1)"),
    mr_rtp => ("MR(tRTP)", Core, "JESD79-5 (2020 Jul) 3.5.8 Table 38 (tRTP codes; tRTP = 7.5 ns, note 2)"),
    mr_tccd_l => ("MR(tCCD_L)", Core, "JESD79-5 (2020 Jul) 3.5.15 Table 53 (MR13 must cover the AC-table tCCD_L)"),
    tDFE => ("tDFE", Core, "JESD79-5 (2020 Jul) 3.4.4 Table 20 note 2 (DFE mode register write update delay 80 ns; the commands it blocks are defined here: RD / WR)"),
    mr_odtl => ("MR(ODTL)", Core, "JESD79-5 (2020 Jul) 5.3.1 Table 386 (ODTLoff - ODTLon >= BL/2: the ODTLoff offset may not be below the ODTLon offset of MR37 / MR38 / MR39)"),
    mr_combination => ("MR(combination)", Core, "JESD79-5 (2020 Jul) 3.5.7 Table 36 (DM only x8/x16, TDQS x8), 4.37.1 (write CRC and DM exclusive)"),
    tMPSMX => ("tMPSMX", Core, "JESD79-5 (2020 Jul) 4.12.4 Table 277 (tMPSMX = tMRD: MPSM exit to the first valid command)"),
    // ---- refresh
    tRFC1 => ("tRFC1", Core, "JESD79-5 (2020 Jul) 4.13.4 Table 282 (tRFC1); 4.13.3 Table 280"),
    tRFC2 => ("tRFC2", Core, "JESD79-5 (2020 Jul) 4.13.4 Table 282 (tRFC2); Table 280"),
    tRFCsb => ("tRFCsb", Core, "JESD79-5 (2020 Jul) 4.13.4 Table 282 (tRFCsb); Table 280"),
    tREFSBRD => ("tREFSBRD", Core, "JESD79-5 (2020 Jul) 4.13.5 Table 284 (tREFSBRD); Table 280"),
    refsb_mode => ("REFsb(mode)", Core, "JESD79-5 (2020 Jul) 4.13.3 (REFsb valid only in FGR mode, MR4 OP[4] = 1)"),
    tREFI_postpone => ("tREFI(postpone)", Core, "JESD79-5 (2020 Jul) 4.13.6 (at most 4 REFab postponed: 5 x tREFI1 between refreshes)"),
    tREFI_burst => ("tREFI(burst)", Core, "JESD79-5 (2020 Jul) 4.13.6 (at most 5 REFab within 1 x tREFI1)"),
    RAAMMT => ("RAAMMT", Core, "JESD79-5 (2020 Jul) 4.41 Table 379 (no ACT to a bank whose RAA count has reached RAAMMT)"),
    tRFM => ("tRFM", Core, "JESD79-5 (2020 Jul) 4.41 Table 378 (tRFM1/tRFM2/tRFMsb,min = tRFC1/tRFC2/tRFCsb,min)"),
    // ---- self refresh / power down
    tXS => ("tXS", Core, "JESD79-5 (2020 Jul) 4.9 Table 270 (tXS = tRFC1)"),
    tXS_DLL => ("tXS_DLL", Core, "JESD79-5 (2020 Jul) 4.9 Table 270 (tXS_DLL = tDLLK)"),
    tCSL => ("tCSL", Core, "JESD79-5 (2020 Jul) 4.9 Table 270 (self-refresh CS_n low pulse width)"),
    tCSL_SRexit => ("tCSL_SRexit", Core, "JESD79-5 (2020 Jul) 4.9 Table 270 (SRX: 3 NOPs, CS_n low 3 nCK)"),
    tPD => ("tPD", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (tPD)"),
    tXP => ("tXP", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (tXP)"),
    tACTPDEN => ("tACTPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272"),
    tPRPDEN => ("tPRPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272"),
    tREFPDEN => ("tREFPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272"),
    tRDPDEN => ("tRDPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (RL + RBL/2 + 1)"),
    tWRPDEN => ("tWRPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (WL + WBL/2 + tWR/tCK + 1)"),
    tWRAPDEN => ("tWRAPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (WL + WBL/2 + WR + 1)"),
    tMRRPDEN => ("tMRRPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (RL + 8 + 1)"),
    tMRWPDEN => ("tMRWPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (tMRD)"),
    tMPCPDEN => ("tMPCPDEN", Core, "JESD79-5 (2020 Jul) 4.10 Table 272 (tMPC_delay)"),
    // ---- ZQ, DLL
    tZQCAL => ("tZQCAL", Core, "JESD79-5 (2020 Jul) 4.23 Table 329 (tZQCAL)"),
    tZQLAT => ("tZQLAT", Core, "JESD79-5 (2020 Jul) 4.23 Table 329 (tZQLAT)"),
    zq_order => ("ZQ(order)", Core, "JESD79-5 (2020 Jul) 4.23 (ZQCal Latch only after ZQCal Start)"),
    tDLLK => ("tDLLK", Core, "JESD79-5 (2020 Jul) 3.5.15 Table 53 (tDLLK); 3.3.1 Table 11 flow"),
    // ---- initialization
    tINIT1 => ("tINIT1", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tINIT1)"),
    tPW_RESET => ("tPW_RESET", Core, "JESD79-5 (2020 Jul) 3.3.2 Table 12 (tPW_RESET)"),
    tINIT2 => ("tINIT2", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tINIT2: CS_n low before RESET_n high)"),
    tINIT3 => ("tINIT3", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tINIT3: CS_n low after RESET_n high)"),
    tINIT4 => ("tINIT4", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tINIT4)"),
    tINIT5 => ("tINIT5", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tINIT5)"),
    tXPR => ("tXPR", Core, "JESD79-5 (2020 Jul) 3.3.1 Table 11 (tXPR = tXS)"),
    // ---- state, protocol
    state => ("STATE", Core, "JESD79-5 (2020 Jul) 3.1, 4.7-4.13 (command not legal in the bank/rank state)"),
    cmd_rfu => ("CMD(RFU)", Core, "JESD79-5 (2020 Jul) 4.1 Table 241 (RFU rows)"),
    cs_second => ("CS_n(2nd cycle)", Core, "JESD79-5 (2020 Jul) 4.1 Table 241 notes 8, 11 (CS_n LOW in the second cycle of a two-cycle command)"),
    cs_2n => ("CS_n(2N)", Core, "JESD79-5 (2020 Jul) 4.33 Table 353 (2N mode: no two consecutive CS_n low outside the listed cases)"),
    x_cmd => ("X(command/address)", Core, "DD4; JESD79-5 (2020 Jul) 4.1 Table 241 note 1 (V = a defined logic level)"),
    x_clock => ("X(clock)", Core, "DD4; JESD79-5 (2020 Jul) 2.5 Table 3 (CK_t/CK_c, RESET_n)"),
    x_data => ("X(write data)", Core, "DD4; JESD79-5 (2020 Jul) 4.7 (DQ/DM_n/DQS in a write burst)"),
    tCK_avg => ("tCK(avg)", Core, "JESD79-5 (2020 Jul) 13.3 Tables 520-522 (tCK(avg)); average over 200 cycles"),
    tDQSS => ("tDQSS", Core, "JESD79-5 (2020 Jul) 4.21 Table 323 (tDQSoffset +-0.5 tCK around CWL); window defined here as the limit"),
    tWPRE => ("tWPRE(pattern)", Core, "JESD79-5 (2020 Jul) 3.5.10 Table 40 (write preamble pattern); 4.4 Table 248"),
    // ---- features
    mpc_cs => ("MPC(CS_n)", Feature, "JESD79-5 (2020 Jul) 4.15.3 Table 293 (tMPC_CS) + MR2 OP[4]"),
    tMC_MPC_Setup => ("tMC_MPC_Setup", Feature, "JESD79-5 (2020 Jul) 4.15.3 Table 293"),
    tMC_MPC_Hold => ("tMC_MPC_Hold", Feature, "JESD79-5 (2020 Jul) 4.15.3 Table 293"),
    crc_write => ("CRC(write)", Feature, "JESD79-5 (2020 Jul) 4.37 (write CRC error)"),
    pda_select => ("PDA(select)", Feature, "JESD79-5 (2020 Jul) 4.16 Table 295 (commands that need PDA select)"),
    wl_mode => ("WL(mode)", Feature, "JESD79-5 (2020 Jul) 4.21 (MRR not supported during write leveling)"),
    tCATM_Entry => ("tCATM_Entry", Feature, "JESD79-5 (2020 Jul) 4.19 Table 312"),
    tCATM_Exit_Delay => ("tCATM_Exit_Delay", Feature, "JESD79-5 (2020 Jul) 4.19 Table 312"),
    tCATM_CS_Exit => ("tCATM_CS_Exit", Feature, "JESD79-5 (2020 Jul) 4.19 Table 312"),
    tCSTM_Entry => ("tCSTM_Entry", Feature, "JESD79-5 (2020 Jul) 4.20 Table 318"),
    tCSTM_Exit_Delay => ("tCSTM_Exit_Delay", Feature, "JESD79-5 (2020 Jul) 4.20 Table 318"),
    ppr_guard => ("PPR(guard key)", Feature, "JESD79-5 (2020 Jul) 4.29 Table 340 (four MR24 MRWs in order right after the MR23 enable; no interruption, CW = L)"),
    ppr_entry => ("PPR(entry)", Feature, "JESD79-5 (2020 Jul) 4.29.1.1 steps 2-3, 4.29.2 (all banks idle, CRC off, hPPR and sPPR not together, sPPR cleared before hPPR)"),
    ppr_cmd => ("PPR(command)", Feature, "JESD79-5 (2020 Jul) 4.29.1.1 / 4.29.2.1 (only ACT, WRA (hPPR) / WR (sPPR), PRE and, for hPPR, REF between the guard key and the exit)"),
    ppr_select => ("PPR(select)", Feature, "JESD79-5 (2020 Jul) 4.29.1.1 step 7, 4.29.2.1 step 8 (DQ all low selects the device, all high deselects it; anything else is unknown)"),
    tPGMa => ("tPGMa", Feature, "JESD79-5 (2020 Jul) 4.29.1.2 Table 342 (hPPR programming time x4/x8, 1000 ms)"),
    tPGMb => ("tPGMb", Feature, "JESD79-5 (2020 Jul) 4.29.1.2 Table 342 (hPPR programming time x16, 2000 ms)"),
    tPGM_sPPR => ("tPGM_sPPR", Feature, "JESD79-5 (2020 Jul) 4.29.2.1 Table 344 (sPPR programming time WL + 8 tCK + tWR)"),
    tPGM_Exit => ("tPGM_Exit", Feature, "JESD79-5 (2020 Jul) 4.29.1.2 Table 342 / 4.29.2.1 Table 344 (PRE to the MR23 exit: tRP)"),
    tPGMPST => ("tPGMPST", Feature, "JESD79-5 (2020 Jul) 4.29.1.2 Table 342 (hPPR exit to the next valid command: 50 us)"),
    tPGMPST_sPPR => ("tPGMPST_sPPR", Feature, "JESD79-5 (2020 Jul) 4.29.2.1 Table 344 (sPPR exit to the next valid command: tMRD)"),
    ecs_manual =>("ECS(manual)", Feature, "JESD79-5 (2020 Jul) 4.36 / 4.36.1 (a manual ECS operation needs MR14 OP[7] = 1)"),
    ecs_config => ("ECS(mode change)", Feature, "JESD79-5 (2020 Jul) 4.36.1 / 4.36.3 (MR14 OP[7], OP[5] and MR15 OP[3] may not change after the first ECS operation unless followed by a reset)"),
    tECSc => ("tECSc", Feature, "JESD79-5 (2020 Jul) 4.36.2 Table 357"),
    rd_train_mode => ("RDTRAIN(mode)", Feature, "JESD79-5 (2020 Jul) 4.17-4.18 (read training only through MRR; CRC disabled)"),
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub time_ps: i64,
    pub rule: Rule,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DDR5 violation [{}] @{} ps: {} ({})", self.rule.name(), self.time_ps, self.msg, self.rule.src())
    }
}

/// How a timing.toml parameter is accounted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Checked by this rule.
    Checked(Rule),
    /// A guarantee the device itself produces (output timing) or a limit that composes other rules; the reason is stated.
    Produced(&'static str),
    /// Not modelled (electrical / vendor / out of scope), reason stated.
    Unmodelled(&'static str),
}

pub fn classify_param(name: &str) -> Option<Class> {
    use Class::*;
    use Rule as R;
    Some(match name {
        "tCK(avg)" => Checked(R::tCK_avg),
        "tCCD_L" => Checked(R::tCCD_L),
        "tCCD_L_WR" => Checked(R::tCCD_L_WR),
        "tCCD_L_WR2" => Checked(R::tCCD_L_WR2),
        "tCCD_S" => Checked(R::tCCD_S),
        "tRRD_S(2K)" | "tRRD_S(1K)" => Checked(R::tRRD_S),
        "tRRD_L(2K)" | "tRRD_L(1K)" => Checked(R::tRRD_L),
        "tFAW_2K" | "tFAW_1K" => Checked(R::tFAW),
        "tWTR_S" => Checked(R::tWTR_S),
        "tWTR_L" => Checked(R::tWTR_L),
        "tWTRA" => Checked(R::tWTRA),
        "tRTP" => Checked(R::tRTP),
        "tPPD" => Checked(R::tPPD),
        "tWR" => Checked(R::tWR),
        "tAA" => Produced("read latency CL of the bin (MR0) is checked by MR(CL); tAA = CL x tCK is the device's read data time"),
        "tRCD" => Checked(R::tRCD),
        "tRP" => Checked(R::tRP),
        "tRC" => Checked(R::tRC),
        "tRAS" => Checked(R::tRAS),
        "tMRR" => Checked(R::tMRR),
        "tMRR_p" => Unmodelled("read-pattern to read-pattern MRR spacing: covered by tMRR (>= 16 nCK > 8 nCK)"),
        "tMRW" => Checked(R::tMRW),
        "tMRD" => Checked(R::tMRD),
        "tDFE" => Checked(R::tDFE),
        "tMPC_Delay" => Checked(R::tMPC_Delay),
        "tMC_MPC_Setup" => Checked(R::tMC_MPC_Setup),
        "tMC_MPC_Hold" => Checked(R::tMC_MPC_Hold),
        "tMPC_CS" => Checked(R::mpc_cs),
        "tVrefCA_Delay" => Checked(R::tVrefCA_Delay),
        "tVrefCA_CS" => Checked(R::mpc_cs),
        "tVrefCS_Delay" => Checked(R::tVrefCS_Delay),
        "tVrefCS_CS" => Checked(R::mpc_cs),
        "tCPDED" => Unmodelled("command pass disable delay: the model enters power down / self refresh at the PDE/SRE edge and the host owes DES, not a decode"),
        "tCSL" => Checked(R::tCSL),
        "tCSH_SRexit" => Unmodelled("SRX CS_n high pulse width: the model detects SRX by 3 low NOP cycles (tCSL_SRexit)"),
        "tCSL_SRexit" => Checked(R::tCSL_SRexit),
        "tCKSRX" => Unmodelled("input clock stability before SRX: no clock-stop model"),
        "tCKLCS" => Unmodelled("valid clock after SRE: no clock-stop model"),
        "tCASRX" => Unmodelled("0 ns"),
        "tXS" => Checked(R::tXS),
        "tXS_DLL" => Checked(R::tXS_DLL),
        "tCSL_VrefCA_FreqChg" => Unmodelled("SREF frequency change: tVrefCA_time is not defined numerically (UNRESOLVED)"),
        "tPD" => Checked(R::tPD),
        "tXP" => Checked(R::tXP),
        "tACTPDEN" => Checked(R::tACTPDEN),
        "tPRPDEN" => Checked(R::tPRPDEN),
        "tREFPDEN" => Checked(R::tREFPDEN),
        "tRDPDEN" => Checked(R::tRDPDEN),
        "tWRPDEN" => Checked(R::tWRPDEN),
        "tWRAPDEN" => Checked(R::tWRAPDEN),
        "tMRRPDEN" => Checked(R::tMRRPDEN),
        "tMRWPDEN" => Checked(R::tMRWPDEN),
        "tMPCPDEN" => Checked(R::tMPCPDEN),
        "tMPSMX" => Checked(R::tMPSMX),
        "tRFC1" => Checked(R::tRFC1),
        "tRFC2" => Checked(R::tRFC2),
        "tRFCsb" => Checked(R::tRFCsb),
        "tREFSBRD" => Checked(R::tREFSBRD),
        "tREFI1" | "tREFI2" | "tREFIsb" => Checked(R::tREFI_postpone),
        "tECSc" => Checked(R::tECSc),
        "tCRC_ALERT" => Produced("ALERT_n assertion delay after a CRC error: produced by the device (alert_n output)"),
        "CRC_ALERT_PW" => Produced("ALERT_n pulse width: produced by the device"),
        "tZQCAL" => Checked(R::tZQCAL),
        "tZQLAT" => Checked(R::tZQLAT),
        "tSDOn" => Produced("MRW to DQS driven: the device drives DQS at the next CK edge (max limit is a guarantee)"),
        "tSDOff" => Produced("MRW to DQS disabled: the device stops driving DQS at the MRW + tSDOff; its max is a guarantee"),
        "tCont_Exit" | "tCont_Exit_Delay" => Unmodelled("continuous burst read-training exit (MR25 OP[3]): the continuous burst mode is not modelled"),
        "tCATM_Entry" => Checked(R::tCATM_Entry),
        "tCATM_Exit" | "tCATM_Valid" | "tCATM_DQ_Window" => Produced("CA training output timing: DQ is produced combinationally at the sampling edge"),
        "tCATM_Exit_Delay" => Checked(R::tCATM_Exit_Delay),
        "tCATM_CS_Exit" => Checked(R::tCATM_CS_Exit),
        "tCSTM_Entry" => Checked(R::tCSTM_Entry),
        "tCSTM_Min_to_MPC_exit" => Unmodelled("min CS pulse to exit MPC spacing in CS training is host-side only"),
        "tCSTM_Exit" | "tCSTM_Valid" | "tCSTM_DQ_Window" => Produced("CS training output timing: DQ is produced at the sampling edge"),
        "tCSTM_Exit_Delay" => Checked(R::tCSTM_Exit_Delay),
        "tWLPEN" | "tWLO" | "tWLOE" => Produced("write leveling output timing: DQ feedback is produced at the DQS edge"),
        "tDQSoffset" => Checked(R::tDQSS),
        "tWL_Pulse_Width" => Unmodelled("internal write leveling pulse width: not visible at the pins"),
        "tWLS/H" => Unmodelled("write leveling setup/hold window: DQS is sampled at an exact CK crossing (zero-width)"),
        "tWPRE_EN_2tCK" | "tWPRE_EN_3tCK" | "tWPRE_EN_4tCK" => Checked(R::tWPRE),
        "tDQSH_pre" | "tDQSL_pre" => Checked(R::tWPRE),
        "tDQSCK" | "tDQSCKi" => Produced("read DQS output placement: the model drives DQS edge aligned with CK (tDQSCK = 0)"),
        "tPDA_DQS_DELAY" | "tPDA_S" | "tPDA_H" | "tPDA_DELAY" => Unmodelled("PDA DQ strobing: PDA is carried by MPC opcodes; the DQ0-based select is checked as state"),
        "tPGMa" => Checked(R::tPGMa),
        "tPGMb" => Checked(R::tPGMb),
        "tPGM_Exit" => Checked(R::tPGM_Exit),
        "tPGMPST" => Checked(R::tPGMPST),
        "tPGM_sPPR" => Checked(R::tPGM_sPPR),
        "tPGMPST_sPPR" => Checked(R::tPGMPST_sPPR),
        "tINIT0" => Unmodelled("power ramp: no supply model"),
        "tINIT1" => Checked(R::tINIT1),
        "tINIT2" => Checked(R::tINIT2),
        "tINIT3" => Checked(R::tINIT3),
        "tINIT4" => Checked(R::tINIT4),
        "tINIT5" => Checked(R::tINIT5),
        "tXPR" => Checked(R::tXPR),
        "tPW_RESET" => Checked(R::tPW_RESET),
        "tRST_ADC" => Produced("ODT off after RESET_n: outputs are Hi-Z immediately"),
        "tDLLK" => Checked(R::tDLLK),
        _ => return None,
    })
}
