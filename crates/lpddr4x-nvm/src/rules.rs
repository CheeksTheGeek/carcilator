// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule registry: every check the model performs is a named [`Rule`] with its JESD326-4A source, and every `timing.toml` parameter is
//! classified ([`classify_param`]) as a rule, a device-output guarantee the model produces rather than checks, an analog / electrical
//! quantity the digital model does not simulate, or a documented gap. `Rule::id()` is a stable punctuation-free token (what the
//! controller's negative runs match); `Rule::name()` is the printed parameter name.

use std::fmt;

/// Who checks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The LPDDR4X port core (`device.rs`).
    Lpddr4x,
    /// The SPI port (`spi.rs`).
    Spi,
    /// Device-level (init, resets, power-down).
    Device,
}

macro_rules! rules {
    ($($id:ident => ($name:expr, $owner:ident, $src:expr)),* $(,)?) => {
        /// A named check.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($id),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$id),*];
            /// Stable identifier token (`tRCD`, `RL_band`): used in violation lines and by the negative runs.
            pub fn id(self) -> &'static str { match self { $(Rule::$id => stringify!($id)),* } }
            /// The printed parameter name or the rule label.
            pub fn name(self) -> &'static str { match self { $(Rule::$id => $name),* } }
            pub fn owner(self) -> Owner { match self { $(Rule::$id => Owner::$owner),* } }
            /// JESD326-4A citation.
            pub fn src(self) -> &'static str { match self { $(Rule::$id => $src),* } }
            pub fn by_id(n: &str) -> Option<Rule> { Rule::ALL.iter().copied().find(|r| r.id() == n) }
        }
    };
}

const T53: &str = "JESD326-4A §4.2 Table 53 (p.41)";
const T65: &str = "JESD326-4A §4.10-4.11 Tables 65, 67 (pp.69-70)";
const T72: &str = "JESD326-4A §4.14 Table 72 (p.84)";
const T95: &str = "JESD326-4A §4.24 Table 95 (p.112)";
const T133: &str = "JESD326-4A §10.2 Table 133 (p.151)";

rules! {
    // ---- LPDDR4X command spacing
    tRCD => ("tRCD", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41), Figure 15 (p.39): first edge of ACT-1 to first edge of RD-1; Legacy 4 nCK, Modified max(MSV, 4 nCK)"),
    tRC => ("tRC", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41): ACT-1 to ACT-1, same bank (8 nCK, 10 nCK with PRE-ACTIVATE, MSV from READ-ID byte 10)"),
    tRRD => ("tRRD", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41): ACT-1 to ACT-1, other bank (4 nCK, 6 nCK with PRE-ACTIVATE)"),
    tRCN => ("tRCN", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41), §4.1.8 Figure 17: NVR-1 to NVR-1, same bank"),
    tRRDN => ("tRRDN", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41): NVR-1 to NVR-1, other bank (BL/2)"),
    tCCD => ("tCCD", Lpddr4x, "JESD326-4A §4.2 Table 53 (p.41), §4.4 (p.43): RD-1 to RD-1 (BL/2)"),
    tCCD_MPC => ("tCCD(MPC)", Lpddr4x, "JESD326-4A §4.16.1, §4.18 Table 83 (p.100): MPC RD DQ CAL to MPC RD DQ CAL (tCCD)"),
    tRTRRD => ("tRTRRD", Lpddr4x, "JESD326-4A §4.18 Table 83 (p.100): RD / MRR to MPC RD DQ CAL and back, RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) + max(RU(7.5 ns/tCK), 8 nCK)"),
    // ---- mode register read / write
    tMRR => ("tMRR", Lpddr4x, T65),
    tMRW => ("tMRW", Lpddr4x, T65),
    tMRD => ("tMRD", Lpddr4x, T65),
    tMRRI => ("tMRRI", Lpddr4x, "JESD326-4A §4.10.2 Figure 45, Table 65 (p.69), Table 67 (p.70): after power-down exit tXP + tMRRI before MRR or MPC RD DQ CAL"),
    RD_to_MRR => ("RD_to_MRR", Lpddr4x, "JESD326-4A §4.10.1 Figure 44 (p.68), Table 67 (p.70): READ to MRR >= BL/2"),
    MRR_to_MRW => ("MRR_to_MRW", Lpddr4x, "JESD326-4A Table 67 (p.70): MRR to MRW RL + RU(tDQSCK(max)/tCK) + BL/2 + 3 nCK"),
    RD_to_MRW => ("RD_to_MRW", Lpddr4x, "JESD326-4A Table 67 (p.70): RD / RD DQ CAL to MRW RL + BL/2 + RU(tDQSCK(max)/tCK) + RD(tRPST) + max(RU(7.5 ns/tCK), 8 nCK)"),
    // ---- state and protocol
    STATE_row => ("STATE(row)", Lpddr4x, "JESD326-4A §4.1 (p.36): a read needs an activated row; Legacy and NVR rows are closed after the read data is retrieved, Modified rows stay open until the next ACT"),
    CMD_seq => ("CMD(sequence)", Lpddr4x, "JESD326-4A §4.26.1 Table 96 notes 5-8, 10 (p.115): ACT-1 / RD-1 / MRR-1 / MRW-1 / NVR-1 / MPC(RD DQ CAL) must be immediately followed by their second command"),
    CMD_cs => ("CMD(CS)", Lpddr4x, "JESD326-4A §4.26.1 Table 96 (p.114): the second cycle of a two-cycle command has CS low"),
    CMD_rfu => ("CMD(RFU)", Lpddr4x, "JESD326-4A §4.26.1 Table 96 (RFU row) and notes 11-12 (p.115): RFU commands shall not be issued"),
    CMD_proto => ("CMD(protocol)", Lpddr4x, "JESD326-4A §3 (p.9), §4.1 (p.35), Table 96 note 13: a part supports one read transaction; commands of the others are not described and ignored"),
    MPC_reserved => ("MPC(reserved)", Lpddr4x, "JESD326-4A §4.18 Table 82 (p.99): OP[6:0] codes other than NOP, RD DQ CAL, ZQCal Start / Latch are RFU or reserved"),
    MPC_des => ("MPC(ZQ DES)", Lpddr4x, "JESD326-4A §4.26.1 Table 96 note 5 (p.115): MPC ZQCal Start / Latch require two additional DES or NOP before any other command"),
    PRE_seq => ("PRE(sequence)", Lpddr4x, "JESD326-4A §4.1.4, §4.1.7 (pp.36, 39): PRE-ACTIVATE is followed by ACT-1 to the same bank"),
    ADDR_range => ("ADDR(range)", Lpddr4x, "JESD326-4A §3.1 Table 2 (p.9), §10.5 Tables 136-139: row, column and bank bits address at most the density of the part (defined here: reported, data X)"),
    RL_band => ("RL(band)", Lpddr4x, "JESD326-4A §4.8 Table 63 (p.53): the programmed RL must belong to the frequency band of the clock"),
    BL_unsupported => ("BL(unsupported)", Lpddr4x, "JESD326-4A §3.4.1 Table 15 (p.21), Table 135 byte 7 (p.156): burst lengths the part does not support; no on-the-fly burst length"),
    RD_mode => ("RD(mode)", Lpddr4x, "JESD326-4A §4.17 (p.97): in read preamble training only MPC RD DQ CAL is legal; §4.14: in command bus training mode CKE low ignores commands"),
    // ---- mode registers
    MR_reserved => ("MR(reserved)", Lpddr4x, "JESD326-4A §3.4.1 Tables 11-52 (pp.19-34): RFU bits, reserved codes, VREFCA > 110010B, RFU registers"),
    MR_combination => ("MR(combination)", Lpddr4x, "JESD326-4A §3.4.1 Table 48 (p.33) SoC ODT RZQ/1, /3, /5, /6 illegal with MR3 OP0 = 0; §4.21 Table 89 (p.102) valid calibration points"),
    MR_zq_busy => ("MR(ZQ busy)", Lpddr4x, "JESD326-4A §4.20 (p.101): PU-Cal, PDDS and CA ODT cannot change after ZQCal Start until tZQCAL has expired"),
    MR_temp_busy => ("MR4(busy)", Lpddr4x, "JESD326-4A §4.19 (p.100): MR4 and TEMP_SENSE hold invalid data while the temperature measurement is BUSY"),
    // ---- VRCG, VREFCA, FSP
    tVRCG_ENABLE => ("tVRCG_ENABLE", Lpddr4x, "JESD326-4A §4.12 Figure 47, Table 68 (p.71): only DES until tVRCG_ENABLE after MR13 OP3 = 1"),
    tVRCG_DISABLE => ("tVRCG_DISABLE", Lpddr4x, "JESD326-4A §4.12 Figure 48, Table 68 (p.71): only DES until tVRCG_DISABLE after MR13 OP3 = 0"),
    VREF_time_Short => ("VREF_time-Short", Lpddr4x, "JESD326-4A §4.13 Table 69 (p.77): one VREFCA step before the next VREF MRW / CKE low (100 ns)"),
    VREF_time_Middle => ("VREF_time_Middle", Lpddr4x, "JESD326-4A §4.13 Table 69 (p.77): two or more steps within a range (200 ns)"),
    VREF_time_Long => ("VREF_time-Long", Lpddr4x, "JESD326-4A §4.13 Table 69 (p.77): a range change (250 ns)"),
    tFC_Short => ("tFC_Short", Lpddr4x, "JESD326-4A §4.15.1 Tables 75-76 (p.89): FSP-OP change with a single VREFCA step, 200 ns"),
    tFC_Middle => ("tFC_Middle", Lpddr4x, "JESD326-4A §4.15.1 Tables 75-76 (p.89): two or more VREFCA steps, 200 ns"),
    tFC_Long => ("tFC_Long", Lpddr4x, "JESD326-4A §4.15.1 Tables 75-76 (p.89): VREFCA range change, 250 ns"),
    tCKFSPE => ("tCKFSPE", Lpddr4x, "JESD326-4A §4.15.1 Table 75 (p.89): valid clock for max(7.5 ns, 4 nCK) after entering the FSP change"),
    // ---- training
    CBT_seq => ("CBT(sequence)", Lpddr4x, "JESD326-4A §4.14.1 steps 1-6 (p.78): training starts from the idle state; at least one VREFCA setting is required before a CA capture (step 3)"),
    tCAENT => ("tCAENT", Lpddr4x, T72),
    tDQSCKE => ("tDQSCKE", Lpddr4x, "JESD326-4A §4.14 Table 72 note 1 (p.85): DQS_t low and DQS_c high for 10 ns before CKE low"),
    tDStrain => ("tDStrain", Lpddr4x, T72),
    tDHtrain => ("tDHtrain", Lpddr4x, T72),
    tVREFCA_LONG => ("tVREFCA_LONG", Lpddr4x, "JESD326-4A §4.14 Table 72 (p.84), Figure 56 note 5 (p.81): a CA capture needs the VREFCA to have settled"),
    tVREFCA_SHORT => ("tVREFCA_SHORT", Lpddr4x, "JESD326-4A §4.14 Table 72 (p.84), Figure 56 note 5 (p.81): single step settle"),
    tCACD => ("tCACD", Lpddr4x, "JESD326-4A §4.14 Table 72 and note 2 (p.84): CA training command to CA training command RU(tADR/tCK)"),
    tCKPRECS => ("tCKPRECS", Lpddr4x, T72),
    tCKPSTCS => ("tCKPSTCS", Lpddr4x, T72),
    tCS_VREF => ("tCS_VREF", Lpddr4x, T72),
    tCKEHDQS => ("tCKEHDQS", Lpddr4x, "JESD326-4A §4.14 Table 72 (p.84): 10 ns from CKE high to strobe high impedance (host: no DQS edge sooner; defined here, README finding 6)"),
    tXCBT_Short => ("tXCBT_Short", Lpddr4x, T72),
    tXCBT_Middle => ("tXCBT_Middle", Lpddr4x, T72),
    tXCBT_Long => ("tXCBT_Long", Lpddr4x, T72),
    tSDO => ("tSDO", Lpddr4x, "JESD326-4A §4.17 Table 80 (p.98): DQS is driven max(12 nCK, 20 ns) after the MRW that enables read preamble training"),
    ZQ_seq => ("ZQ(sequence)", Lpddr4x, "JESD326-4A §4.20 (p.101): ZQCal Latch only after ZQCal Start and tZQCAL"),
    tZQCAL => ("tZQCAL", Lpddr4x, "JESD326-4A §3.3.1 Table 5, §4.20 Table 86 (p.101): ZQCal Latch no earlier than tZQCAL after ZQCal Start"),
    tZQLAT => ("tZQLAT", Lpddr4x, "JESD326-4A §4.20 Table 86 (p.101): DES for max(30 ns, 8 nCK) after ZQCal Latch"),
    tZQRESET => ("tZQRESET", Lpddr4x, "JESD326-4A §4.20.1 Table 86 (p.101): max(50 ns, 3 nCK) after MR10 ZQ-Reset"),
    // ---- clock
    tCK_abs => ("tCK(abs)", Lpddr4x, "JESD326-4A §4.25 (p.114) 'tCK(abs)min is met for each clock cycle'; limit tCK(avg)min of the grade (JESD209-4E Table 218; jitter not modelled)"),
    tCH_abs => ("tCH(abs)", Lpddr4x, "JESD326-4A §4.25 (p.114); JESD209-4E Table 218: 0.43 .. 0.57 tCK(avg)"),
    tCL_abs => ("tCL(abs)", Lpddr4x, "JESD326-4A §4.25 (p.114); JESD209-4E Table 218: 0.43 .. 0.57 tCK(avg)"),
    CK_change => ("CK(change)", Lpddr4x, "JESD326-4A §4.25 (p.114): clock change / stop conditions with CKE high (idle, CS low, 2 tCK + tXP before use); during CKE low tCKELCK before and tCKCKEH after"),
    // ---- power down
    tXP => ("tXP", Device, "JESD326-4A §4.24 Table 95, §3.3.3 Table 8 (pp.17, 112): first command max(7.5 ns, 5 nCK) after CKE high"),
    tCKE => ("tCKE", Device, T95),
    tCMDCKE => ("tCMDCKE", Device, "JESD326-4A §4.24 Table 95, Figure 77 (p.113): last command edge to CKE low, max(1.75 ns, 3 nCK)"),
    tCKELCK => ("tCKELCK", Device, T95),
    tCSCKE => ("tCSCKE", Device, T95),
    tCKELCS => ("tCKELCS", Device, T95),
    tCKCKEH => ("tCKCKEH", Device, "JESD326-4A §4.24 Table 95 (p.112), Table 72 (p.84), Table 8 (p.17): valid clock for max(1.75 ns, 3 nCK) before CKE high"),
    tCSCKEH => ("tCSCKEH", Device, T95),
    tCKEHCS => ("tCKEHCS", Device, T95),
    tMRWCKEL => ("tMRWCKEL", Device, "JESD326-4A §4.24 Table 95, Figure 75 (pp.111-112): CKE low no sooner than max(14 ns, 10 nCK) after an MRW"),
    RD_to_CKEL => ("RD_to_CKEL", Device, "JESD326-4A §4.24 Figures 72, 74 notes 2 (pp.110-111): CKE low no sooner than RL x tCK + tDQSCK(max) + BL/2 x tCK + 1 (0.5 tCK postamble) or 2 (1.5 tCK) tCK after a read or MRR"),
    PD_op => ("PD(operation)", Device, "JESD326-4A §4.24.1 (p.109): CKE must not go low during MRR, MRW, read, VREFCA setting, CBT entry/exit and VRCG changes (see their timing rules)"),
    // ---- initialization and resets
    tINIT1 => ("tINIT1", Device, "JESD326-4A §3.3.1 step 3, Table 5 (p.15): DEVRST_n low >= 1 us after the voltage ramp"),
    tINIT2 => ("tINIT2", Device, "JESD326-4A §3.3.1 step 4, Table 5; §3.3.3 Table 8 (pp.15, 17): CKE low >= 10 ns before LP4RST_n high"),
    tINIT3 => ("tINIT3", Device, "JESD326-4A §3.3.1 step 4, Table 5 (p.15): SPI available, and LP4RST_n process starts, 400 us after DEVRST_n high"),
    tINIT4 => ("tINIT4", Device, "JESD326-4A §3.3.1 step 4, Table 5 (p.15): clock stable 5 tCK before the first CKE high"),
    tINIT5 => ("tINIT5", Device, "JESD326-4A §3.3.1 step 5, Table 5 (p.15): 2 us after CKE high before the first MRW / MRR"),
    tLP4RP => ("tLP4RP", Device, "JESD326-4A §3.3.3 Table 8 (p.17): LP4RST_n low pulse width"),
    tLP4RH => ("tLP4RH", Device, "JESD326-4A §3.3.1 Table 5, §3.3.3 Table 8 (pp.15, 17): LP4RST_n deasserted 20 ns before CK is recognised"),
    tPW_RST => ("tPW_RST", Device, "JESD326-4A §3.3.2 Table 6 (p.16): DEVRST_n low pulse width with stable power"),
    tCKE_DEVRST => ("tCKE_DEVRST", Device, "JESD326-4A §3.3.2 Table 6 (p.16): CKE low 10 ns before DEVRST_n high"),
    tSPR => ("tSPR", Device, "JESD326-4A §3.3.2 Table 6 (p.16), Table 135 byte 11 (p.156): SPI and LPDDR4X buses unavailable for tSPR after DEVRST_n high"),
    INIT_cs => ("INIT(CS)", Device, "JESD326-4A §3.3.1 step 4 (p.14): CS is held low when the controller activates CKE"),
    // ---- four-state
    X_cmd => ("X(command/address)", Lpddr4x, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §4.26.1 Table 96 note 2 (V = a defined level)"),
    X_clock => ("X(clock)", Lpddr4x, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §2.4 Table 1 (CK_t, CK_c)"),
    X_cke => ("X(CKE)", Device, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §2.4 Table 1 (CKE)"),
    X_reset => ("X(reset)", Device, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §2.4 Table 1 (LP4RST_n, DEVRST_n)"),
    X_dqs => ("X(DQS/DQ)", Lpddr4x, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §4.14 (DQ[6:0] and the DQS pair of byte 0 are inputs in command bus training)"),
    X_spi => ("X(SPI)", Spi, "docs/design/lpddr4x-nvm.md LD3; JESD326-4A §10.1 (SPI_CS_n, SPI_CK, SPI_DQ levels)"),
    // ---- SPI port
    tSPI_CK => ("tSPI_CK", Spi, T133),
    tSPI_CKL => ("tSPI_CKL", Spi, T133),
    tSPI_CKH => ("tSPI_CKH", Spi, T133),
    tCSHI_1 => ("tCSHI_1", Spi, T133),
    tCSHI_2 => ("tCSHI_2", Spi, T133),
    tCKLCSL => ("tCKLCSL", Spi, "JESD326-4A §10.2 Table 133, Figure 98 (pp.150-151); §10.1: only CPOL = CPHA = 0 is supported (CK low when CS# falls)"),
    tCSLCKH => ("tCSLCKH", Spi, T133),
    tCKLCSH => ("tCKLCSH", Spi, T133),
    tCSHCKH => ("tCSHCKH", Spi, T133),
    tISU => ("tISU", Spi, T133),
    tIHD => ("tIHD", Spi, T133),
    SPI_opcode => ("SPI(opcode)", Spi, "JESD326-4A §10.3 Table 134 (p.152): commands outside the mandatory set (and the manufacturer's) are ignored; defined here: reported"),
    SPI_wel => ("SPI(WEL)", Spi, "JESD326-4A §10.3.2.4 (p.153): Write Enable must precede program, erase and Write Any Register"),
    SPI_busy => ("SPI(busy)", Spi, "JESD326-4A §10.6.1 (p.165), §4.19 (p.100): while BUSY only status / ID / SFDP / register reads are accepted (defined here: LD10)"),
    SPI_len => ("SPI(length)", Spi, "JESD326-4A §10.3.1, §10.4 (pp.152, 158): a transaction ends on a whole byte; the fields of the command are complete"),
    SPI_prog => ("SPI(program)", Spi, "JESD326-4A §10.3.2.8 (p.156): loading data beyond the end of the program buffer has undefined results; interleaved program needs 32 B multiples on 32 B boundaries (§10.7.1)"),
    SPI_reg => ("SPI(register)", Spi, "JESD326-4A §10.3.2.11-12, §10.6 Table 140 (pp.157, 165): register addresses are those of READ-ID bytes 32-51"),
}

/// How a `timing.toml` parameter is used by the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Checked by this rule.
    Rule(Rule),
    /// A device output the model produces (tDQSCK, tHZ, tOV, ...): the shell and the model's outputs, not a check.
    DeviceOutput,
    /// An analog / electrical quantity the digital model does not simulate.
    Analog,
    /// Implied by another rule: same value, same event (the second name is a documented alias).
    ImpliedBy(Rule),
    /// Documented gap: not checked, with the reason.
    Gap(&'static str),
}

/// Classify every `timing.toml` parameter name. `None` = an unknown name (the KAT fails on it).
pub fn classify_param(name: &str) -> Option<ParamUse> {
    use ParamUse::{Analog, DeviceOutput, Gap, ImpliedBy};
    let rule = |r: Rule| Some(ParamUse::Rule(r));
    match name {
        "tXP" => rule(Rule::tXP),
        "tRC" => rule(Rule::tRC),
        "tCCD" => rule(Rule::tCCD),
        "tCCD(MPC)" => rule(Rule::tCCD_MPC),
        "tRCD" => rule(Rule::tRCD),
        "tRRD" => rule(Rule::tRRD),
        "tRCN" => rule(Rule::tRCN),
        "tRRDN" => rule(Rule::tRRDN),
        "tINIT0" => Some(Gap("tINIT0: voltage ramp time, an electrical quantity (docs/design/lpddr4x-nvm.md LD11)")),
        "tINIT1" => rule(Rule::tINIT1),
        "tINIT2" => rule(Rule::tINIT2),
        "tINIT3" => rule(Rule::tINIT3),
        "tINIT4" => rule(Rule::tINIT4),
        "tINIT5" => rule(Rule::tINIT5),
        "tZQCAL" => rule(Rule::tZQCAL),
        "tZQLAT" => rule(Rule::tZQLAT),
        "tZQRESET" => rule(Rule::tZQRESET),
        "tCKb" => Some(Gap("tCKb: boot clock; the standard gives only the 18 ns tester minimum (Table 5 note 1), no host obligation to check")),
        "tLP4RH" => rule(Rule::tLP4RH),
        "tLP4RP" => rule(Rule::tLP4RP),
        "tPW_RST" => rule(Rule::tPW_RST),
        "tCKE_DEVRST" => rule(Rule::tCKE_DEVRST),
        "tSPR" => rule(Rule::tSPR),
        "tPOFF" => Some(Gap("tPOFF: power-off ramp time, electrical")),
        "tRPRE" | "tRPST" | "tLZ(DQ)" | "tHZ(DQ)" | "tLZ(DQS)" | "tHZ(DQS)" | "tDQSQ" | "tDQSCK" | "tDQSCK_temp" | "tDQSCK_volt"
        | "tDQSCK_rank2rank" => Some(DeviceOutput),
        "tMRRI" | "PDX_to_MRR" => rule(Rule::tMRRI),
        "tMRR" => rule(Rule::tMRR),
        "tMRW" => rule(Rule::tMRW),
        "tMRD" => rule(Rule::tMRD),
        "MRR_to_MRW" => rule(Rule::MRR_to_MRW),
        "RD_to_MRR" => rule(Rule::RD_to_MRR),
        "RD_to_MRW" => rule(Rule::RD_to_MRW),
        "tVRCG_ENABLE" => rule(Rule::tVRCG_ENABLE),
        "tVRCG_DISABLE" => rule(Rule::tVRCG_DISABLE),
        "VREF_time-Short" => rule(Rule::VREF_time_Short),
        "VREF_time_Middle" => rule(Rule::VREF_time_Middle),
        "VREF_time-Long" => rule(Rule::VREF_time_Long),
        "VREF_time_weak" | "VREF_step" | "VREF_set_tol" | "VREF_val_tol" => Some(Analog),
        "tCKELCK" => rule(Rule::tCKELCK),
        "tDStrain" => rule(Rule::tDStrain),
        "tDHtrain" => rule(Rule::tDHtrain),
        "tADR" | "tMRZ" | "tCKELODTon" | "tCKELODToff" => Some(DeviceOutput),
        "tCACD" => rule(Rule::tCACD),
        "tDQSCKE" => rule(Rule::tDQSCKE),
        "tCAENT" => rule(Rule::tCAENT),
        "tVREFCA_LONG" => rule(Rule::tVREFCA_LONG),
        "tVREFCA_SHORT" => rule(Rule::tVREFCA_SHORT),
        "tCKPRECS" => rule(Rule::tCKPRECS),
        "tCKPSTCS" => rule(Rule::tCKPSTCS),
        "tCS_VREF" => rule(Rule::tCS_VREF),
        "tCKEHDQS" => rule(Rule::tCKEHDQS),
        "tCKCKEH" => rule(Rule::tCKCKEH),
        "tXCBT_Short" => rule(Rule::tXCBT_Short),
        "tXCBT_Middle" => rule(Rule::tXCBT_Middle),
        "tXCBT_Long" => rule(Rule::tXCBT_Long),
        "tFC_Short" => rule(Rule::tFC_Short),
        "tFC_Middle" => rule(Rule::tFC_Middle),
        "tFC_Long" => rule(Rule::tFC_Long),
        "tCKFSPE" => rule(Rule::tCKFSPE),
        "tCKFSPX" => Some(ImpliedBy(Rule::CK_change)),
        "tSDO" => rule(Rule::tSDO),
        "tRTRRD" => rule(Rule::tRTRRD),
        "tODTUP" => Some(DeviceOutput),
        "tCKE" => rule(Rule::tCKE),
        "tCMDCKE" => rule(Rule::tCMDCKE),
        "tCSCKE" => rule(Rule::tCSCKE),
        "tCKELCS" => rule(Rule::tCKELCS),
        "tCSCKEH" => rule(Rule::tCSCKEH),
        "tCKEHCS" => rule(Rule::tCKEHCS),
        "tMRWCKEL" => rule(Rule::tMRWCKEL),
        "tZQCKE" => Some(ImpliedBy(Rule::tCMDCKE)),
        "RD_to_CKEL_0.5" | "RD_to_CKEL_1.5" => rule(Rule::RD_to_CKEL),
        "CK_restart" => rule(Rule::CK_change),
        "tCK(avg)" => rule(Rule::tCK_abs),
        "tCH(abs)" => rule(Rule::tCH_abs),
        "tCL(abs)" => rule(Rule::tCL_abs),
        "tSPI_CK" => rule(Rule::tSPI_CK),
        "tSPI_CKL" => rule(Rule::tSPI_CKL),
        "tSPI_CKH" => rule(Rule::tSPI_CKH),
        "tCSHI_1" => rule(Rule::tCSHI_1),
        "tCSHI_2" => rule(Rule::tCSHI_2),
        "tCKLCSL" => rule(Rule::tCKLCSL),
        "tCSLCKH" => rule(Rule::tCSLCKH),
        "tCKLCSH" => rule(Rule::tCKLCSH),
        "tCSHCKH" => rule(Rule::tCSHCKH),
        "tISU" => rule(Rule::tISU),
        "tIHD" => rule(Rule::tIHD),
        "tOV" | "tOHD" | "tOCSHD" | "tOCSHT" | "tIOT" | "tTEMP" => Some(DeviceOutput),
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
    /// The offending command (Table 96 abbreviation), if any.
    pub command: Option<&'static str>,
    /// The bank, if the rule is bank-scoped.
    pub bank: Option<u32>,
    pub detail: String,
    /// JESD326-4A citation.
    pub src: &'static str,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} violated at {} ps (cycle {})", self.rule.id(), self.t_ps, self.cycle)?;
        if let Some(c) = self.command {
            write!(f, " by {c}")?;
        }
        if let Some(b) = self.bank {
            write!(f, " to bank {b}")?;
        }
        write!(f, ": {} [{}: {}]", self.detail, self.rule.name(), self.src)
    }
}
