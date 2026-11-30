// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row and column command decode/encode (JESD238B.01 §6.3.1 Tables 30 and 31; docs/ref/hbm3/commands.toml). The row bus R[9:0] and
//! the column bus C[7:0] are independent; every command is a sequence of half-cycle beats.

/// A bank address: pseudo channel, stack ID and BA[3:0].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BankAddr {
    pub pc: u8,
    pub sid: u8,
    pub ba: u8,
}

impl BankAddr {
    /// Bank index within the pseudo channel: SID x 16 + BA.
    pub fn index(&self) -> usize {
        self.sid as usize * 16 + self.ba as usize
    }
    /// Bank group (four banks each, Table 5).
    pub fn group(&self) -> usize {
        self.index() / 4
    }
}

/// A row bus command (first beat of a command; ACT continuation beats are not commands).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCmd {
    Rnop,
    /// ACT: row address in the next two beats (RA[14:8] on the falling beat, RA[7:0] on the following rising beat).
    Act(BankAddr),
    PrePb(BankAddr),
    PreAb { pc: u8 },
    RefPb(BankAddr),
    RefAb { pc: u8 },
    RfmPb(BankAddr),
    RfmAb { pc: u8 },
    Pde,
    Sre,
}

impl RowCmd {
    pub fn abbr(&self) -> &'static str {
        match self {
            RowCmd::Rnop => "RNOP",
            RowCmd::Act(_) => "ACT",
            RowCmd::PrePb(_) => "PREpb",
            RowCmd::PreAb { .. } => "PREab",
            RowCmd::RefPb(_) => "REFpb",
            RowCmd::RefAb { .. } => "REFab",
            RowCmd::RfmPb(_) => "RFMpb",
            RowCmd::RfmAb { .. } => "RFMab",
            RowCmd::Pde => "PDE",
            RowCmd::Sre => "SRE",
        }
    }
    /// The pseudo channel the command is directed to (None = both).
    pub fn pc(&self) -> Option<u8> {
        match self {
            RowCmd::Act(b) | RowCmd::PrePb(b) | RowCmd::RefPb(b) | RowCmd::RfmPb(b) => Some(b.pc),
            RowCmd::PreAb { pc } | RowCmd::RefAb { pc } | RowCmd::RfmAb { pc } => Some(*pc),
            _ => None,
        }
    }
}

fn rb(r: u16, i: u32) -> bool {
    (r >> i) & 1 == 1
}

fn bank_from(r: u16) -> BankAddr {
    BankAddr {
        pc: rb(r, 3) as u8,
        sid: rb(r, 4) as u8 | (rb(r, 5) as u8) << 1,
        ba: rb(r, 6) as u8 | (rb(r, 7) as u8) << 1 | (rb(r, 8) as u8) << 2 | (rb(r, 9) as u8) << 3,
    }
}

/// A reserved or edge-illegal command encoding (the decoders carry no further detail: the device reports it as `cmd_illegal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reserved;

/// Decode a first-beat row command (`rising` = the beat is on a rising CK edge). `Err(Reserved)` = a reserved encoding, or a command that
/// is only defined on the rising edge presented on the falling edge (ACT, REFpb, REFab, RFMpb, RFMab).
pub fn decode_row(r: u16, rising: bool) -> Result<RowCmd, Reserved> {
    let (r0, r1, r2, r3) = (rb(r, 0), rb(r, 1), rb(r, 2), rb(r, 3));
    let cmd = match (r0, r1, r2) {
        (true, true, true) => {
            if r3 {
                RowCmd::Rnop
            } else {
                return Err(Reserved);
            }
        }
        (false, true, true) => RowCmd::Act(bank_from(r)),
        (true, false, false) => RowCmd::PrePb(bank_from(r)),
        (true, false, true) => RowCmd::PreAb { pc: r3 as u8 },
        (false, false, false) => RowCmd::RefPb(bank_from(r)),
        (true, true, false) => {
            if rb(r, 8) {
                RowCmd::RfmAb { pc: r3 as u8 }
            } else {
                RowCmd::RefAb { pc: r3 as u8 }
            }
        }
        (false, false, true) => RowCmd::RfmPb(bank_from(r)),
        (false, true, false) => match r3 {
            true => RowCmd::Pde,
            false => RowCmd::Sre,
        },
    };
    if !rising && matches!(cmd, RowCmd::Act(_) | RowCmd::RefPb(_) | RowCmd::RefAb { .. } | RowCmd::RfmPb(_) | RowCmd::RfmAb { .. }) {
        return Err(Reserved);
    }
    // PDE is R[3:0] = H L H L? Table 30: PDE = L H L H, SRE = L H L L (R0..R3 = L,H,L,H and L,H,L,L)
    Ok(cmd)
}

/// R[9:0] of a first beat.
pub fn encode_row(c: &RowCmd) -> u16 {
    let bank = |b: &BankAddr, r0: bool, r1: bool, r2: bool| -> u16 {
        (r0 as u16)
            | (r1 as u16) << 1
            | (r2 as u16) << 2
            | (b.pc as u16) << 3
            | ((b.sid & 1) as u16) << 4
            | ((b.sid >> 1) as u16) << 5
            | ((b.ba & 1) as u16) << 6
            | (((b.ba >> 1) & 1) as u16) << 7
            | (((b.ba >> 2) & 1) as u16) << 8
            | (((b.ba >> 3) & 1) as u16) << 9
    };
    match c {
        RowCmd::Rnop => 0b1111,
        RowCmd::Act(b) => bank(b, false, true, true),
        RowCmd::PrePb(b) => bank(b, true, false, false),
        RowCmd::PreAb { pc } => 0b0101 | (*pc as u16) << 3,
        RowCmd::RefPb(b) => bank(b, false, false, false),
        RowCmd::RefAb { pc } => 0b011 | (*pc as u16) << 3,
        RowCmd::RfmPb(b) => bank(b, false, false, true),
        RowCmd::RfmAb { pc } => 0b011 | (*pc as u16) << 3 | 1 << 8,
        RowCmd::Pde => 0b1010,
        RowCmd::Sre => 0b0010,
    }
}

/// The R[9:0] of the second (falling) beat of an ACT: H H RA8..RA14 V.
pub fn act_beat2(row: u32) -> u16 {
    0b11 | (((row >> 8) & 0x7f) as u16) << 2
}
/// The R[9:0] of the third (rising) beat of an ACT: H H RA0..RA7.
pub fn act_beat3(row: u32) -> u16 {
    0b11 | ((row & 0xff) as u16) << 2
}

/// A column command: first (rising) beat decoded; the second (falling) beat completes the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColKind {
    Cnop,
    Rd { ap: bool },
    Wr { ap: bool },
    Mrs,
}

/// Decode the first beat C[7:0]: returns the kind and, for RD/WR, (pc, sid, BA0); for MRS (MA4, OP5, OP6, OP7, MA0 packed LSB first).
pub fn decode_col_first(c: u16) -> Result<ColKind, Reserved> {
    let (c0, c1, c2, c3) = (rb(c, 0), rb(c, 1), rb(c, 2), rb(c, 3));
    match (c0, c1, c2) {
        (true, true, true) => Ok(ColKind::Cnop),
        (true, false, true) => Ok(ColKind::Rd { ap: c3 }),
        (true, false, false) => Ok(ColKind::Wr { ap: c3 }),
        (false, false, false) => Ok(ColKind::Mrs),
        _ => Err(Reserved),
    }
}

/// A column command with its full address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColCmd {
    Cnop,
    Rd { bank: BankAddr, col: u8, ap: bool },
    Wr { bank: BankAddr, col: u8, ap: bool },
    Mrs { ma: u8, op: u8 },
}

impl ColCmd {
    pub fn abbr(&self) -> &'static str {
        match self {
            ColCmd::Cnop => "CNOP",
            ColCmd::Rd { ap: false, .. } => "RD",
            ColCmd::Rd { ap: true, .. } => "RDA",
            ColCmd::Wr { ap: false, .. } => "WR",
            ColCmd::Wr { ap: true, .. } => "WRA",
            ColCmd::Mrs { .. } => "MRS",
        }
    }
}

/// Combine the two beats of a column command.
pub fn decode_col(first: u16, second: u16) -> Result<ColCmd, Reserved> {
    Ok(match decode_col_first(first)? {
        ColKind::Cnop => ColCmd::Cnop,
        k @ (ColKind::Rd { .. } | ColKind::Wr { .. }) => {
            let bank = BankAddr {
                pc: rb(first, 4) as u8,
                sid: rb(first, 5) as u8 | (rb(first, 6) as u8) << 1,
                ba: rb(first, 7) as u8 | (rb(second, 0) as u8) << 1 | (rb(second, 1) as u8) << 2 | (rb(second, 2) as u8) << 3,
            };
            let col = ((second >> 3) & 0x1f) as u8;
            match k {
                ColKind::Rd { ap } => ColCmd::Rd { bank, col, ap },
                ColKind::Wr { ap } => ColCmd::Wr { bank, col, ap },
                _ => unreachable!(),
            }
        }
        ColKind::Mrs => {
            // beat R: C3 = MA4, C4 = OP5, C5 = OP6, C6 = OP7, C7 = MA0; beat F: C0..C2 = MA1..MA3, C3..C7 = OP0..OP4
            let ma = (rb(first, 7) as u8) | ((second & 7) as u8) << 1 | (rb(first, 3) as u8) << 4;
            let op = ((second >> 3) & 0x1f) as u8 | (rb(first, 4) as u8) << 5 | (rb(first, 5) as u8) << 6 | (rb(first, 6) as u8) << 7;
            ColCmd::Mrs { ma, op }
        }
    })
}

/// The two beats (rising, falling) C[7:0] of a column command.
pub fn encode_col(c: &ColCmd) -> (u16, u16) {
    match c {
        ColCmd::Cnop => (0b111, 0),
        ColCmd::Rd { bank, col, ap } | ColCmd::Wr { bank, col, ap } => {
            let rd = matches!(c, ColCmd::Rd { .. });
            let first = 1u16
                | (rd as u16) << 2
                | (*ap as u16) << 3
                | (bank.pc as u16) << 4
                | ((bank.sid & 1) as u16) << 5
                | ((bank.sid >> 1) as u16) << 6
                | ((bank.ba & 1) as u16) << 7;
            let second = ((bank.ba >> 1) & 7) as u16 | (*col as u16 & 0x1f) << 3;
            (first, second)
        }
        ColCmd::Mrs { ma, op } => {
            let first = (((ma >> 4) & 1) as u16 * 8) | (((op >> 5) & 1) as u16 * 16) | (((op >> 6) & 1) as u16 * 32) | (((op >> 7) & 1) as u16 * 64) | ((ma & 1) as u16 * 128);
            let second = ((ma >> 1) & 7) as u16 | ((op & 0x1f) as u16) << 3;
            (first, second)
        }
    }
}

/// Even parity bit for the APAR pin: the sum of R[9:0], C[7:0], ARFU and APAR received HIGH must be even (Table 42).
pub fn apar_for(r: u16, c: u16, arfu: bool) -> bool {
    (r.count_ones() + c.count_ones() + arfu as u32) % 2 == 1
}
