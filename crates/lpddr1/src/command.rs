// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD209B §4 Table 5): the pins registered at one CK rising crossing.

use crate::pins::Bits;

/// The command pins registered at a rising CK crossing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaFrame {
    pub cke: Bits,
    pub cs_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    pub ba: Bits,
    pub a: Bits,
}

/// A decoded command. Address fields are meaningful only when `x_addr` is false.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Deselect,
    Nop,
    Active { ba: u32, row: u32, x_addr: bool },
    Read { ba: u32, a: u32, ap: bool, x_addr: bool },
    Write { ba: u32, a: u32, ap: bool, x_addr: bool },
    BurstTerminate,
    Precharge { ba: u32, x_addr: bool },
    PrechargeAll,
    AutoRefresh,
    /// BA1:BA0 = `ba` (00 MRS, 10 EMRS, 01 SRR, 11 reserved), op-code = the address bus.
    Mrs { ba: u32, op: u32, x_addr: bool },
}

/// A frame the model cannot decode: CS#, RAS#, CAS# or WE# is X/Z (with CS# low).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undefined;

impl Command {
    /// The Table 5 name (as in `docs/ref/lpddr1/commands.toml`).
    pub fn name(&self) -> &'static str {
        match self {
            Command::Deselect => "DESELECT",
            Command::Nop => "NOP",
            Command::Active { .. } => "ACTIVE",
            Command::Read { ap: false, .. } => "READ",
            Command::Read { ap: true, .. } => "READ_AP",
            Command::Write { ap: false, .. } => "WRITE",
            Command::Write { ap: true, .. } => "WRITE_AP",
            Command::BurstTerminate => "BURST_TERMINATE",
            Command::Precharge { .. } => "PRECHARGE",
            Command::PrechargeAll => "PRECHARGE_ALL",
            Command::AutoRefresh => "AUTO_REFRESH",
            Command::Mrs { .. } => "MODE_REGISTER_SET",
        }
    }
    /// NOP or DESELECT.
    pub fn is_nop(&self) -> bool {
        matches!(self, Command::Deselect | Command::Nop)
    }
}

/// The address pins that matter for each command of one organisation (a pin outside the device's address range may float).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddrMasks {
    /// Row address pins (ACTIVE).
    pub row: u32,
    /// Column address pins and A10 (READ, WRITE).
    pub col: u32,
    /// Op-code pins (MODE REGISTER SET).
    pub mrs: u32,
}

impl AddrMasks {
    /// Every pin A13..A0.
    pub const FULL: AddrMasks = AddrMasks { row: 0x3fff, col: 0x3fff, mrs: 0x3fff };
}

/// Decode Table 5 (CKE is handled by the caller: Table 7). `Err` = an X/Z on a decisive pin.
pub fn decode(f: &CaFrame, m: &AddrMasks) -> Result<Command, Undefined> {
    let cs = f.cs_n.level().ok_or(Undefined)?;
    if cs {
        return Ok(Command::Deselect);
    }
    let (ras, cas, we) = (f.ras_n.level().ok_or(Undefined)?, f.cas_n.level().ok_or(Undefined)?, f.we_n.level().ok_or(Undefined)?);
    let ba_known = f.ba.is_known(3);
    let ba = f.ba.val & 3;
    let a = f.a.val;
    let a10 = f.a.get(10);
    let col_x = !ba_known || a10.is_none() || !f.a.is_known(m.col);
    Ok(match (ras, cas, we) {
        (true, true, true) => Command::Nop,
        (false, true, true) => Command::Active { ba, row: a, x_addr: !ba_known || !f.a.is_known(m.row) },
        (true, false, true) => Command::Read { ba, a, ap: a10 == Some(true), x_addr: col_x },
        (true, false, false) => Command::Write { ba, a, ap: a10 == Some(true), x_addr: col_x },
        (true, true, false) => Command::BurstTerminate,
        (false, true, false) => match a10 {
            Some(true) => Command::PrechargeAll,
            Some(false) => Command::Precharge { ba, x_addr: !ba_known },
            None => Command::Precharge { ba, x_addr: true },
        },
        (false, false, true) => Command::AutoRefresh,
        (false, false, false) => Command::Mrs { ba, op: a, x_addr: !ba_known || !f.a.is_known(m.mrs) },
    })
}
