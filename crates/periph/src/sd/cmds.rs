// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SD command set as data: SD-PM Tables 4-3 to 4-10 (SD bus mode), 5-2 and 5-3 (SPI mode), the card state transition table 4-11
//! and the card status bits of Table 3-28. `docs/ref/sd/commands.md` is generated from [`CMDS`] by `tests/sd_catalogue.rs`.
//!
//! The supplied manual describes the SD Physical Layer 1.0 / 1.01 card. Commands of later layers (CMD6 switch function, CMD8 interface
//! condition with its R7 response, CMD23 set block count) are listed with `ext = true`: they are "defined here" from the generally
//! known later specifications and are only legal for a card configured as version 2 (`CardCfg::v2`).

use std::fmt;

/// SD-PM "SD-PM" is the SanDisk Secure Digital Card Product Manual, Rev. 1.9 (2003-12).
pub const DOC: &str = "SD-PM";

/// Card states (SD-PM 4.2, Table 4-1, Figures 4-7 and 4-8). `Ina` has no CURRENT_STATE code (Table 3-28 lists 9-15 as reserved).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Idle,
    Ready,
    Ident,
    Stby,
    Tran,
    Data,
    Rcv,
    Prg,
    Dis,
    Ina,
}

impl State {
    pub const ALL: [State; 10] =
        [State::Idle, State::Ready, State::Ident, State::Stby, State::Tran, State::Data, State::Rcv, State::Prg, State::Dis, State::Ina];
    /// CURRENT_STATE code of Table 3-28 (0 idle ... 8 dis); the inactive state reports 15 (a reserved code, defined here).
    pub fn code(self) -> u8 {
        match self {
            State::Idle => 0,
            State::Ready => 1,
            State::Ident => 2,
            State::Stby => 3,
            State::Tran => 4,
            State::Data => 5,
            State::Rcv => 6,
            State::Prg => 7,
            State::Dis => 8,
            State::Ina => 15,
        }
    }
    pub fn from_code(c: u8) -> Option<State> {
        State::ALL.iter().copied().find(|s| s.code() == c)
    }
}

/// SD bus mode response types (SD-PM 4.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resp {
    None,
    R1,
    R1b,
    R2,
    R3,
    R6,
    /// Interface condition response (defined here, layer 2.00).
    R7,
}

/// SPI mode response types (SD-PM 5.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiResp {
    R1,
    R1b,
    R2,
    R3,
    /// R1 followed by the 32-bit interface condition (defined here, layer 2.00).
    R7,
}

/// Command types (SD-PM 4.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Broadcast, no response.
    Bc,
    /// Broadcast with response.
    Bcr,
    /// Addressed, no data.
    Ac,
    /// Addressed, data transfer.
    Adtc,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::Bc => "bc",
            Kind::Bcr => "bcr",
            Kind::Ac => "ac",
            Kind::Adtc => "adtc",
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CmdDef {
    pub idx: u8,
    /// An application command (preceded by CMD55).
    pub app: bool,
    pub name: &'static str,
    pub kind: Kind,
    pub arg: &'static str,
    pub resp: Resp,
    /// SPI mode: the response type, `None` when the command is not available in SPI mode.
    pub spi: Option<SpiResp>,
    /// Command class of Table 4-2 (`-1`: none).
    pub class: i8,
    /// Source of the row.
    pub cite: &'static str,
    /// Not in the supplied manual (defined here).
    pub ext: bool,
    /// The card model implements it; a listed but unimplemented command is answered as an illegal command.
    pub supported: bool,
}

#[allow(clippy::too_many_arguments)]
const fn c(
    idx: u8,
    app: bool,
    name: &'static str,
    kind: Kind,
    arg: &'static str,
    resp: Resp,
    spi: Option<SpiResp>,
    class: i8,
    cite: &'static str,
) -> CmdDef {
    CmdDef { idx, app, name, kind, arg, resp, spi, class, cite, ext: false, supported: true }
}

const fn ext(mut d: CmdDef) -> CmdDef {
    d.ext = true;
    d
}

const fn unsup(mut d: CmdDef) -> CmdDef {
    d.supported = false;
    d
}

use Kind::{Ac, Adtc, Bc, Bcr};
use Resp as R;
use SpiResp as S;

/// Every command of the supplied manual's tables that has an index, plus the extension commands. Reserved indices are not listed:
/// a command that is not in this table is "not defined" (SD-PM 4.7.1) and is illegal.
pub const CMDS: &[CmdDef] = &[
    c(0, false, "GO_IDLE_STATE", Bc, "[31:0] don't care", R::None, Some(S::R1), 0, "Table 4-3, 5-2"),
    c(1, false, "SEND_OP_COND", Bcr, "none", R::R3, Some(S::R1), 0, "Table 5-2 (SPI only; reserved in SD bus mode)"),
    c(2, false, "ALL_SEND_CID", Bcr, "[31:0] don't care", R::R2, None, 0, "Table 4-3"),
    c(3, false, "SEND_RELATIVE_ADDR", Bcr, "[31:0] don't care", R::R6, None, 0, "Table 4-3"),
    c(4, false, "SET_DSR", Bc, "[31:16] DSR", R::None, None, 0, "Table 4-3 (DSR_IMP = 0: accepted, no effect), 4-11"),
    c(7, false, "SELECT/DESELECT_CARD", Ac, "[31:16] RCA", R::R1, None, 0, "Table 4-3"),
    c(9, false, "SEND_CSD", Ac, "[31:16] RCA", R::R2, Some(S::R1), 0, "Table 4-3, 5-2"),
    c(10, false, "SEND_CID", Ac, "[31:16] RCA", R::R2, Some(S::R1), 0, "Table 4-3, 5-2"),
    unsup(c(11, false, "READ_DAT_UNTIL_STOP", Adtc, "[31:0] data address", R::R1, None, -1, "Table 4-3 (not in Table 4-2 or 4-11: not implemented)")),
    c(12, false, "STOP_TRANSMISSION", Ac, "[31:0] don't care", R::R1b, Some(S::R1b), 0, "Table 4-3, 5-2"),
    c(13, false, "SEND_STATUS", Ac, "[31:16] RCA", R::R1, Some(S::R2), 0, "Table 4-3, 5-2"),
    c(15, false, "GO_INACTIVE_STATE", Ac, "[31:16] RCA", R::None, None, 0, "Table 4-3"),
    c(16, false, "SET_BLOCKLEN", Ac, "[31:0] block length", R::R1, Some(S::R1), 2, "Table 4-4, 5-2"),
    c(17, false, "READ_SINGLE_BLOCK", Adtc, "[31:0] data address", R::R1, Some(S::R1), 2, "Table 4-4, 5-2"),
    c(18, false, "READ_MULTIPLE_BLOCK", Adtc, "[31:0] data address", R::R1, Some(S::R1), 2, "Table 4-4, 5-2"),
    c(24, false, "WRITE_BLOCK", Adtc, "[31:0] data address", R::R1, Some(S::R1), 4, "Table 4-5, 5-2"),
    c(25, false, "WRITE_MULTIPLE_BLOCK", Adtc, "[31:0] data address", R::R1, Some(S::R1), 4, "Table 4-5, 5-2"),
    c(27, false, "PROGRAM_CSD", Adtc, "[31:0] don't care", R::R1, Some(S::R1), 4, "Table 4-5, 5-2"),
    c(28, false, "SET_WRITE_PROT", Ac, "[31:0] data address", R::R1b, Some(S::R1b), 6, "Table 4-6, 5-2"),
    c(29, false, "CLR_WRITE_PROT", Ac, "[31:0] data address", R::R1b, Some(S::R1b), 6, "Table 4-6, 5-2"),
    c(30, false, "SEND_WRITE_PROT", Adtc, "[31:0] write protect data address", R::R1, Some(S::R1), 6, "Table 4-6, 5-2"),
    c(32, false, "ERASE_WR_BLK_START", Ac, "[31:0] data address", R::R1, Some(S::R1), 5, "Table 4-7, 5-2"),
    c(33, false, "ERASE_WR_BLK_END", Ac, "[31:0] data address", R::R1, Some(S::R1), 5, "Table 4-7, 5-2"),
    c(38, false, "ERASE", Ac, "[31:0] don't care", R::R1b, Some(S::R1b), 5, "Table 4-7, 5-2"),
    unsup(c(42, false, "LOCK_UNLOCK", Adtc, "[31:0] don't care", R::R1, Some(S::R1), 7, "Table 4-8 (SDA optional command, format not in the manual: not implemented)")),
    c(55, false, "APP_CMD", Ac, "[31:16] RCA", R::R1, Some(S::R1), 8, "Table 4-9, 5-2"),
    unsup(c(56, false, "GEN_CMD", Adtc, "[31:1] stuff bits, [0] RD/WR", R::R1, Some(S::R1), 8, "Table 4-9 (no defined usage in the manual: not implemented)")),
    c(58, false, "READ_OCR", Ac, "none", R::None, Some(S::R3), 0, "Table 5-2 (SPI only)"),
    c(59, false, "CRC_ON_OFF", Ac, "[31:1] don't care, [0] CRC option", R::None, Some(S::R1), 0, "Table 5-2 (SPI only)"),
    c(6, true, "SET_BUS_WIDTH", Ac, "[31:2] stuff bits, [1:0] bus width", R::R1, None, 8, "Table 4-10"),
    c(13, true, "SD_STATUS", Adtc, "[31:0] stuff bits", R::R1, Some(S::R2), 8, "Table 4-10, 5-3"),
    c(22, true, "SEND_NUM_WR_BLOCKS", Adtc, "[31:0] stuff bits", R::R1, Some(S::R1), 8, "Table 4-10, 5-3"),
    c(23, true, "SET_WR_BLK_ERASE_COUNT", Ac, "[31:23] stuff bits, [22:0] number of blocks", R::R1, Some(S::R1), 8, "Table 4-10, 5-3"),
    c(41, true, "SD_APP_OP_COND", Bcr, "[31:0] OCR without busy", R::R3, Some(S::R1), 8, "Table 4-10, 5-3"),
    c(42, true, "SET_CLR_CARD_DETECT", Ac, "[31:1] stuff bits, [0] set_cd", R::R1, Some(S::R1), 8, "Table 4-10, 5-3"),
    c(51, true, "SEND_SCR", Adtc, "[31:0] stuff bits", R::R1, Some(S::R1), 8, "Table 4-10, 5-3"),
    ext(c(6, false, "SWITCH_FUNC", Adtc, "[31] mode, [3:0] function group 1 (high speed)", R::R1, Some(S::R1), 10, "defined here (layer 1.10 / 2.00; CMD6 is reserved in the manual)")),
    ext(c(8, false, "SEND_IF_COND", Bcr, "[11:8] VHS, [7:0] check pattern", R::R7, Some(S::R7), 0, "defined here (layer 2.00; CMD8 is reserved in the manual)")),
    ext(c(23, false, "SET_BLOCK_COUNT", Ac, "[15:0] block count", R::R1, Some(S::R1), 2, "defined here (layer 3.01; CMD23 is reserved in the manual)")),
];

/// Look a command up by index and kind (`app`: it followed CMD55). With `ext_ok` false the extension commands do not exist.
pub fn lookup(idx: u8, app: bool, ext_ok: bool) -> Option<&'static CmdDef> {
    CMDS.iter().find(|d| d.idx == idx && d.app == app && (ext_ok || !d.ext))
}

/// The card state after command `idx` (`app`: an application command) received in state `st`, or `None` when the command is not
/// legal in that state (SD-PM Table 4-11; a `-` entry). `addressed`: CMD7's RCA field matches the card. ACMD41 and the data
/// commands' return to the transfer state are decided by the card, this gives the state of the table's column.
pub fn next_state(idx: u8, app: bool, st: State, addressed: bool) -> Option<State> {
    use State::*;
    if st == Ina {
        return None;
    }
    let same = |set: &[State]| set.contains(&st).then_some(st);
    let mv = |from: &[State], to: State| from.contains(&st).then_some(to);
    let xfer = [Stby, Tran, Data, Rcv, Prg, Dis];
    if app {
        return match idx {
            6 | 13 | 22 | 23 | 42 => mv(&[Tran], Tran),
            41 => mv(&[Idle], Ready),
            51 => mv(&[Tran], Data),
            _ => None,
        };
    }
    match idx {
        0 => Some(Idle),
        2 => mv(&[Ready], Ident),
        3 => mv(&[Ident, Stby], Stby),
        4 => mv(&[Stby], Stby),
        7 if addressed => match st {
            Stby => Some(Tran),
            Dis => Some(Prg),
            _ => None,
        },
        7 => match st {
            Stby | Tran | Data => Some(Stby),
            Prg => Some(Dis),
            _ => None,
        },
        9 | 10 => mv(&[Stby], Stby),
        12 => match st {
            Data => Some(Tran),
            Rcv => Some(Prg),
            _ => None,
        },
        13 => same(&xfer),
        15 => mv(&xfer, Ina),
        16 | 32 | 33 => mv(&[Tran], Tran),
        17 | 18 | 30 => mv(&[Tran], Data),
        24 | 25 | 27 => mv(&[Tran], Rcv),
        28 | 29 | 38 => mv(&[Tran], Prg),
        55 => same(&[Idle, Stby, Tran, Data, Rcv, Prg, Dis]),
        // defined here (layer 2.00 and later)
        6 => mv(&[Tran], Data),
        8 => mv(&[Idle], Idle),
        23 => mv(&[Tran], Tran),
        _ => None,
    }
}

/// Card status register bits (SD-PM Table 3-28).
pub mod status {
    pub const OUT_OF_RANGE: u32 = 1 << 31;
    pub const ADDRESS_ERROR: u32 = 1 << 30;
    pub const BLOCK_LEN_ERROR: u32 = 1 << 29;
    pub const ERASE_SEQ_ERROR: u32 = 1 << 28;
    pub const ERASE_PARAM: u32 = 1 << 27;
    pub const WP_VIOLATION: u32 = 1 << 26;
    pub const CARD_IS_LOCKED: u32 = 1 << 25;
    pub const LOCK_UNLOCK_FAIL: u32 = 1 << 24;
    pub const COM_CRC_ERROR: u32 = 1 << 23;
    pub const ILLEGAL_COMMAND: u32 = 1 << 22;
    pub const CARD_ECC_FAILED: u32 = 1 << 21;
    pub const CC_ERROR: u32 = 1 << 20;
    pub const ERROR: u32 = 1 << 19;
    pub const CSD_OVERWRITE: u32 = 1 << 16;
    pub const WP_ERASE_SKIP: u32 = 1 << 15;
    pub const CARD_ECC_DISABLED: u32 = 1 << 14;
    pub const ERASE_RESET: u32 = 1 << 13;
    pub const READY_FOR_DATA: u32 = 1 << 8;
    pub const APP_CMD: u32 = 1 << 5;
    pub const AKE_SEQ_ERROR: u32 = 1 << 3;
    /// The error bits that are cleared when the status was sent (types C and B of Table 3-28).
    pub const CLEARED_ON_READ: u32 = OUT_OF_RANGE
        | ADDRESS_ERROR
        | BLOCK_LEN_ERROR
        | ERASE_SEQ_ERROR
        | ERASE_PARAM
        | WP_VIOLATION
        | LOCK_UNLOCK_FAIL
        | COM_CRC_ERROR
        | ILLEGAL_COMMAND
        | CARD_ECC_FAILED
        | CC_ERROR
        | ERROR
        | CSD_OVERWRITE
        | WP_ERASE_SKIP
        | ERASE_RESET
        | AKE_SEQ_ERROR;
    /// CURRENT_STATE field (bits 12:9).
    pub fn state_field(s: u32) -> u8 {
        ((s >> 9) & 15) as u8
    }
    /// The 16 status bits an R6 response carries (SD-PM Table 4-15): bits 23, 22, 19 and 12:0 of the card status as bits 15, 14, 13 and 12:0.
    pub fn r6_bits(s: u32) -> u16 {
        (((s >> 23) & 1) << 15 | ((s >> 22) & 1) << 14 | ((s >> 19) & 1) << 13 | (s & 0x1fff)) as u16
    }
    /// The SPI mode R1 byte (SD-PM 5.2.3.1, Figure 5-7) of a card status; `idle` is the in-idle-state bit.
    pub fn spi_r1(s: u32, idle: bool) -> u8 {
        u8::from(idle)
            | u8::from(s & ERASE_RESET != 0) << 1
            | u8::from(s & ILLEGAL_COMMAND != 0) << 2
            | u8::from(s & COM_CRC_ERROR != 0) << 3
            | u8::from(s & ERASE_SEQ_ERROR != 0) << 4
            | u8::from(s & ADDRESS_ERROR != 0) << 5
            | u8::from(s & OUT_OF_RANGE != 0) << 6
    }
    /// The second byte of the SPI mode R2 response (SD-PM 5.2.3.3, Figure 5-8), bit 0 first as listed in the figure.
    pub fn spi_r2_byte2(s: u32) -> u8 {
        u8::from(s & CARD_IS_LOCKED != 0)
            | u8::from(s & (WP_ERASE_SKIP | LOCK_UNLOCK_FAIL) != 0) << 1
            | u8::from(s & ERROR != 0) << 2
            | u8::from(s & CC_ERROR != 0) << 3
            | u8::from(s & CARD_ECC_FAILED != 0) << 4
            | u8::from(s & WP_VIOLATION != 0) << 5
            | u8::from(s & ERASE_PARAM != 0) << 6
            | u8::from(s & (OUT_OF_RANGE | CSD_OVERWRITE) != 0) << 7
    }
}

/// Timing constants of Table 4-17 (SD bus) and Table 5-5 (SPI), in clock cycles (SPI: byte times of 8 clocks where noted).
pub mod timing {
    /// Command response delay, min and max (SD bus).
    pub const NCR_MIN: u32 = 2;
    pub const NCR_MAX: u32 = 64;
    /// Identification: CMD2 and ACMD41 responses come exactly NID cycles after the command.
    pub const NID: u32 = 5;
    pub const NAC_MIN: u32 = 2;
    pub const NRC_MIN: u32 = 8;
    pub const NCC_MIN: u32 = 8;
    pub const NWR_MIN: u32 = 2;
    /// SPI mode (byte times): response delay maximum, write data start minimum, stop token busy maximum.
    pub const SPI_NCR_MAX: u32 = 8;
    pub const SPI_NWR_MIN: u32 = 1;
    pub const SPI_NBR_MAX: u32 = 1;
    /// Clocks the host provides after the last bus transaction (SD-PM 4.5).
    pub const TRAILING_CLOCKS: u32 = 8;
    /// Clocks required after power-up before the first command (SD-PM 4.3.1).
    pub const POWERUP_CLOCKS: u32 = 74;
    /// Identification clock maximum 400 kHz, data transfer 25 MHz (Table 3-7), in ps of the minimum period.
    pub const FOD_MIN_PERIOD_PS: u64 = 2_500_000;
    pub const FPP_MIN_PERIOD_PS: u64 = 40_000;
    pub const TWL_MIN_PS: u64 = 10_000;
    pub const TWH_MIN_PS: u64 = 10_000;
    pub const TISU_PS: u64 = 5_000;
    pub const TIH_PS: u64 = 5_000;
    pub const TODLY_MAX_PS: u64 = 14_000;
    /// Read / write time-outs (SD-PM 4.7.2, 5.1.9.2): 100 ms and 250 ms.
    pub const READ_TIMEOUT_PS: u64 = 100_000_000_000;
    pub const WRITE_TIMEOUT_PS: u64 = 250_000_000_000;
}
