// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD79-3F §4.1 Table 6, §4.2 Table 7).

use crate::pins::{Bits, PinsIn};

/// Burst selection of a RD / WR command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstSel {
    /// MR0 A1:A0 = 00 or 10: A12 ignored.
    Fixed,
    /// A12 = L: BC4 on the fly.
    Bc4,
    /// A12 = H: BL8 on the fly.
    Bl8,
}

/// The pins registered at one CK rising crossing.
#[derive(Clone, Copy, Debug)]
pub struct CaFrame {
    pub t_ps: u64,
    pub cycle: u64,
    pub cke: Bits,
    pub cs_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    pub ba: Bits,
    pub a: Bits,
    pub odt: Bits,
}

impl CaFrame {
    pub fn sample(t_ps: u64, cycle: u64, p: &PinsIn) -> CaFrame {
        CaFrame {
            t_ps,
            cycle,
            cke: p.cke,
            cs_n: p.cs_n,
            ras_n: p.ras_n,
            cas_n: p.cas_n,
            we_n: p.we_n,
            ba: p.ba,
            a: p.a,
            odt: p.odt,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Des,
    Nop,
    Act {
        ba: u32,
        row: u32,
    },
    Rd {
        ba: u32,
        col: u32,
        ap: bool,
        burst: BurstSel,
    },
    Wr {
        ba: u32,
        col: u32,
        ap: bool,
        burst: BurstSel,
    },
    Pre {
        ba: u32,
    },
    Prea,
    Ref,
    Mrs {
        mr: u32,
        op: u32,
    },
    Zqcl,
    Zqcs,
    Sre,
    /// SRX / PDX with the command on the bus (false = DES form).
    Srx {
        nop: bool,
    },
    Pde,
    Pdx,
    /// CKE low on both edges (inside power down / self refresh).
    CkeLow,
    /// A pin the command needs is X/Z.
    Unknown {
        pin: &'static str,
    },
    /// An encoding outside the truth tables.
    Illegal {
        why: &'static str,
    },
}

impl Command {
    /// The Table 6 abbreviation (with the on-the-fly forms).
    pub fn abbr(&self) -> &'static str {
        match self {
            Command::Des => "DES",
            Command::Nop => "NOP",
            Command::Act { .. } => "ACT",
            Command::Rd { ap, burst, .. } => match (ap, burst) {
                (false, BurstSel::Fixed) => "RD",
                (false, BurstSel::Bc4) => "RDS4",
                (false, BurstSel::Bl8) => "RDS8",
                (true, BurstSel::Fixed) => "RDA",
                (true, BurstSel::Bc4) => "RDAS4",
                (true, BurstSel::Bl8) => "RDAS8",
            },
            Command::Wr { ap, burst, .. } => match (ap, burst) {
                (false, BurstSel::Fixed) => "WR",
                (false, BurstSel::Bc4) => "WRS4",
                (false, BurstSel::Bl8) => "WRS8",
                (true, BurstSel::Fixed) => "WRA",
                (true, BurstSel::Bc4) => "WRAS4",
                (true, BurstSel::Bl8) => "WRAS8",
            },
            Command::Pre { .. } => "PRE",
            Command::Prea => "PREA",
            Command::Ref => "REF",
            Command::Mrs { .. } => "MRS",
            Command::Zqcl => "ZQCL",
            Command::Zqcs => "ZQCS",
            Command::Sre => "SRE",
            Command::Srx { .. } => "SRX",
            Command::Pde => "PDE",
            Command::Pdx => "PDX",
            Command::CkeLow => "CKE_L",
            Command::Unknown { .. } => "X",
            Command::Illegal { .. } => "ILLEGAL",
        }
    }
    pub fn is_des(&self) -> bool {
        matches!(self, Command::Des | Command::Nop | Command::CkeLow)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DecodeCtx {
    pub cke_prev: bool,
    /// MR0 A1:A0 = 01: A12/BC# selects the burst of every RD/WR.
    pub otf: bool,
}

/// Column address from A0-A9, A11, A13 (§2.11): A10 is AP and A12 is BC#.
pub fn column_of(a: u32) -> u32 {
    (a & 0x3ff) | ((a >> 11) & 1) << 10 | ((a >> 13) & 1) << 11
}

/// Decode one registered frame.
pub fn decode(f: &CaFrame, ctx: DecodeCtx) -> Command {
    let Some(cke) = f.cke.level() else {
        return Command::Unknown { pin: "CKE" };
    };
    if !ctx.cke_prev && !cke {
        return Command::CkeLow;
    }
    let Some(cs) = f.cs_n.level() else {
        return Command::Unknown { pin: "CS#" };
    };
    // DES: CS# high, everything else don't care.
    if cs {
        return match (ctx.cke_prev, cke) {
            (true, true) => Command::Des,
            (true, false) => Command::Pde,
            (false, true) => Command::Srx { nop: false },
            (false, false) => Command::CkeLow,
        };
    }
    let (Some(ras), Some(cas), Some(we)) = (f.ras_n.level(), f.cas_n.level(), f.we_n.level())
    else {
        return Command::Unknown {
            pin: "RAS#/CAS#/WE#",
        };
    };
    let code = (ras as u32) << 2 | (cas as u32) << 1 | we as u32;
    // CKE transitions: only NOP (PDE / PDX / SRX) or REF with CKE falling (SRE) exist.
    match (ctx.cke_prev, cke) {
        (true, false) => {
            return match code {
                0b111 => Command::Pde, // 111 = NOP
                0b001 => Command::Sre, // 001 = REF
                _ => Command::Illegal {
                    why: "CKE falling with a command other than NOP or REF (Table 6, Table 7)",
                },
            };
        }
        (false, true) => {
            return match code {
                0b111 => Command::Srx { nop: true },
                _ => Command::Illegal {
                    why: "CKE rising with a command other than NOP or DES (Table 7 notes 11, 12)",
                },
            };
        }
        _ => {}
    }
    let a = f.a;
    let ba = f.ba.all(3).unwrap_or(8);
    let need_ba = |c: Command| {
        if ba == 8 {
            Command::Unknown { pin: "BA" }
        } else {
            c
        }
    };
    match code {
        0b000 => {
            // MRS
            if ba == 8 || !a.is_known(0xffff) {
                return Command::Unknown {
                    pin: "BA/A (MRS op code)",
                };
            }
            Command::Mrs {
                mr: ba & 3,
                op: a.val & 0xffff,
            }
            .with_ba2(ba)
        }
        0b001 => Command::Ref,
        0b010 => {
            // PRE / PREA
            let Some(a10) = a.get(10) else {
                return Command::Unknown { pin: "A10" };
            };
            if a10 {
                Command::Prea
            } else {
                need_ba(Command::Pre { ba })
            }
        }
        0b011 => need_ba(Command::Act { ba, row: a.val }),
        0b100 | 0b101 => {
            // 100 = WR (RAS# H, CAS# L, WE# L); 101 = RD
            let Some(a10) = a.get(10) else {
                return Command::Unknown { pin: "A10" };
            };
            let Some(a12) = a.get(12) else {
                return Command::Unknown { pin: "A12" };
            };
            let burst = if !ctx.otf {
                BurstSel::Fixed
            } else if a12 {
                BurstSel::Bl8
            } else {
                BurstSel::Bc4
            };
            let col = column_of(a.val);
            let c = if code == 0b101 {
                Command::Rd {
                    ba,
                    col,
                    ap: a10,
                    burst,
                }
            } else {
                Command::Wr {
                    ba,
                    col,
                    ap: a10,
                    burst,
                }
            };
            need_ba(c)
        }
        0b110 => {
            // ZQ (RAS# H, CAS# H, WE# L)
            let Some(a10) = a.get(10) else {
                return Command::Unknown { pin: "A10" };
            };
            if a10 { Command::Zqcl } else { Command::Zqcs }
        }
        0b111 => Command::Nop,
        _ => unreachable!(),
    }
}

impl Command {
    /// BA2 of an MRS must be 0 (RFU): flag it by turning the command into an MRS of the register with bit 2 kept in `mr` bit 2.
    fn with_ba2(self, ba: u32) -> Command {
        match self {
            Command::Mrs { mr, op } => Command::Mrs {
                mr: (mr & 3) | (ba & 4),
                op,
            },
            c => c,
        }
    }
}
