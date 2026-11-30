// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry (docs/design/gddr6.md G5): every check the model performs is a named [`Rule`] with its JESD250D source and the origin of its number
//! ([`Basis`]): printed in the standard, computed by a printed formula, DEFINED HERE (Table 73 leaves most numbers to the vendor), or a protocol rule
//! without a number.

use std::fmt;

/// Where the limit of a rule comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// A number printed in JESD250D.
    Spec,
    /// Computed by a formula the standard prints (Table 53, notes).
    Formula,
    /// DEFINED HERE (the standard leaves the number to the vendor datasheet; `timing.toml` src = "defined").
    Defined,
    /// A legality rule with no number.
    Protocol,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $basis:ident, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn basis(self) -> Basis { match self { $(Rule::$id => Basis::$basis),* } }
            /// JESD250D citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_name(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.name() == n) }
        }
    };
}

rules! {
    // ---- bank / command sequencing
    tRC => ("tRC", Defined, "JESD250D §8.9 Table 73 (p.161); §7.5"),
    tRAS => ("tRAS", Defined, "JESD250D §8.9 Table 73 (p.161) note 29; §7.15"),
    tRAS_max => ("tRAS(max)", Spec, "JESD250D §8.9 Table 73 (p.161): 9 x tREFI"),
    tRP => ("tRP", Defined, "JESD250D §8.9 Table 73 (p.161); §7.15"),
    tPPD => ("tPPD", Defined, "JESD250D §8.9 Table 73 (p.161); §7.23 Table 53 (p.135)"),
    tRCDRD => ("tRCDRD", Defined, "JESD250D §8.9 Table 73 (p.161); §7.10"),
    tRCDWR => ("tRCDWR", Defined, "JESD250D §8.9 Table 73 (p.161); §7.7"),
    tRCDRTR => ("tRCDRTR", Defined, "JESD250D §8.9 Table 73 (p.161); §5.4"),
    tRCDWTR => ("tRCDWTR", Defined, "JESD250D §8.9 Table 73 (p.161); §5.5"),
    tRCDLTR => ("tRCDLTR", Defined, "JESD250D §8.9 Table 73 (p.161); §5.4"),
    tREFTR => ("tREFTR", Defined, "JESD250D §8.9 Table 73 (p.161); §7.17 (p.118)"),
    tRRDL => ("tRRDL", Defined, "JESD250D §8.9 Table 73 (p.161) note 30; §4.3 Table 21"),
    tRRDS => ("tRRDS", Defined, "JESD250D §8.9 Table 73 (p.161) note 31; §4.3 Table 21"),
    tFAW => ("tFAW", Defined, "JESD250D §8.9 Table 73 (p.161) note 32; §7.6"),
    tRREFD => ("tRREFD", Defined, "JESD250D §8.9 Table 73 (p.161) note 33; §7.17"),
    tRTP => ("tRTP", Defined, "JESD250D §8.9 Table 73 (p.161) notes 34, 35; §7.23 Table 53 (p.135)"),
    tWR => ("tWR", Defined, "JESD250D §8.9 Table 73 (p.161); §7.23 Table 53 (p.135): WLmrs + BL/8 + RU(tWR/tCK)"),
    tCCD => ("tCCD", Formula, "JESD250D §4.3 Table 21 (p.20), Figure 9 (p.21); §8.9 Table 73 notes 30, 31, 36, 37; MR3 Figure 34"),
    tCCDMW => ("tCCDMW", Defined, "JESD250D §8.9 Table 73 (p.161); §7.9 (p.97); Table 53 (p.135)"),
    tWTR => ("tWTR", Defined, "JESD250D §7.23 Table 53 (p.135): WLmrs + BL/8 + RU(tWTR/tCK); §8.9 Table 73 notes 30, 31"),
    tLTLTR => ("tLTLTR", Spec, "JESD250D §8.9 Table 73 (p.162): 4 tCK; §5.4 (p.37)"),
    tLTRTR => ("tLTRTR", Defined, "JESD250D §8.9 Table 73 (p.162); §5.4"),
    tRDTLT => ("tRDTLT", Defined, "JESD250D §8.9 Table 73 (p.162); §5.4"),
    tWRTLT => ("tWRTLT", Defined, "JESD250D §8.9 Table 73 (p.162); §5.4"),
    tWTRTR => ("tWTRTR", Defined, "JESD250D §8.9 Table 73 (p.162); §5.5"),
    tWRWTR => ("tWRWTR", Defined, "JESD250D §8.9 Table 73 (p.162); §5.5"),
    // ---- mode registers
    tMRD => ("tMRD", Defined, "JESD250D §8.9 Table 73 (p.163) note 44; §7.4 (p.79)"),
    tMOD => ("tMOD", Defined, "JESD250D §8.9 Table 73 (p.163) note 44; §7.4 (p.79)"),
    tLK => ("tLK", Defined, "JESD250D §8.9 Table 73 (p.163); §5.3 (p.31): PLL/DLL reset to WCK2CK training exit"),
    tDCC => ("tDCC", Defined, "JESD250D §8.9 Table 73 (p.163) note 45; §7.27"),
    tVREF => ("tVREF", Defined, "JESD250D §8.9 Table 73 (p.163) notes 46-49; §6.7 Figure 41"),
    MR_reserved => ("MR(reserved)", Protocol, "JESD250D §6 Figures 29-50 (RFU bits, reserved codes, MR13/MR14)"),
    MR_RL => ("MR(RL)", Protocol, "JESD250D §6.1 (RLmrs 9..54), Figure 30 (p.45)"),
    MR_WL => ("MR(WL)", Protocol, "JESD250D §6.1 Figure 30 (p.45)"),
    MR_WR => ("MR(WR)", Protocol, "JESD250D §6.1 (WR >= RU(tWR/tCK)), Figure 30 (p.45)"),
    MR_CRCRL => ("MR(CRCRL)", Protocol, "JESD250D §6.5 Figure 35 (p.54)"),
    MR_CRCWL => ("MR(CRCWL)", Protocol, "JESD250D §6.5 Figure 35 (p.54)"),
    MR_BG => ("MR(BG)", Protocol, "JESD250D §6.4 Figure 34 (p.52); §8.9 Table 73 notes 3, 4"),
    MR_combination => ("MR(combination)", Protocol, "JESD250D §6.3 (RDQS mode ignores CRC), §6.5; §5.4 (DBI and CRC training prerequisites)"),
    MR_MRE => ("MR(MRE)", Protocol, "JESD250D §6.15 Figure 50 (p.74)"),
    BG_required => ("BG(required)", Defined, "JESD250D §8.9 Table 73 (p.159) note 4; §4.3 (p.20)"),
    tCCDL3_fmax => ("tCCDL3(fCKBG3)", Defined, "JESD250D §8.9 Table 73 (p.159) notes 3, 4"),
    fCKPIN => ("fCKPIN", Defined, "JESD250D §8.9 Table 73 (p.159) note 5"),
    fCKRDQS => ("fCKRDQS", Defined, "JESD250D §8.9 Table 73 (p.159) note 6"),
    fCKVREFC2 => ("fCKVREFC2", Defined, "JESD250D §8.9 Table 73 (p.159) note 6"),
    fCKVREFD2 => ("fCKVREFD2", Defined, "JESD250D §8.9 Table 73 (p.159) note 7"),
    fCKAUTOSYNC => ("fCKAUTOSYNC", Defined, "JESD250D §8.9 Table 73 (p.159) note 8"),
    fCKLP1 => ("fCKLP1", Defined, "JESD250D §8.9 Table 73 (p.159) note 9"),
    fCKLF => ("fCKLF", Defined, "JESD250D §8.9 Table 73 (p.159) note 10"),
    // ---- refresh
    tRFC => ("tRFC", Defined, "JESD250D §8.9 Table 73 (p.162); §7.17 (p.116)"),
    tREFI_postpone => ("tREFI(postpone)", Spec, "JESD250D §7.17 (p.118), Figure 94; Table 73 note 42 (at most 8 REFab postponed, 9 x tREFI)"),
    tREFI_burst => ("tREFI(burst)", Spec, "JESD250D §7.17 (p.118): at most 9 REFab within tREFI"),
    tREFIPB => ("tREFIPB", Formula, "JESD250D §8.9 Table 73 (p.163): tREFI/16 (REFpb), tREFI/8 (REFp2b); §7.17"),
    tABREF => ("tABREF", Spec, "JESD250D §8.9 Table 73 (p.163) note 43 (interpretation: README Unresolved 2)"),
    tKO => ("tKO", Defined, "JESD250D §8.9 Table 73 (p.163); §6.2 (p.48): only NOP for tKO after REFab"),
    REFpb_set => ("REFpb(set)", Protocol, "JESD250D §7.17 (p.120): a bank may not be refreshed twice before all 16 / 8 of a set are done"),
    REFpb_mr8 => ("REFpb(MR8 change)", Protocol, "JESD250D §7.17 (p.121): MR8 OP7 only changes between complete sets"),
    // ---- self refresh / power down
    tCKESR => ("tCKESR", Defined, "JESD250D §8.9 Table 73 (p.162) note 55; §7.19"),
    tHSRF => ("tHSRF", Defined, "JESD250D §8.9 Table 73 (p.162); §7.20"),
    tCKSRE => ("tCKSRE", Spec, "JESD250D §8.9 Table 73 (p.162): 10 tCK; §7.19"),
    tCKSRX => ("tCKSRX", Spec, "JESD250D §8.9 Table 73 (p.162): 10 tCK; §7.19"),
    tXS => ("tXS", Defined, "JESD250D §8.9 Table 73 (p.162) notes 41, 54; §7.19"),
    tXP => ("tXP", Defined, "JESD250D §8.9 Table 73 (p.163) note 54; §7.22"),
    tXHP => ("tXHP", Spec, "JESD250D §8.9 Table 73 (p.162): 10 ns; §7.20"),
    tXSH => ("tXSH", Spec, "JESD250D §8.9 Table 73 (p.162): 500 us; §7.20"),
    tHEX => ("tHEX", Spec, "JESD250D §8.9 Table 73 (p.163): 2 ms; §7.21"),
    tCPDED => ("tCPDED", Spec, "JESD250D §8.9 Table 73 (p.163) note 52: 10 tCK of NOP after PDE/SRE"),
    tPD_max => ("tPD(max)", Spec, "JESD250D §8.9 Table 73 (p.163): 9 x tREFI"),
    tACTPDE => ("tACTPDE", Spec, "JESD250D §8.9 Table 73 (p.162): 2 tCK; §7.22"),
    tPREPDE => ("tPREPDE", Spec, "JESD250D §8.9 Table 73 (p.162): 2 tCK; §7.22"),
    tREFPDE => ("tREFPDE", Spec, "JESD250D §8.9 Table 73 (p.162): max(4 ns, 4 tCK); §7.22"),
    tMRSPDE => ("tMRSPDE", Formula, "JESD250D §8.9 Table 73 (p.162): tMOD(min); §7.22"),
    tRDSRE => ("tRDSRE", Formula, "JESD250D §8.9 Table 73 (p.162) note 39: read data and CRC out before SRE/PDE"),
    tWRSRE => ("tWRSRE", Formula, "JESD250D §8.9 Table 73 (p.162) note 40: write data and CRC done before SRE/PDE"),
    CKE_access => ("CKE(access)", Protocol, "JESD250D §7.22 (p.131): CKE_n low during an access"),
    tCKE => ("tCKE", Defined, "JESD250D §8.9 Table 73 (p.160) notes 13, 14, 51"),
    tCKEPW => ("tCKEPW", Defined, "JESD250D §8.9 Table 73 (p.160) notes 13, 14, 51, 53"),
    tCKES => ("tCKES", Defined, "JESD250D §8.9 Table 73 (p.160) note 13"),
    tCKEH => ("tCKEH", Defined, "JESD250D §8.9 Table 73 (p.160) note 13"),
    // ---- initialization
    tINIT1 => ("tINIT1", Spec, "JESD250D §3.1 Table 2 (p.12): 200 us"),
    tINIT2 => ("tINIT2", Spec, "JESD250D §3.1 Table 2 (p.12): 1 ms"),
    tINIT3 => ("tINIT3", Spec, "JESD250D §3.1 Table 2 (p.12): 100 tCK"),
    tRES => ("tRES", Spec, "JESD250D §3.2 Table 2 (p.12): 100 ns"),
    tATS => ("tATS", Spec, "JESD250D §3.1 Table 2 (p.12): 10 ns"),
    tATH => ("tATH", Spec, "JESD250D §3.1 Table 2 (p.12): 10 ns"),
    tVALTEMP => ("tVALTEMP", Spec, "JESD250D §3.1 Table 2 (p.12): 1.5 ms"),
    init_order => ("INIT(order)", Protocol, "JESD250D §3.1 steps 7-16 (p.11): CKE_n low after tATH, NOPs until the clock, MRS before use, two REFab"),
    init_ref => ("INIT(REFab)", Protocol, "JESD250D §3.1 step 15 (p.11): two REFab after the MRS sequence"),
    init_no_clock => ("INIT(clock)", Protocol, "JESD250D §3.1 step 8 (p.11): stable CK, never stopped outside self refresh"),
    // ---- state / protocol
    state => ("STATE", Protocol, "JESD250D §7.23 Tables 50-52 (p.132-134): command not legal in the bank / channel state"),
    cmd_illegal => ("CMD(illegal)", Protocol, "JESD250D §7.1 Table 30 (p.76-77): encoding not in the truth table"),
    nop_cat => ("NOP(CAT)", Protocol, "JESD250D §7.3 (p.78): NOP(2)/NOP(3) only during CA training"),
    ce_2ch => ("CE(2ch)", Protocol, "JESD250D §7.1 Table 30 note 6 (p.77): CE shall be HIGH in two channel mode"),
    ca_busy => ("CA(mask cycle)", Protocol, "JESD250D §7.8 (p.88-90): the cycles after WDM/WSM carry mask data; no command may be issued in them"),
    x_cmd => ("X(command)", Protocol, "docs/design/gddr6.md G4; JESD250D §7.1 Table 30 note 1 (V = valid level, not floating)"),
    x_clock => ("X(clock)", Protocol, "docs/design/gddr6.md G4; JESD250D §2.5 (CK/WCK), §3.1 (RESET_n)"),
    x_data => ("X(write data)", Protocol, "docs/design/gddr6.md G4; JESD250D §7.7"),
    bus => ("BUS", Protocol, "JESD250D §7.10, §7.7 (p.94): read data driving while write data is due (bus contention)"),
    cat_cmd => ("CAT(command)", Protocol, "JESD250D §5.2 (p.25): in CA training mode only CAT, MR15 and NOP are decoded"),
    // ---- clocks and strobes
    tCK_min => ("tCK(min)", Defined, "JESD250D §8.9 Table 73 (p.159) tCK / fCK"),
    tCH => ("tCH", Defined, "JESD250D §8.9 Table 73 (p.159)"),
    tCL => ("tCL", Defined, "JESD250D §8.9 Table 73 (p.159)"),
    tWCK_ratio => ("tWCK(ratio)", Formula, "JESD250D §8.9 Table 73 (p.159) note 11: WCK period = tCK/4 (DDR) or tCK/2 (QDR)"),
    tWCKH => ("tWCKH", Defined, "JESD250D §8.9 Table 73 (p.159) note 12"),
    tWCKL => ("tWCKL", Defined, "JESD250D §8.9 Table 73 (p.159) note 12"),
    tAS => ("tAS", Defined, "JESD250D §8.9 Table 73 (p.159) notes 13, 15, 51; §7.2 Figure 52"),
    tAH => ("tAH", Defined, "JESD250D §8.9 Table 73 (p.159) notes 13, 15, 51; §7.2 Figure 52"),
    tAPW => ("tAPW", Defined, "JESD250D §8.9 Table 73 (p.159) notes 13-15, 51"),
    tDIVW => ("tDIVW", Defined, "JESD250D §8.9 Table 73 (p.161) notes 24, 26, 51; §7.7 (p.94), Figure 53"),
    tDIPW => ("tDIPW", Defined, "JESD250D §8.9 Table 73 (p.161) notes 24, 25, 51; §7.7 (p.94)"),
    // ---- WCK2CK / training
    wck2ck_training => ("WCK2CK(trained)", Protocol, "JESD250D §5.1 (p.23), §5.3 (p.28): READ / WRITE only after WCK2CK training"),
    wck2ck_entry => ("WCK2CK(entry)", Protocol, "JESD250D §5.3 (p.28): all banks idle, no command in progress, training MRS conditions"),
    tWCK2MRS => ("tWCK2MRS", Defined, "JESD250D §8.9 Table 73 (p.160); §5.3 Example 2 (p.33)"),
    tMRSTWCK => ("tMRSTWCK", Defined, "JESD250D §8.9 Table 73 (p.160) note 16; §5.3 Example 2"),
    tWCK2TR => ("tWCK2TR", Defined, "JESD250D §8.9 Table 73 (p.160); §5.3 Example 2"),
    tWCK2CKSYNC => ("tWCK2CKSYNC", Defined, "JESD250D §8.9 Table 73 (p.160) note 19; §5.3 (p.31)"),
    tWCK2CK => ("tWCK2CK", Defined, "JESD250D §8.9 Table 73 (p.160) note 20; §5.3 (p.31)"),
    tWCK2CKPIN_range => ("tWCK2CKPIN", Defined, "JESD250D §8.9 Table 73 (p.160) note 18"),
    WCK2CK_stop => ("WCK2CK(fWCKSTOP)", Defined, "JESD250D §8.9 Table 73 (p.160) fWCKSTOP; §5.3 (p.29)"),
    wck2ck_pll => ("WCK2CK(PLL reset)", Protocol, "JESD250D §5.3 (p.31): PLL/DLL reset and tLK before exiting training"),
    train_bank => ("TRAIN(bank)", Protocol, "JESD250D §5.4 (p.35), §5.5 (p.40): a bank active or REFab in progress (MR5 OP2 = 0)"),
    train_fifo => ("TRAIN(FIFO)", Protocol, "JESD250D §5.4 (p.37), §5.5: LDFF15 / RDTR / WRTR counts agree modulo the FIFO depth (6); no READ/WRITE between"),
    ldff_order => ("LDFF(order)", Protocol, "JESD250D §5.4 (p.37): LDFF15 is the last of 16 consecutive LDFF commands"),
    cat_pass => ("CAT(pass)", Protocol, "JESD250D §5.2 (p.25): the first CAT command is tMOD after the MR15 that enters CA training (the 2 tCK spacing of CAT commands is guaranteed by the CKE_n encoding)"),
    // ---- write / read specifics
    wr_dbi_train => ("DBI(train)", Protocol, "JESD250D §7.13 (p.108): DBI READ and WRITE must both be enabled for DBI_n training"),
    // ---- not a violation: the device-detected errors
    crc_error => ("CRC(error)", Protocol, "JESD250D §7.14: the controller compares the returned CRC; the device itself only reports through EDC (counted by the shell as detected)"),
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    pub rule: Rule,
    pub t_ps: u64,
    pub cycle: u64,
    pub ch: u8,
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GDDR6 {} violated at {} ps (cycle {}) on channel {}: {} [{}]",
            self.rule.name(),
            self.t_ps,
            self.cycle,
            if self.ch == 0 { "A" } else { "B" },
            self.detail,
            self.rule.src()
        )
    }
}

