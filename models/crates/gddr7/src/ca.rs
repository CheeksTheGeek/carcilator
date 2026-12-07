// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CA bus (JESD239F §2.5-§2.8, §6.1-§6.4, Table 74 / Table 75): CABI and CAPAR on a 4-cycle frame, and the decode and encode of the
//! row-bus (CA[2:0]) and column-bus (CA[4:3]) commands.
//!
//! A frame is 4 WCK cycles x CA[4:0] (one CK4 cycle). Bit positions inside a frame: CABI = CA1 of cycle 0, CAPAR = CA4 of cycle 3; the
//! even parity covers all 20 bits including both. Commands of 8 WCK cycles (ACT, MRS, LDFF on the row bus; RD, RDA, WR, WRA, IRD, RDTR,
//! RDWTEC, WRTR, RCKSTRT, RCKSTOP on the column bus) span two frames, each with its own CABI and CAPAR.

use crate::level::Level;

/// One frame: `[cycle][CA pin]` of the received levels.
pub type Frame = [[Level; 5]; 4];

/// Even parity: true when the number of ones is even.
pub fn parity_ok(bits: &[bool; 20]) -> bool {
    bits.iter().filter(|&&b| b).count() % 2 == 0
}

/// The 20 bits of a frame in order cycle 0 pins 0..4, cycle 1 ..., or None when a pin is not a defined NRZ level.
pub fn frame_bits(f: &Frame) -> Option<[bool; 20]> {
    let mut v = [false; 20];
    for c in 0..4 {
        for p in 0..5 {
            v[5 * c + p] = f[c][p].bit()?;
        }
    }
    Some(v)
}

/// Compose a frame from logical bits (`l[cycle][pin]`, the CABI and CAPAR positions are ignored): sets CABI = 1 (or applies the
/// inversion rule of §2.8 Figure 4 when `cabi_en`), computes the even CAPAR, inverts when more than 10 of the 20 bits are low (the
/// count is of low bits: after inversion at most 9 pins are low, §2.8). `cabi_en` false sends CABI high; `par_en` false sends CAPAR high.
/// "Defined here": Figure 4 does not say what is counted; the statement "a maximum of 9 CA inputs driven LOW" fixes it.
pub fn compose(l: &[[bool; 5]; 4], cabi_en: bool, par_en: bool) -> Frame {
    let mut b = [false; 20];
    for c in 0..4 {
        for p in 0..5 {
            b[5 * c + p] = l[c][p];
        }
    }
    b[1] = true; // CABI (cycle 0, CA1)
    b[19] = false;
    if par_en {
        let ones = b.iter().filter(|&&x| x).count();
        b[19] = ones % 2 == 1; // make the total even
    } else {
        b[19] = true;
    }
    if cabi_en {
        let lows = b.iter().filter(|&&x| !x).count();
        if lows > 10 {
            for x in b.iter_mut() {
                *x = !*x;
            }
        }
    }
    let mut f = [[Level::X; 5]; 4];
    for c in 0..4 {
        for p in 0..5 {
            f[c][p] = Level::from_bit(b[5 * c + p]);
        }
    }
    f
}

/// The logical bits of a received frame: when `cabi_en` and the CABI bit is low every bit is inverted. Returns (logical bits, CABI was low).
pub fn uninvert(f: &Frame, cabi_en: bool) -> Option<([[bool; 5]; 4], bool)> {
    let raw = frame_bits(f)?;
    let inv = cabi_en && !raw[1];
    let mut l = [[false; 5]; 4];
    for c in 0..4 {
        for p in 0..5 {
            l[c][p] = raw[5 * c + p] ^ inv;
        }
    }
    Some((l, inv))
}

/// A decoded row-bus command (Table 75).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCmd {
    /// RNOP1 or RNOP2 (the two encodings do the same).
    Nop,
    Act { bank: u8, row: u32 },
    Mrs { mr: u8, op: u16 },
    Ldff { b: u8, d: u16 },
    Prepb { bank: u8, drfm: bool },
    Preab,
    Refpb { bank: u8 },
    Refab { tr: bool },
    Rfmpb { bank: u8, drfm: bool },
    Rfmab,
    Pde,
    Sle,
    Sre { tr: bool },
    Srse,
    PdxSrx,
    Cate,
}

impl RowCmd {
    pub fn name(&self) -> &'static str {
        match self {
            RowCmd::Nop => "RNOP",
            RowCmd::Act { .. } => "ACT",
            RowCmd::Mrs { .. } => "MRS",
            RowCmd::Ldff { .. } => "LDFF",
            RowCmd::Prepb { .. } => "PREpb",
            RowCmd::Preab => "PREab",
            RowCmd::Refpb { .. } => "REFpb",
            RowCmd::Refab { .. } => "REFab",
            RowCmd::Rfmpb { .. } => "RFMpb",
            RowCmd::Rfmab => "RFMab",
            RowCmd::Pde => "PDE",
            RowCmd::Sle => "SLE",
            RowCmd::Sre { .. } => "SRE",
            RowCmd::Srse => "SRSE",
            RowCmd::PdxSrx => "PDX/SRX",
            RowCmd::Cate => "CATE",
        }
    }
    /// A command that pairs only with CNOP1 / CNOP2 on the column bus (Table 75 column "CNOP1" / "CNOP2").
    pub fn needs_cnop(&self) -> bool {
        matches!(self, RowCmd::Mrs { .. } | RowCmd::Ldff { .. } | RowCmd::Pde | RowCmd::Sle | RowCmd::Sre { .. } | RowCmd::Srse | RowCmd::PdxSrx | RowCmd::Cate)
    }
}

/// A decoded column-bus command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColCmd {
    /// CNOP1 (`two` = false) or CNOP2.
    Cnop { two: bool },
    Ird { ira: u8 },
    Rdtr,
    Rdwtec,
    Wrtr,
    Rckstrt,
    Rckstop,
    Rd { bank: u8, col: u8, ap: bool },
    Wr { bank: u8, col: u8, ap: bool },
}

impl ColCmd {
    pub fn name(&self) -> &'static str {
        match self {
            ColCmd::Cnop { .. } => "CNOP",
            ColCmd::Ird { .. } => "IRD",
            ColCmd::Rdtr => "RDTR",
            ColCmd::Rdwtec => "RDWTEC",
            ColCmd::Wrtr => "WRTR",
            ColCmd::Rckstrt => "RCKSTRT",
            ColCmd::Rckstop => "RCKSTOP",
            ColCmd::Rd { ap: false, .. } => "RD",
            ColCmd::Rd { ap: true, .. } => "RDA",
            ColCmd::Wr { ap: false, .. } => "WR",
            ColCmd::Wr { ap: true, .. } => "WRA",
        }
    }
}

/// What one frame of one bus yields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot<C> {
    /// A command completed at the end of this frame.
    Cmd(C),
    /// The first frame of an 8-cycle command.
    First,
    /// An encoding outside Table 75 (reported as CMD(illegal)).
    Illegal,
}

#[derive(Clone, Copy, Debug)]
enum RowPending {
    Act { bank: u8, hi: u32 },
    Mrs { mr: u8, op_hi: u16 },
    Ldff { b: u8, d_hi: u16 },
}

#[derive(Clone, Copy, Debug)]
enum ColPending {
    Rw { wr: bool, bank: u8, ap: bool },
    Ird,
    Other(ColCmd),
}

/// Per-channel command decoder; feed it one logical frame at a time.
#[derive(Clone, Debug, Default)]
pub struct CaDecoder {
    row: Option<RowPending>,
    col: Option<ColPending>,
}

fn bit(b: bool, i: u32) -> u32 {
    (b as u32) << i
}

impl CaDecoder {
    pub fn new() -> CaDecoder {
        CaDecoder::default()
    }
    /// Drop any half-received 8-cycle command (reset, CA training, a CA parity error).
    pub fn clear(&mut self) {
        self.row = None;
        self.col = None;
    }

    /// Decode one logical frame `l[cycle][pin]` (H = true). Returns the row and column slots (None = continuation consumed / nothing).
    pub fn frame(&mut self, l: &[[bool; 5]; 4]) -> (Slot<RowCmd>, Slot<ColCmd>) {
        (self.row_bus(l), self.col_bus(l))
    }

    fn row_bus(&mut self, l: &[[bool; 5]; 4]) -> Slot<RowCmd> {
        let c = |cy: usize, pin: usize| l[cy][pin];
        if let Some(p) = self.row.take() {
            // the second frame of ACT / MRS / LDFF: cycles 4..7
            let r = (c(0, 0), c(0, 2), c(1, 0), c(1, 1), c(1, 2), c(2, 0), c(2, 1), c(2, 2), c(3, 0), c(3, 1), c(3, 2));
            return match p {
                RowPending::Act { bank, hi } => {
                    // R9 R10 / R6 R7 R8 / R3 R4 R5 / R0 R1 R2
                    let row = hi | bit(r.0, 9) | bit(r.1, 10) | bit(r.2, 6) | bit(r.3, 7) | bit(r.4, 8) | bit(r.5, 3) | bit(r.6, 4) | bit(r.7, 5) | bit(r.8, 0) | bit(r.9, 1) | bit(r.10, 2);
                    Slot::Cmd(RowCmd::Act { bank, row })
                }
                RowPending::Mrs { mr, op_hi } => {
                    // OP9 OP10 / OP6 OP7 OP8 / OP3 OP4 OP5 / OP0 OP1 OP2
                    let op = op_hi | bit(r.0, 9) as u16 | (bit(r.1, 10) as u16) | (bit(r.2, 6) as u16) | (bit(r.3, 7) as u16) | (bit(r.4, 8) as u16) | (bit(r.5, 3) as u16) | (bit(r.6, 4) as u16) | (bit(r.7, 5) as u16) | (bit(r.8, 0) as u16) | (bit(r.9, 1) as u16) | (bit(r.10, 2) as u16);
                    Slot::Cmd(RowCmd::Mrs { mr, op })
                }
                RowPending::Ldff { b, d_hi } => {
                    let d = d_hi | bit(r.0, 9) as u16 | (bit(r.1, 10) as u16) | (bit(r.2, 6) as u16) | (bit(r.3, 7) as u16) | (bit(r.4, 8) as u16) | (bit(r.5, 3) as u16) | (bit(r.6, 4) as u16) | (bit(r.7, 5) as u16) | (bit(r.8, 0) as u16) | (bit(r.9, 1) as u16) | (bit(r.10, 2) as u16);
                    Slot::Cmd(RowCmd::Ldff { b, d })
                }
            };
        }
        let (c00, c02) = (c(0, 0), c(0, 2));
        let (c10, c11, c12) = (c(1, 0), c(1, 1), c(1, 2));
        let (c20, c21, c22) = (c(2, 0), c(2, 1), c(2, 2));
        let (c30, c31, c32) = (c(3, 0), c(3, 1), c(3, 2));
        let bank = |hi2: bool, hi3: bool, lo0: bool, lo1: bool| (bit(hi2, 2) | bit(hi3, 3) | bit(lo0, 0) | bit(lo1, 1)) as u8;
        if !c00 {
            // ACT: R16 (CA2 c0), R13 R14 R15 (c1), BA2 BA3 R12 (c2), BA0 BA1 R11 (c3)
            let hi = bit(c02, 16) | bit(c10, 13) | bit(c11, 14) | bit(c12, 15) | bit(c22, 12) | bit(c32, 11);
            self.row = Some(RowPending::Act { bank: bank(c20, c21, c30, c31), hi });
            return Slot::First;
        }
        if c02 {
            // H x H: RNOP / MRS / LDFF / PRE
            return match (c10, c11, c12) {
                (true, true, true) => Slot::Cmd(RowCmd::Nop),
                (false, true, m5) => {
                    // MRS: M5 (c1 CA2), M2 M3 M4 (c2), M0 M1 OP11 (c3)
                    let mr = (bit(m5, 5) | bit(c20, 2) | bit(c21, 3) | bit(c22, 4) | bit(c30, 0) | bit(c31, 1)) as u8;
                    self.row = Some(RowPending::Mrs { mr, op_hi: (bit(c32, 11)) as u16 });
                    Slot::First
                }
                (true, false, false) => {
                    // LDFF: B2 B3 B4 (c2), B0 B1 (c3); D10 / D9.. in the second frame
                    let b = (bit(c20, 2) | bit(c21, 3) | bit(c22, 4) | bit(c30, 0) | bit(c31, 1)) as u8;
                    self.row = Some(RowPending::Ldff { b, d_hi: 0 });
                    Slot::First
                }
                (false, false, true) => Slot::Cmd(RowCmd::Prepb { bank: bank(c20, c21, c30, c31), drfm: c22 }),
                (false, false, false) => Slot::Cmd(RowCmd::Preab),
                _ => Slot::Illegal,
            };
        }
        // H x L: refresh family and the power / training group
        match (c10, c11, c12) {
            (false, true, true) => Slot::Cmd(RowCmd::Refpb { bank: bank(c20, c21, c30, c31) }),
            (false, true, false) => Slot::Cmd(RowCmd::Refab { tr: c31 }),
            (true, false, true) => Slot::Cmd(RowCmd::Rfmpb { bank: bank(c20, c21, c30, c31), drfm: c22 }),
            (true, false, false) => Slot::Cmd(RowCmd::Rfmab),
            (false, false, false) => {
                // PDE SLE SRE SRSE PDX: cycles 2 and 3
                match ((c20, c21, c22), (c30, c31, c32)) {
                    ((false, true, true), (true, true, true)) => Slot::Cmd(RowCmd::Pde),
                    ((true, true, true), (true, true, true)) => Slot::Cmd(RowCmd::Sle),
                    ((false, false, true), (true, tr, true)) => Slot::Cmd(RowCmd::Sre { tr }),
                    ((true, false, true), (true, true, true)) => Slot::Cmd(RowCmd::Srse),
                    ((true, true, false), (true, true, false)) => Slot::Cmd(RowCmd::PdxSrx),
                    _ => Slot::Illegal,
                }
            }
            (false, false, true) => {
                // CATE: cycle 2 = V L L, cycle 3 = V V V
                if !c21 && !c22 { Slot::Cmd(RowCmd::Cate) } else { Slot::Illegal }
            }
            _ => Slot::Illegal,
        }
    }

    fn col_bus(&mut self, l: &[[bool; 5]; 4]) -> Slot<ColCmd> {
        let c = |cy: usize, pin: usize| l[cy][pin];
        if let Some(p) = self.col.take() {
            return match p {
                ColPending::Rw { wr, bank, ap } => {
                    // C5 C6 / C3 C4 / C1 C2 / C0 CAPAR (CA3 = C5, C3, C1, C0)
                    let col = (bit(c(0, 3), 5) | bit(c(1, 3), 3) | bit(c(1, 4), 4) | bit(c(2, 3), 1) | bit(c(2, 4), 2) | bit(c(3, 3), 0)) as u8;
                    // C6 (CA4 of cycle 0) is reserved: must not be 1 below 96 Gb; recorded in the column
                    let col = col | (bit(c(0, 4), 6) as u8);
                    Slot::Cmd(if wr { ColCmd::Wr { bank, col, ap } } else { ColCmd::Rd { bank, col, ap } })
                }
                ColPending::Ird => {
                    // OP5 OP6 / OP3 OP4 / OP1 OP2 / OP0 CAPAR
                    let ira = (bit(c(0, 3), 5) | bit(c(0, 4), 6) | bit(c(1, 3), 3) | bit(c(1, 4), 4) | bit(c(2, 3), 1) | bit(c(2, 4), 2) | bit(c(3, 3), 0)) as u8;
                    Slot::Cmd(ColCmd::Ird { ira })
                }
                ColPending::Other(x) => Slot::Cmd(x),
            };
        }
        let (c03, c04) = (c(0, 3), c(0, 4));
        let (c13, c14) = (c(1, 3), c(1, 4));
        let (c23, c24) = (c(2, 3), c(2, 4));
        let c33 = c(3, 3);
        match (c03, c04) {
            (false, true) | (true, false) => {
                // RD / RDA (CA3 c3 H = RD, L = RDA) and WR / WRA
                let bank = (bit(c13, 2) | bit(c14, 3) | bit(c23, 0) | bit(c24, 1)) as u8;
                self.col = Some(ColPending::Rw { wr: c03, bank, ap: !c33 });
                Slot::First
            }
            (false, false) => Slot::Illegal,
            (true, true) => match (c13, c14) {
                (true, true) => Slot::Cmd(ColCmd::Cnop { two: c23 && c(2, 4) && c33 && c(3, 4) }),
                (false, false) => {
                    self.col = Some(ColPending::Ird);
                    Slot::First
                }
                (false, true) => {
                    // RDTR (c3 CA3 = L) / RDWTEC (H)
                    self.col = Some(ColPending::Other(if c33 { ColCmd::Rdwtec } else { ColCmd::Rdtr }));
                    Slot::First
                }
                (true, false) => match (c23, c33) {
                    (true, true) => {
                        self.col = Some(ColPending::Other(ColCmd::Wrtr));
                        Slot::First
                    }
                    (true, false) => {
                        self.col = Some(ColPending::Other(ColCmd::Rckstop));
                        Slot::First
                    }
                    (false, false) => {
                        self.col = Some(ColPending::Other(ColCmd::Rckstrt));
                        Slot::First
                    }
                    (false, true) => Slot::Illegal,
                },
            },
        }
    }
}

// ----------------------------------------------------------------------------------------------------------- encoder (tests, controllers)

/// Row-bus cycles `[CA0, CA1, CA2]` (CA1 of cycle 0 and 4 is the CABI position, left true) of a command: 4 or 8 cycles.
pub fn encode_row(c: &RowCmd) -> Vec<[bool; 3]> {
    let b = |v: u32, i: u32| (v >> i) & 1 != 0;
    let t = true;
    let f = false;
    match *c {
        RowCmd::Nop => vec![[t, t, t], [t, t, t], [t, t, t], [t, t, t]],
        RowCmd::Act { bank, row } => {
            let (ba, r) = (bank as u32, row);
            vec![
                [f, t, b(r, 16)],
                [b(r, 13), b(r, 14), b(r, 15)],
                [b(ba, 2), b(ba, 3), b(r, 12)],
                [b(ba, 0), b(ba, 1), b(r, 11)],
                [b(r, 9), t, b(r, 10)],
                [b(r, 6), b(r, 7), b(r, 8)],
                [b(r, 3), b(r, 4), b(r, 5)],
                [b(r, 0), b(r, 1), b(r, 2)],
            ]
        }
        RowCmd::Mrs { mr, op } => {
            let (m, o) = (mr as u32, op as u32);
            vec![
                [t, t, t],
                [f, t, b(m, 5)],
                [b(m, 2), b(m, 3), b(m, 4)],
                [b(m, 0), b(m, 1), b(o, 11)],
                [b(o, 9), t, b(o, 10)],
                [b(o, 6), b(o, 7), b(o, 8)],
                [b(o, 3), b(o, 4), b(o, 5)],
                [b(o, 0), b(o, 1), b(o, 2)],
            ]
        }
        RowCmd::Ldff { b: bp, d } => {
            let (p, o) = (bp as u32, d as u32);
            vec![
                [t, t, t],
                [t, f, f],
                [b(p, 2), b(p, 3), b(p, 4)],
                [b(p, 0), b(p, 1), t],
                [b(o, 9), t, b(o, 10)],
                [b(o, 6), b(o, 7), b(o, 8)],
                [b(o, 3), b(o, 4), b(o, 5)],
                [b(o, 0), b(o, 1), b(o, 2)],
            ]
        }
        RowCmd::Prepb { bank, drfm } => {
            let ba = bank as u32;
            vec![[t, t, t], [f, f, t], [b(ba, 2), b(ba, 3), drfm], [b(ba, 0), b(ba, 1), t]]
        }
        RowCmd::Preab => vec![[t, t, t], [f, f, f], [t, t, t], [t, t, t]],
        RowCmd::Refpb { bank } => {
            let ba = bank as u32;
            vec![[t, t, f], [f, t, t], [b(ba, 2), b(ba, 3), t], [b(ba, 0), b(ba, 1), t]]
        }
        RowCmd::Refab { tr } => vec![[t, t, f], [f, t, f], [t, t, t], [t, tr, t]],
        RowCmd::Rfmpb { bank, drfm } => {
            let ba = bank as u32;
            vec![[t, t, f], [t, f, t], [b(ba, 2), b(ba, 3), drfm], [b(ba, 0), b(ba, 1), t]]
        }
        RowCmd::Rfmab => vec![[t, t, f], [t, f, f], [t, t, t], [t, t, t]],
        RowCmd::Pde => vec![[t, t, f], [f, f, f], [f, t, t], [t, t, t]],
        RowCmd::Sle => vec![[t, t, f], [f, f, f], [t, t, t], [t, t, t]],
        RowCmd::Sre { tr } => vec![[t, t, f], [f, f, f], [f, f, t], [t, tr, t]],
        RowCmd::Srse => vec![[t, t, f], [f, f, f], [t, f, t], [t, t, t]],
        RowCmd::PdxSrx => vec![[t, t, f], [f, f, f], [t, t, f], [t, t, f]],
        RowCmd::Cate => vec![[t, t, f], [f, f, t], [t, f, f], [t, t, t]],
    }
}

/// Column-bus cycles `[CA3, CA4]` (CAPAR positions left true): 4 or 8 cycles.
pub fn encode_col(c: &ColCmd) -> Vec<[bool; 2]> {
    let b = |v: u32, i: u32| (v >> i) & 1 != 0;
    let t = true;
    let f = false;
    match *c {
        ColCmd::Cnop { .. } => vec![[t, t]; 4],
        ColCmd::Ird { ira } => {
            let o = ira as u32;
            vec![[t, t], [f, f], [t, t], [t, t], [b(o, 5), b(o, 6)], [b(o, 3), b(o, 4)], [b(o, 1), b(o, 2)], [b(o, 0), t]]
        }
        ColCmd::Rdtr => vec![[t, t], [f, t], [t, t], [f, t], [t, t], [t, t], [t, t], [t, t]],
        ColCmd::Rdwtec => vec![[t, t], [f, t], [t, t], [t, t], [t, t], [t, t], [t, t], [t, t]],
        ColCmd::Wrtr => vec![[t, t], [t, f], [t, t], [t, t], [t, t], [t, t], [t, t], [t, t]],
        ColCmd::Rckstrt => vec![[t, t], [t, f], [f, t], [f, t], [t, t], [t, t], [t, t], [t, t]],
        ColCmd::Rckstop => vec![[t, t], [t, f], [t, t], [f, t], [t, t], [t, t], [t, t], [t, t]],
        ColCmd::Rd { bank, col, ap } | ColCmd::Wr { bank, col, ap } => {
            let wr = matches!(c, ColCmd::Wr { .. });
            let (ba, cl) = (bank as u32, col as u32);
            vec![
                [wr, !wr],
                [b(ba, 2), b(ba, 3)],
                [b(ba, 0), b(ba, 1)],
                [!ap, t],
                [b(cl, 5), b(cl, 6)],
                [b(cl, 3), b(cl, 4)],
                [b(cl, 1), b(cl, 2)],
                [b(cl, 0), t],
            ]
        }
    }
}

/// Frames of a (row, column) command pair starting at a CK4 boundary: 1 frame when both are 4 cycles, 2 when either is 8.
/// A shorter bus is padded with NOPs (RNOP2 / CNOP2). `cabi_en` / `par_en` per MR0 / MR15.
pub fn compose_pair(row: &RowCmd, col: &ColCmd, cabi_en: bool, par_en: bool) -> Vec<Frame> {
    let r = encode_row(row);
    let c = encode_col(col);
    let n = r.len().max(c.len()) / 4;
    let rnop = encode_row(&RowCmd::Nop);
    let cnop = encode_col(&ColCmd::Cnop { two: true });
    let mut out = Vec::new();
    for fr in 0..n {
        let mut l = [[false; 5]; 4];
        for cy in 0..4 {
            let rr = r.get(4 * fr + cy).copied().unwrap_or(rnop[cy]);
            let cc = c.get(4 * fr + cy).copied().unwrap_or(cnop[cy]);
            l[cy] = [rr[0], rr[1], rr[2], cc[0], cc[1]];
        }
        out.push(compose(&l, cabi_en, par_en));
    }
    out
}
