// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol modes, command decode and transaction plans shared by the device, the controller and the checker.
//! Command codes and shapes come from the generated command tables (docs/ref/xspi/commands.toml); the opcode CHOICES of the
//! "SFDP" rows are the device's (`Codes`), declared in its SFDP image.

use crate::generated::{CMDS, CmdRow};

/// Protocol mode (JESD251D 5.3, JESD251-1.01 2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// 1S-1S-1S
    S1,
    /// 8D-8D-8D
    D8,
    /// 4S-4D-4D
    Q4,
}

impl Mode {
    /// IO lanes in use.
    pub fn lanes(self) -> u32 {
        match self {
            Mode::S1 => 1,
            Mode::D8 => 8,
            Mode::Q4 => 4,
        }
    }
    pub fn ddr(self) -> bool {
        self != Mode::S1
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::S1 => "1S-1S-1S",
            Mode::D8 => "8D-8D-8D",
            Mode::Q4 => "4S-4D-4D",
        }
    }
    pub fn table_tag(self, p: Profile) -> &'static str {
        match (self, p) {
            (Mode::S1, _) => "1S",
            (Mode::D8, Profile::P1) => "8D1",
            (Mode::D8, Profile::P2) => "8D2",
            (Mode::Q4, _) => "4S",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    P1,
    P2,
}

/// How the command extension byte of the 8D Profile 1.0 mode relates to the command (JESD216H 6.4.21 DWORD 18 bits 30:29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtPolicy {
    Repeat,
    Inverse,
}

impl ExtPolicy {
    pub fn ext_for(self, cmd: u8) -> u8 {
        match self {
            ExtPolicy::Repeat => cmd,
            ExtPolicy::Inverse => !cmd,
        }
    }
}

/// The opcode choices of the device (the "SFDP" columns of Tables 4 and 5).
#[derive(Clone, Copy, Debug)]
pub struct Codes {
    pub read_fast: u8,
    pub read_fast_wrapped: u8,
    pub program: u8,
    pub erase4: u8,
    pub erase32: u8,
    pub erase64: u8,
    pub suspend: u8,
    pub resume: u8,
    pub read_vreg: u8,
    pub write_vreg: u8,
}

impl Default for Codes {
    fn default() -> Codes {
        Codes { read_fast: 0xEE, read_fast_wrapped: 0x0C, program: 0x02, erase4: 0x20, erase32: 0x52, erase64: 0xD8, suspend: 0xB0, resume: 0x30, read_vreg: 0x85, write_vreg: 0x81 }
    }
}

/// Operations of the command tables (plus the legacy 1S set, defined here).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    ReadSfdp,
    ReadZero,
    ReadFast,
    ReadFastWrapped,
    SetupWrap,
    Wren,
    Wrdi,
    Program,
    Erase4,
    Erase32,
    Erase64,
    EraseChip,
    Suspend,
    Resume,
    Rdsr,
    Rdfsr,
    Clfsr,
    ReadVreg,
    WriteVreg,
    Wrsr,
    DpdEnter,
    DpdExit,
    ResetEnable,
    ResetDefault,
    SoftReset,
    EnterDefault,
    // legacy 1S-1S-1S commands (defined here, JESD251D 6.3 "same 8-bit command codes as de-facto legacy SPI")
    ReadId,
    ReadFast1s,
    WriteCfg2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    None,
    /// Target to controller.
    In,
    /// Controller to target.
    Out,
}

/// Static knowledge of a mode's transaction shapes: what the checker and device need to follow a transaction.
#[derive(Clone, Copy, Debug)]
pub struct ProtoCfg {
    pub mode: Mode,
    pub profile: Profile,
    pub ext: ExtPolicy,
    pub codes: Codes,
    /// Initial latency configured for the Read Fast commands (CK cycles).
    pub dummy: u32,
    /// Read SFDP in 8D: 4 address bytes (true) or 3, dummy cycles 8 or 20 (JESD216H 6.8.3 bits 31:30).
    pub sfdp_mod4: bool,
    pub sfdp_dummy20: bool,
}

impl ProtoCfg {
    pub fn new(mode: Mode) -> ProtoCfg {
        ProtoCfg { mode, profile: Profile::P1, ext: ExtPolicy::Inverse, codes: Codes::default(), dummy: 16, sfdp_mod4: true, sfdp_dummy20: false }
    }
}

/// The shape of one transaction after its command byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub op: Op,
    /// Extension byte present (8D Profile 1.0).
    pub ext: bool,
    /// Modifier (address) bytes.
    pub modbytes: u8,
    /// Initial latency in CK cycles (SDR modes: the cycles are one bit-time each).
    pub lat: u32,
    pub dir: Dir,
    /// Category 2: needs a preceding Write Enable.
    pub wren: bool,
    /// The mode's SDR/DDR data unit is a 2-byte word.
    pub word: bool,
}

/// Decode the command byte `c` in `cfg`. `None` for a code the model does not know (the device ignores the transaction).
pub fn plan(cfg: &ProtoCfg, c: u8) -> Option<Plan> {
    let k = &cfg.codes;
    let (mode, ext) = (cfg.mode, cfg.mode != Mode::S1 && cfg.mode == Mode::D8);
    let p = |op, modbytes, lat, dir, wren| Plan { op, ext, modbytes, lat, dir, wren, word: mode.ddr() };
    let m4 = if mode == Mode::S1 { 3 } else { 4 };
    if mode == Mode::S1 {
        // JESD251D Table 3 + legacy set (defined here)
        return Some(match c {
            0x5A => p(Op::ReadSfdp, 3, 8, Dir::In, false),
            0x03 => p(Op::ReadZero, 3, 0, Dir::In, false),
            0x0B => p(Op::ReadFast1s, 3, 8, Dir::In, false),
            0x9F => p(Op::ReadId, 0, 0, Dir::In, false),
            0x05 => p(Op::Rdsr, 0, 0, Dir::In, false),
            0x70 => p(Op::Rdfsr, 0, 0, Dir::In, false),
            0x06 => p(Op::Wren, 0, 0, Dir::None, false),
            0x04 => p(Op::Wrdi, 0, 0, Dir::None, false),
            0x50 => p(Op::Clfsr, 0, 0, Dir::None, false),
            0x02 => p(Op::Program, 3, 0, Dir::Out, true),
            0x20 => p(Op::Erase4, 3, 0, Dir::None, true),
            0x52 => p(Op::Erase32, 3, 0, Dir::None, true),
            0xD8 => p(Op::Erase64, 3, 0, Dir::None, true),
            0xC7 => p(Op::EraseChip, 0, 0, Dir::None, true),
            0x72 => p(Op::WriteCfg2, 4, 0, Dir::Out, true),
            0xB0 => p(Op::Suspend, 0, 0, Dir::None, false),
            0x30 => p(Op::Resume, 0, 0, Dir::None, false),
            0xB9 => p(Op::DpdEnter, 0, 0, Dir::None, false),
            0xAB => p(Op::DpdExit, 0, 0, Dir::None, false),
            0x66 => p(Op::ResetEnable, 0, 0, Dir::None, false),
            0x99 => p(Op::ResetDefault, 0, 0, Dir::None, false),
            _ => return None,
        });
    }
    // 8D / 4S Profile 1.0 (Tables 4, 5 and JESD251-1.01 Tables 2, 3)
    let sfdp_lat = if cfg.sfdp_dummy20 { 20 } else { 8 };
    let sfdp_mod = if cfg.sfdp_mod4 { 4 } else { 3 };
    Some(match c {
        x if x == k.read_fast => p(Op::ReadFast, m4, cfg.dummy, Dir::In, false),
        x if x == k.read_fast_wrapped => p(Op::ReadFastWrapped, m4, cfg.dummy, Dir::In, false),
        0x5A => p(Op::ReadSfdp, sfdp_mod, sfdp_lat, Dir::In, false),
        0x06 => p(Op::Wren, 0, 0, Dir::None, false),
        0x04 => p(Op::Wrdi, 0, 0, Dir::None, false),
        x if x == k.program => p(Op::Program, m4, 0, Dir::Out, true),
        x if x == k.erase4 => p(Op::Erase4, m4, 0, Dir::None, true),
        x if x == k.erase32 => p(Op::Erase32, m4, 0, Dir::None, true),
        x if x == k.erase64 => p(Op::Erase64, m4, 0, Dir::None, true),
        0xC7 => p(Op::EraseChip, 0, 0, Dir::None, true),
        x if x == k.suspend => p(Op::Suspend, 0, 0, Dir::None, false),
        x if x == k.resume => p(Op::Resume, 0, 0, Dir::None, false),
        0x05 => p(Op::Rdsr, 4, 8, Dir::In, false),
        0x70 => p(Op::Rdfsr, 0, 8, Dir::In, false),
        0x50 => p(Op::Clfsr, 0, 0, Dir::None, false),
        x if x == k.read_vreg => p(Op::ReadVreg, 4, 8, Dir::In, false),
        x if x == k.write_vreg => p(Op::WriteVreg, 4, 0, Dir::Out, true),
        0x01 => p(Op::Wrsr, 0, 0, Dir::Out, true),
        0xC0 => p(Op::SetupWrap, 4, 0, Dir::Out, false),
        0xB9 => p(Op::DpdEnter, 0, 0, Dir::None, false),
        0xAB => p(Op::DpdExit, 0, 0, Dir::None, false),
        0x66 => p(Op::ResetEnable, 0, 0, Dir::None, false),
        0x99 => p(Op::ResetDefault, 0, 0, Dir::None, false),
        0xF0 => p(Op::SoftReset, 1, 0, Dir::None, false),
        0xFF => p(Op::EnterDefault, 0, 0, Dir::None, false),
        _ => return None,
    })
}

/// The commands.toml row an operation implements in a mode (for the catalogue gate).
pub fn row_id(op: Op, mode: Mode) -> Option<&'static str> {
    let t = |a: &'static str, b: &'static str, c: &'static str| match mode {
        Mode::S1 => Some(a),
        Mode::D8 => Some(b),
        Mode::Q4 => Some(c),
    };
    match op {
        Op::ReadSfdp => t("1S_READ_SFDP", "P1_READ_SFDP", "X4_READ_SFDP"),
        Op::ReadZero => t("1S_READ_ZERO", "", "").filter(|s| !s.is_empty()),
        Op::ReadFast => t("", "P1_READ_FAST", "X4_READ_FAST").filter(|s| !s.is_empty()),
        Op::ReadFastWrapped => t("", "P1_READ_FAST_WRAPPED", "").filter(|s| !s.is_empty()),
        Op::SetupWrap => t("", "P1_SETUP_WRAP", "").filter(|s| !s.is_empty()),
        Op::Wren => t("", "P1_WREN", "X4_WREN").filter(|s| !s.is_empty()),
        Op::Wrdi => t("", "P1_WRDI", "X4_WRDI").filter(|s| !s.is_empty()),
        Op::Program => t("", "P1_PROGRAM", "X4_PROGRAM").filter(|s| !s.is_empty()),
        Op::Erase4 => t("", "P1_ERASE4", "X4_ERASE4").filter(|s| !s.is_empty()),
        Op::Erase32 => t("", "P1_ERASE32", "").filter(|s| !s.is_empty()),
        Op::Erase64 => t("", "P1_ERASE64", "X4_ERASE64").filter(|s| !s.is_empty()),
        Op::EraseChip => t("", "P1_ERASE_CHIP", "X4_ERASE_CHIP").filter(|s| !s.is_empty()),
        Op::Suspend => t("", "P1_SUSPEND", "X4_SUSPEND").filter(|s| !s.is_empty()),
        Op::Resume => t("", "P1_RESUME", "X4_RESUME").filter(|s| !s.is_empty()),
        Op::Rdsr => t("", "P1_RDSR", "X4_RDSR").filter(|s| !s.is_empty()),
        Op::Rdfsr => t("", "P1_RDFSR", "X4_RDFSR").filter(|s| !s.is_empty()),
        Op::Clfsr => t("", "P1_CLFSR", "X4_CLFSR").filter(|s| !s.is_empty()),
        Op::ReadVreg => t("", "P1_READ_VREG", "").filter(|s| !s.is_empty()),
        Op::WriteVreg => t("", "P1_WRITE_VREG", "").filter(|s| !s.is_empty()),
        Op::Wrsr => t("", "P1_WRSR", "").filter(|s| !s.is_empty()),
        Op::DpdEnter => t("", "P1_DPD_ENTER", "").filter(|s| !s.is_empty()),
        Op::DpdExit => t("", "P1_DPD_EXIT", "").filter(|s| !s.is_empty()),
        Op::ResetEnable => t("", "P1_RESET_ENABLE", "X4_RESET_ENABLE").filter(|s| !s.is_empty()),
        Op::ResetDefault => t("", "P1_RESET_ENTER_DEFAULT", "X4_RESET_ENTER_DEFAULT").filter(|s| !s.is_empty()),
        Op::SoftReset => t("", "P1_SOFT_RESET", "X4_SOFT_RESET").filter(|s| !s.is_empty()),
        Op::EnterDefault => t("", "P1_ENTER_DEFAULT", "X4_ENTER_DEFAULT").filter(|s| !s.is_empty()),
        Op::ReadId | Op::ReadFast1s | Op::WriteCfg2 => None,
    }
}

/// The table row with this id.
pub fn row(id: &str) -> Option<&'static CmdRow> {
    CMDS.iter().find(|r| r.id == id)
}

// ---------------- Profile 2.0 command byte (JESD251D Table 9) ----------------

/// Decoded Profile 2.0 command byte: bit 7 R/W# (1 read), bit 6 AS (1 register space), bit 5 burst (1 linear), bits 4:0 = 11111b.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct P2Cmd {
    pub read: bool,
    pub reg: bool,
    pub linear: bool,
    pub ext_ok: bool,
}

pub fn p2_cmd(c: u8) -> P2Cmd {
    P2Cmd { read: c & 0x80 != 0, reg: c & 0x40 != 0, linear: c & 0x20 != 0, ext_ok: c & 0x1F == 0x1F }
}

/// Profile 2.0 modifier (5 bytes) to (word address, reserved-bits-clean): word address = bits 39:16 << 3 | bits 2:0.
pub fn p2_word_addr(m: &[u8]) -> (u64, bool) {
    let v = m.iter().fold(0u64, |a, &b| a << 8 | b as u64);
    (((v >> 16) & 0xFF_FFFF) << 3 | (v & 7), (v >> 3) & 0x1FFF == 0)
}

/// Build the 5 modifier bytes of a Profile 2.0 word address.
pub fn p2_modifier(word: u64) -> [u8; 5] {
    let v = ((word >> 3) & 0xFF_FFFF) << 16 | (word & 7);
    [(v >> 32) as u8, (v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8]
}
