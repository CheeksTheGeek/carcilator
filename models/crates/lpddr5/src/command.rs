// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode: CS at R1 and CA[6:0] at R1 / F1 -> [`Cmd`] (JESD209-5C §7.1.1 Tables 201/202). `docs/ref/lpddr5/commands.toml` is the
//! machine-readable form of the same table; `tests/kat_decode.rs` checks every row against this decoder.

use crate::timing::Org;

/// CA[6:0] of one edge as a 7-bit value (bit i = CAi).
pub type Ca = u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CasOps {
    pub ws_wr: bool,
    pub ws_rd: bool,
    pub ws_fs: bool,
    pub dc: u8,
    pub wrx: bool,
    pub wxsa: bool,
    pub wxsb_b3: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Pde,
    /// R14..R17 (4 bits) and R11..R13 with the bank (flat bank number).
    Act1 { bank: u8, row_hi: u8 },
    /// R0..R10 (ACT-2: R7..R10 at R1, R0..R6 at F1).
    Act2 { row_lo: u16 },
    /// `bank` None = all banks (AB).
    Pre { bank: Option<u8> },
    Ref { bank: Option<u8> },
    Rfm { bank: Option<u8>, sb0: bool },
    Drfm { bank: u8 },
    /// `bl32` for WR32 / RD32, `c` = C0..C5 (bit i = Ci), `ap` auto-precharge.
    Mwr { bank: u8, c: u8, ap: bool },
    Wr { bank: u8, c: u8, ap: bool, bl32: bool },
    Rd { bank: u8, c: u8, ap: bool, bl32: bool, b4: bool },
    Cas(CasOps),
    Mpc(u8),
    Sre { pd: bool, dsm: bool },
    Srx,
    Mrw1(u8),
    Mrw2(u8),
    Mrr(u8),
    Wff,
    Rff,
    Rdc,
}

impl Cmd {
    /// Table 201 abbreviation.
    pub fn abbr(&self) -> &'static str {
        match self {
            Cmd::Des => "DES",
            Cmd::Nop => "NOP",
            Cmd::Pde => "PDE",
            Cmd::Act1 { .. } => "ACT-1",
            Cmd::Act2 { .. } => "ACT-2",
            Cmd::Pre { .. } => "PRE",
            Cmd::Ref { .. } => "REF",
            Cmd::Rfm { .. } => "RFM",
            Cmd::Drfm { .. } => "DRFMpb",
            Cmd::Mwr { .. } => "MWR",
            Cmd::Wr { bl32: false, .. } => "WR",
            Cmd::Wr { bl32: true, .. } => "WR32",
            Cmd::Rd { bl32: false, .. } => "RD",
            Cmd::Rd { bl32: true, .. } => "RD32",
            Cmd::Cas(_) => "CAS",
            Cmd::Mpc(_) => "MPC",
            Cmd::Sre { .. } => "SRE",
            Cmd::Srx => "SRX",
            Cmd::Mrw1(_) => "MRW-1",
            Cmd::Mrw2(_) => "MRW-2",
            Cmd::Mrr(_) => "MRR",
            Cmd::Wff => "WFF",
            Cmd::Rff => "RFF",
            Cmd::Rdc => "RDC",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The command / address bits are not in the truth table (or invalid in this bank architecture).
    Illegal(String),
    /// CAS operand combination not allowed (Table 202).
    CasOperands,
}

fn b(v: Ca, i: u32) -> bool {
    (v >> i) & 1 == 1
}

/// Flat bank number from F1 for the bank architecture (BG: bank = BG x 4 + BA; 16B: BA3..0; 8B: BA2..0).
pub fn bank_of(org: Org, f1: Ca) -> u8 {
    let ba = f1 & 3;
    match org {
        Org::Bg => (b(f1, 3) as u8) << 3 | (b(f1, 2) as u8) << 2 | ba,
        Org::B16 => f1 & 0xf,
        Org::B8 => f1 & 7,
    }
}

/// Decode a command from `cs` at R1 and the CA values at R1 / F1. PDE's CS-low-at-R2 half is tracked by the device.
pub fn decode(cs: bool, r1: Ca, f1: Ca, org: Org) -> Result<Cmd, DecodeError> {
    if !cs {
        return Ok(Cmd::Des);
    }
    let ca = |i| b(r1, i);
    let bank = bank_of(org, f1);
    let c_bits = |r1: Ca, f1: Ca| -> u8 {
        (ca(3) as u8) | (b(f1, 4) as u8) << 1 | (b(f1, 5) as u8) << 2 | (b(r1, 4) as u8) << 3 | (b(r1, 5) as u8) << 4 | (b(r1, 6) as u8) << 5
    };
    let ap = b(f1, 6);
    let c = c_bits(r1, f1);
    if r1 == 0 {
        return Ok(Cmd::Nop);
    }
    if r1 == 0x40 {
        return Ok(Cmd::Pde);
    }
    let low3 = r1 & 7;
    match low3 {
        // CA0 CA1 CA2 = H H H
        0b111 => {
            let row_hi = (r1 >> 3) & 0xf;
            let row_mid = (f1 >> 4) & 7;
            Ok(Cmd::Act1 { bank, row_hi: row_hi << 3 | row_mid })
        }
        // H H L: ACT-2
        0b011 => {
            let row_lo = ((r1 >> 3) & 0xf) as u16;
            Ok(Cmd::Act2 { row_lo: row_lo << 7 | (f1 & 0x7f) as u16 })
        }
        // H L L: RD ; H L H: RD32  (CA0=1, CA1=0)
        0b001 => Ok(Cmd::Rd { bank, c, ap, bl32: false, b4: org == Org::B8 && b(f1, 3) }),
        0b101 => {
            if org == Org::B8 {
                return Err(DecodeError::Illegal("RD32 is valid in BG / 16B mode only (Table 201 note 11)".into()));
            }
            Ok(Cmd::Rd { bank, c, ap, bl32: true, b4: false })
        }
        // L H L: MWR ; L H H: WR (CA0=0, CA1=1)
        0b010 => Ok(Cmd::Mwr { bank, c, ap }),
        0b110 => Ok(Cmd::Wr { bank, c, ap, bl32: false }),
        // L L H: WR32 (CA3 = L) or CAS (CA3 = H)
        0b100 => {
            if !b(r1, 3) {
                if org == Org::B8 {
                    return Err(DecodeError::Illegal("WR32 is valid in BG / 16B mode only (Table 201 note 8)".into()));
                }
                // WR32: R1 = L L H L C3 C4 C5; C0 is not in R1 (shares the CA3 position with the decode bit)
                let c = (b(f1, 4) as u8) << 1 | (b(f1, 5) as u8) << 2 | (b(r1, 4) as u8) << 3 | (b(r1, 5) as u8) << 4 | (b(r1, 6) as u8) << 5;
                Ok(Cmd::Wr { bank, c, ap, bl32: true })
            } else {
                let ops = CasOps {
                    ws_wr: b(r1, 4),
                    ws_rd: b(r1, 5),
                    ws_fs: b(r1, 6),
                    dc: f1 & 0xf,
                    wrx: b(f1, 4),
                    wxsa: b(f1, 5),
                    wxsb_b3: b(f1, 6),
                };
                cas_ok(&ops)?;
                Ok(Cmd::Cas(ops))
            }
        }
        // L L L: miscellaneous family, selected by CA3..CA6
        0b000 => misc(r1, f1, org, bank),
        _ => Err(DecodeError::Illegal(format!("CA[6:0]={r1:07b} at R1 is not a command"))),
    }
}

fn cas_ok(o: &CasOps) -> Result<(), DecodeError> {
    let dc = o.dc != 0;
    let ok = match (o.ws_wr, o.ws_rd, o.ws_fs) {
        (true, false, false) => (!o.wrx && !o.wxsa && !o.wxsb_b3) || (o.wrx && !dc),
        (false, true, false) => !dc && !o.wrx && !o.wxsa,
        (false, false, true) | (true, true, true) | (true, false, true) => !dc && !o.wrx && !o.wxsa && !o.wxsb_b3,
        (false, false, false) => (!o.wrx && !o.wxsa && !o.wxsb_b3) || (!dc && o.wrx) || (!dc && !o.wrx && !o.wxsa && o.wxsb_b3),
        _ => false,
    };
    if ok { Ok(()) } else { Err(DecodeError::CasOperands) }
}

fn misc(r1: Ca, f1: Ca, org: Org, bank: u8) -> Result<Cmd, DecodeError> {
    let g = |i| b(r1, i);
    // CA3..CA6 of R1
    match (g(3), g(4), g(5), g(6)) {
        // L L L H H H H: PRECHARGE (the MR75 address-sample variants differ only in F1 CA5 / CA6 and are not modelled)
        (true, true, true, true) => Ok(Cmd::Pre { bank: if b(f1, 6) { None } else { Some(bank) } }),
        // L L L H H H L: REF / RFM / DRFMpb family
        (true, true, true, false) => {
            let ab = b(f1, 6);
            if !b(f1, 3) {
                return Ok(Cmd::Ref { bank: if ab { None } else { Some(bank_ref(org, f1)) } });
            }
            // CA3 = H at F1
            if b(f1, 5) {
                if org == Org::B8 {
                    return Err(DecodeError::Illegal("DRFMpb is valid in BG / 16B mode only (Table 201)".into()));
                }
                return Ok(Cmd::Drfm { bank: (f1 & 7) | (b(f1, 4) as u8) << 3 });
            }
            Ok(Cmd::Rfm { bank: if ab { None } else { Some(bank_ref(org, f1)) }, sb0: b(f1, 4) })
        }
        // L L L L H H OP7: MPC
        (false, true, true, op7) => {
            Ok(Cmd::Mpc((op7 as u8) << 7 | (f1 & 0x7f)))
        }
        // L L L L L H H / L: WFF / RFF
        (false, false, true, true) => Ok(Cmd::Wff),
        (false, false, true, false) => Ok(Cmd::Rff),
        // L L L L H L H: RDC
        (false, true, false, true) => Ok(Cmd::Rdc),
        // L L L H L H H: SRE ; L L L H L H L: SRX
        (true, false, true, true) => Ok(Cmd::Sre { pd: b(f1, 6), dsm: b(f1, 5) }),
        (true, false, true, false) => Ok(Cmd::Srx),
        // L L L H H L H: MRW-1 ; L L L H H L L: MRR
        (true, true, false, true) => Ok(Cmd::Mrw1(f1 & 0x7f)),
        (true, true, false, false) => Ok(Cmd::Mrr(f1 & 0x7f)),
        // L L L H L L OP7: MRW-2
        (true, false, false, op7) => Ok(Cmd::Mrw2((op7 as u8) << 7 | (f1 & 0x7f))),
        _ => Err(DecodeError::Illegal(format!("CA[6:0]={r1:07b} at R1 is not a command"))),
    }
}

/// Bank selector of REF / RFM: BA0, BA1 and BG0 (BG mode) / BA2 (16B, 8B); CA3 at F1 is the REF / RFM select. In BG and 16B mode this is the
/// 3-bit pair index n of Tables 235/236: the command refreshes banks n and n + 8 (BG1 / BA3 is X); in 8B mode it is the bank.
fn bank_ref(_org: Org, f1: Ca) -> u8 {
    f1 & 7
}
