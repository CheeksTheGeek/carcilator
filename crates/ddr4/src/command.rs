// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD79-4C §4.1 Table 35 command truth table, §4.2 Table 36 CKE truth table).

use crate::pins::{Bits, PinsIn};

/// The command/address/control pins registered at one CK rising crossing (the stage features such as CAL, CA
/// parity and gear-down may rewrite or delay before decode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaFrame {
    pub t_ps: u64,
    /// Index of the CK rising edge (0 = first edge after power-on).
    pub cycle: u64,
    pub cke: Bits,
    pub cs_n: Bits,
    pub act_n: Bits,
    pub a: Bits,
    pub bg: Bits,
    pub ba: Bits,
    pub c: Bits,
    pub par: Bits,
    pub odt: Bits,
}

impl CaFrame {
    pub fn sample(t_ps: u64, cycle: u64, p: &PinsIn) -> CaFrame {
        CaFrame {
            t_ps,
            cycle,
            cke: p.cke.masked(1),
            cs_n: p.cs_n.masked(1),
            act_n: p.act_n.masked(1),
            a: p.a.masked(0x3ffff),
            bg: p.bg.masked(3),
            ba: p.ba.masked(3),
            c: p.c.masked(7),
            par: p.par.masked(1),
            odt: p.odt.masked(1),
        }
    }
    pub fn a_bit(&self, i: u32) -> Option<bool> {
        self.a.get(i)
    }
}

/// Burst-length selection of a RD/WR (§4.3, Table 35 A12/BC_n).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstSel {
    /// MR0 fixed BL8 or BC4 (A12 is "V").
    Fixed,
    /// On the fly, A12 = L: BC4.
    Otf4,
    /// On the fly, A12 = H: BL8.
    Otf8,
}

/// A decoded command. Addresses are the sampled values (density-dependent MSBs included; the device masks them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Des,
    Nop,
    /// MRS: `mr` = {BG0, BA1, BA0}, `op` = A17..A0 (A16..A14 are the opcode bits on RAS/CAS/WE pins: always 0 for
    /// an MRS, they are the command), `bg1` must be 0.
    Mrs {
        mr: u32,
        op: u32,
        bg1: bool,
    },
    /// REF; `bg0` selects REF2x/4x in on-the-fly FGR modes (§4.9.1).
    Ref {
        bg0: bool,
    },
    Sre,
    /// Self refresh exit; `nop` = the NOP form (row b).
    Srx {
        nop: bool,
    },
    Pde,
    Pdx,
    /// CKE held low (power-down / self refresh maintained; all other pins don't care).
    CkeLow,
    Pre {
        bg: u32,
        ba: u32,
    },
    Prea,
    Act {
        bg: u32,
        ba: u32,
        row: u32,
    },
    Rd {
        bg: u32,
        ba: u32,
        col: u32,
        ap: bool,
        burst: BurstSel,
    },
    Wr {
        bg: u32,
        ba: u32,
        col: u32,
        ap: bool,
        burst: BurstSel,
    },
    Zqcl,
    Zqcs,
    /// RAS/CAS/WE = L,H,H with ACT_n high: reserved (Table 35 RFU row).
    Rfu,
    /// An encoding not in the truth tables (e.g. CKE H->L with a non-DES/REF command, PDX with a command).
    Illegal {
        why: &'static str,
    },
    /// A pin that selects the command was X/Z.
    Unknown {
        pin: &'static str,
    },
}

impl Command {
    /// Table 35 abbreviation. RD/WR variants follow the burst selection: Fixed -> RD/WR(A), Otf4 -> RDS4/WRS4 ...
    pub fn abbr(&self) -> &'static str {
        use BurstSel::*;
        match self {
            Command::Des => "DES",
            Command::Nop => "NOP",
            Command::Mrs { .. } => "MRS",
            Command::Ref { .. } => "REF",
            Command::Sre => "SRE",
            Command::Srx { .. } => "SRX",
            Command::Pde => "PDE",
            Command::Pdx => "PDX",
            Command::CkeLow => "CKE_L",
            Command::Pre { .. } => "PRE",
            Command::Prea => "PREA",
            Command::Act { .. } => "ACT",
            Command::Rd {
                ap: false,
                burst: Fixed,
                ..
            } => "RD",
            Command::Rd {
                ap: false,
                burst: Otf4,
                ..
            } => "RDS4",
            Command::Rd {
                ap: false,
                burst: Otf8,
                ..
            } => "RDS8",
            Command::Rd {
                ap: true,
                burst: Fixed,
                ..
            } => "RDA",
            Command::Rd {
                ap: true,
                burst: Otf4,
                ..
            } => "RDAS4",
            Command::Rd {
                ap: true,
                burst: Otf8,
                ..
            } => "RDAS8",
            Command::Wr {
                ap: false,
                burst: Fixed,
                ..
            } => "WR",
            Command::Wr {
                ap: false,
                burst: Otf4,
                ..
            } => "WRS4",
            Command::Wr {
                ap: false,
                burst: Otf8,
                ..
            } => "WRS8",
            Command::Wr {
                ap: true,
                burst: Fixed,
                ..
            } => "WRA",
            Command::Wr {
                ap: true,
                burst: Otf4,
                ..
            } => "WRAS4",
            Command::Wr {
                ap: true,
                burst: Otf8,
                ..
            } => "WRAS8",
            Command::Zqcl => "ZQCL",
            Command::Zqcs => "ZQCS",
            Command::Rfu => "RFU",
            Command::Illegal { .. } => "ILLEGAL",
            Command::Unknown { .. } => "UNKNOWN",
        }
    }

    /// DES (or NOP): no operation registered.
    pub fn is_des(&self) -> bool {
        matches!(self, Command::Des | Command::CkeLow)
    }

    /// The bank (bg, ba) a command addresses, if any.
    pub fn bank(&self) -> Option<(u32, u32)> {
        match *self {
            Command::Pre { bg, ba } | Command::Act { bg, ba, .. } => Some((bg, ba)),
            Command::Rd { bg, ba, .. } | Command::Wr { bg, ba, .. } => Some((bg, ba)),
            _ => None,
        }
    }
}

/// Decode context: CKE registered at the previous edge, MR0 burst mode is on-the-fly, the rank is in self refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeCtx {
    pub cke_prev: bool,
    pub otf: bool,
    pub in_self_refresh: bool,
}

fn lvl(b: Bits) -> Option<bool> {
    b.level()
}

/// Decode one frame (Table 35 + Table 36). Only the pins that select the command are required to be known; the
/// device checks the "V"/address pins of the decoded command for X separately.
pub fn decode(f: &CaFrame, ctx: DecodeCtx) -> Command {
    let Some(cke) = lvl(f.cke) else {
        return Command::Unknown { pin: "CKE" };
    };
    match (ctx.cke_prev, cke) {
        (false, false) => return Command::CkeLow,
        (true, true) => {}
        (true, false) => {
            // CKE H->L: PDE with DES, SRE with REF (Table 36); anything else is illegal (note 11).
            return match lvl(f.cs_n) {
                None => Command::Unknown { pin: "CS_n" },
                Some(true) => Command::Pde,
                Some(false) => match core(f) {
                    Ok(Command::Ref { .. }) => Command::Sre,
                    Ok(_) => Command::Illegal {
                        why: "CKE H->L with a command other than DES (PDE) or REF (SRE)",
                    },
                    Err(pin) => Command::Unknown { pin },
                },
            };
        }
        (false, true) => {
            return match lvl(f.cs_n) {
                None => Command::Unknown { pin: "CS_n" },
                Some(true) => {
                    if ctx.in_self_refresh {
                        Command::Srx { nop: false }
                    } else {
                        Command::Pdx
                    }
                }
                Some(false) => match core(f) {
                    Ok(Command::Nop) if ctx.in_self_refresh => Command::Srx { nop: true },
                    Ok(_) => Command::Illegal {
                        why: "CKE L->H with a command other than DES (PDX/SRX) or NOP (SRX)",
                    },
                    Err(pin) => Command::Unknown { pin },
                },
            };
        }
    }
    match lvl(f.cs_n) {
        None => Command::Unknown { pin: "CS_n" },
        Some(true) => Command::Des,
        Some(false) => match core(f) {
            Ok(Command::Rd {
                bg, ba, col, ap, ..
            }) => Command::Rd {
                bg,
                ba,
                col,
                ap,
                burst: burst_sel(f, ctx.otf),
            },
            Ok(Command::Wr {
                bg, ba, col, ap, ..
            }) => Command::Wr {
                bg,
                ba,
                col,
                ap,
                burst: burst_sel(f, ctx.otf),
            },
            Ok(c) => c,
            Err(pin) => Command::Unknown { pin },
        },
    }
}

fn burst_sel(f: &CaFrame, otf: bool) -> BurstSel {
    if !otf {
        return BurstSel::Fixed;
    }
    // A12/BC_n unknown in OTF mode: reported by the X check of the command's pins; treat as BL8.
    match f.a_bit(12) {
        Some(false) => BurstSel::Otf4,
        _ => BurstSel::Otf8,
    }
}

/// CS_n low: decode ACT_n, RAS_n, CAS_n, WE_n (and A10 where it selects the command).
fn core(f: &CaFrame) -> Result<Command, &'static str> {
    let act = lvl(f.act_n).ok_or("ACT_n")?;
    let bg = f.bg.val & 3;
    let ba = f.ba.val & 3;
    if !act {
        // ACT: RAS_n/CAS_n/WE_n are A16/A15/A14.
        return Ok(Command::Act {
            bg,
            ba,
            row: f.a.val & 0x3ffff,
        });
    }
    let ras = f.a_bit(16).ok_or("RAS_n/A16")?;
    let cas = f.a_bit(15).ok_or("CAS_n/A15")?;
    let we = f.a_bit(14).ok_or("WE_n/A14")?;
    let col = f.a.val & 0x3ff;
    let a10 = f.a_bit(10);
    Ok(match (ras, cas, we) {
        (false, false, false) => {
            let mr = ((f.bg.val & 1) << 2) | (f.ba.val & 3);
            Command::Mrs {
                mr,
                op: f.a.val & !(7 << 14),
                bg1: (f.bg.val >> 1) & 1 == 1,
            }
        }
        (false, false, true) => Command::Ref {
            bg0: f.bg.val & 1 == 1,
        },
        (false, true, false) => match a10.ok_or("A10/AP")? {
            false => Command::Pre { bg, ba },
            true => Command::Prea,
        },
        (false, true, true) => Command::Rfu,
        (true, false, false) => Command::Wr {
            bg,
            ba,
            col,
            ap: a10.ok_or("A10/AP")?,
            burst: BurstSel::Fixed,
        },
        (true, false, true) => Command::Rd {
            bg,
            ba,
            col,
            ap: a10.ok_or("A10/AP")?,
            burst: BurstSel::Fixed,
        },
        (true, true, false) => match a10.ok_or("A10/AP")? {
            true => Command::Zqcl,
            false => Command::Zqcs,
        },
        (true, true, true) => Command::Nop,
    })
}

/// The pins (mask per group) a decoded command requires to be at a defined level (Table 35 V/BG/BA/RA/CA/OP cells,
/// note 4). Returns the names of the pin groups that are X/Z.
pub fn undefined_pins(
    f: &CaFrame,
    cmd: &Command,
    bg_mask: u32,
    row_mask: u32,
) -> Vec<&'static str> {
    let mut v = Vec::new();
    let mut need = |name: &'static str, b: Bits, mask: u32| {
        if !b.is_known(mask) {
            v.push(name);
        }
    };
    match cmd {
        Command::Des
        | Command::CkeLow
        | Command::Pde
        | Command::Pdx
        | Command::Srx { nop: false } => {}
        Command::Unknown { .. } | Command::Illegal { .. } => {}
        Command::Act { .. } => {
            need("BG", f.bg, bg_mask);
            need("BA", f.ba, 3);
            need("A (row)", f.a, row_mask);
        }
        Command::Rd { .. } | Command::Wr { .. } => {
            need("BG", f.bg, bg_mask);
            need("BA", f.ba, 3);
            need("A (column/AP/BC_n)", f.a, 0x3ff | 1 << 10 | 1 << 12);
            need("A (V)", f.a, 1 << 11 | 1 << 13);
        }
        Command::Pre { .. } => {
            need("BG", f.bg, bg_mask);
            need("BA", f.ba, 3);
        }
        Command::Mrs { .. } => {
            need("BG", f.bg, 3);
            need("BA", f.ba, 3);
            need("A (opcode)", f.a, 0x3fff);
        }
        _ => {
            // V cells of NOP/REF/SRE/PREA/ZQ/SRX(b): defined level required (note 4).
            need("BG", f.bg, bg_mask);
            need("BA", f.ba, 3);
            need("A (V)", f.a, 0x3fff);
        }
    }
    v
}
