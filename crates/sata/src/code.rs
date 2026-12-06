// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The character layer of Serial ATA 3.2 (clause 9.2 - 9.5): 8b/10b encoding and decoding with running disparity (Tables 87, 88),
//! the primitives (Table 92), the data scrambler (9.5.1, A.2) and the frame CRC (9.5.1, A.1).

use crate::tables::{DATA, K28_3, K28_5, SCR_INIT, SCR_MASKS};

/// A Dword as the Link layer sees it: `v` holds the four bytes (byte 0 is the first one transmitted, in bits 7:0) and bit `i` of `k` says
/// that byte `i` is a control character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Dword {
    pub v: u32,
    pub k: u8,
}

impl Dword {
    /// A data Dword.
    pub const fn data(v: u32) -> Dword {
        Dword { v, k: 0 }
    }
    /// The byte `i` of the Dword.
    pub const fn byte(self, i: usize) -> u8 {
        (self.v >> (8 * i)) as u8
    }
}

/// `Dx.y` as a byte value.
pub const fn d(x: u8, y: u8) -> u8 {
    (y << 5) | x
}
/// K28.3, the first byte of every primitive except ALIGNP (Table 88).
pub const K28_3_BYTE: u8 = 0x7C;
/// K28.5, the first byte of ALIGNP (Table 88).
pub const K28_5_BYTE: u8 = 0xBC;

/// The primitives of Table 91 / 92.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Prim {
    Align,
    Cont,
    Dmat,
    Eof,
    Hold,
    HoldA,
    PmAck,
    PmNak,
    PmReqP,
    PmReqS,
    RErr,
    RIp,
    ROk,
    RRdy,
    Sof,
    Sync,
    Wtrm,
    XRdy,
}

impl Prim {
    pub const ALL: [Prim; 18] = [
        Prim::Align,
        Prim::Cont,
        Prim::Dmat,
        Prim::Eof,
        Prim::Hold,
        Prim::HoldA,
        Prim::PmAck,
        Prim::PmNak,
        Prim::PmReqP,
        Prim::PmReqS,
        Prim::RErr,
        Prim::RIp,
        Prim::ROk,
        Prim::RRdy,
        Prim::Sof,
        Prim::Sync,
        Prim::Wtrm,
        Prim::XRdy,
    ];

    /// The mnemonic of Table 91.
    pub fn name(self) -> &'static str {
        match self {
            Prim::Align => "ALIGNP",
            Prim::Cont => "CONTP",
            Prim::Dmat => "DMATP",
            Prim::Eof => "EOFP",
            Prim::Hold => "HOLDP",
            Prim::HoldA => "HOLDAP",
            Prim::PmAck => "PMACKP",
            Prim::PmNak => "PMNAKP",
            Prim::PmReqP => "PMREQ_PP",
            Prim::PmReqS => "PMREQ_SP",
            Prim::RErr => "R_ERRP",
            Prim::RIp => "R_IPP",
            Prim::ROk => "R_OKP",
            Prim::RRdy => "R_RDYP",
            Prim::Sof => "SOFP",
            Prim::Sync => "SYNCP",
            Prim::Wtrm => "WTRMP",
            Prim::XRdy => "X_RDYP",
        }
    }

    /// Table 92: the characters (byte 3, byte 2, byte 1) that follow the leading control character.
    fn tail(self) -> [u8; 3] {
        match self {
            Prim::Align => [d(27, 3), d(10, 2), d(10, 2)],
            Prim::Cont => [d(25, 4), d(25, 4), d(10, 5)],
            Prim::Dmat => [d(22, 1), d(22, 1), d(21, 5)],
            Prim::Eof => [d(21, 6), d(21, 6), d(21, 5)],
            Prim::Hold => [d(21, 6), d(21, 6), d(10, 5)],
            Prim::HoldA => [d(21, 4), d(21, 4), d(10, 5)],
            Prim::PmAck => [d(21, 4), d(21, 4), d(21, 4)],
            Prim::PmNak => [d(21, 7), d(21, 7), d(21, 4)],
            Prim::PmReqP => [d(23, 0), d(23, 0), d(21, 5)],
            Prim::PmReqS => [d(21, 3), d(21, 3), d(21, 4)],
            Prim::RErr => [d(22, 2), d(22, 2), d(21, 5)],
            Prim::RIp => [d(21, 2), d(21, 2), d(21, 5)],
            Prim::ROk => [d(21, 1), d(21, 1), d(21, 5)],
            Prim::RRdy => [d(10, 2), d(10, 2), d(21, 4)],
            Prim::Sof => [d(23, 1), d(23, 1), d(21, 5)],
            Prim::Sync => [d(21, 5), d(21, 5), d(21, 4)],
            Prim::Wtrm => [d(24, 2), d(24, 2), d(21, 5)],
            Prim::XRdy => [d(23, 2), d(23, 2), d(21, 5)],
        }
    }

    /// The Dword of the primitive (Table 92; Byte 3 in bits 31:24, Byte 0 in bits 7:0).
    pub fn dword(self) -> Dword {
        let t = self.tail();
        let b0 = if self == Prim::Align { K28_5_BYTE } else { K28_3_BYTE };
        Dword { v: u32::from(b0) | u32::from(t[2]) << 8 | u32::from(t[1]) << 16 | u32::from(t[0]) << 24, k: 1 }
    }

    /// Whether CONTP may follow this primitive (9.4.7.1 a - k).
    pub fn contable(self) -> bool {
        matches!(self, Prim::Hold | Prim::HoldA | Prim::PmReqP | Prim::PmReqS | Prim::RErr | Prim::RIp | Prim::ROk | Prim::RRdy | Prim::Sync | Prim::Wtrm | Prim::XRdy)
    }
}

/// What the Link layer makes of a received Dword (9.6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rx {
    /// A primitive of Table 92.
    Prim(Prim),
    /// `DatDword`: a correctly formed Dword without a leading K28.3 / K28.5.
    Data(u32),
    /// A Dword led by K28.3 / K28.5 that is not a primitive of Table 92, or with a control character in another byte (`DecErr` C, D).
    Bad,
}

/// Classify a decoded Dword.
pub fn classify(w: Dword) -> Rx {
    if w.k == 0 {
        return Rx::Data(w.v);
    }
    if w.k == 1 {
        for p in Prim::ALL {
            if p.dword() == w {
                return Rx::Prim(p);
            }
        }
    }
    Rx::Bad
}

/// The ones in a 10-bit code decide the running disparity after it.
fn rd_after(code: u16, rd: bool) -> bool {
    match code.count_ones() {
        5 => rd,
        n => n > 5,
    }
}

/// 8b/10b encoder with running disparity (9.2.3.3). `rd` true is positive.
#[derive(Clone, Copy, Debug)]
pub struct Enc {
    pub rd: bool,
}

impl Default for Enc {
    fn default() -> Self {
        Enc { rd: false }
    }
}

impl Enc {
    /// Encode one character; the table of the current running disparity is used and the disparity advances.
    pub fn char(&mut self, byte: u8, k: bool) -> u16 {
        let i = usize::from(self.rd);
        let code = if k {
            match byte {
                K28_3_BYTE => K28_3[i],
                K28_5_BYTE => K28_5[i],
                _ => panic!("sata: control character {byte:02X}h is not valid in Serial ATA (Table 88)"),
            }
        } else {
            DATA[usize::from(byte)][i]
        };
        self.rd = rd_after(code, self.rd);
        code
    }

    /// Encode a Dword (byte 0 first).
    pub fn dword(&mut self, w: Dword) -> [u16; 4] {
        let mut o = [0u16; 4];
        for (i, c) in o.iter_mut().enumerate() {
            *c = self.char(w.byte(i), w.k >> i & 1 == 1);
        }
        o
    }
}

/// Why a received character is not valid (9.6.1 d A, B).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecErr {
    /// The 10 bits are no code of Tables 87 / 88 at all.
    InvalidCode,
    /// The code exists but not for the current running disparity.
    Disparity,
}

/// 8b/10b decoder with running disparity.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dec {
    pub rd: bool,
}

impl Dec {
    /// Decode one character against the current running disparity; the disparity follows the received bits either way.
    pub fn char(&mut self, code: u16) -> Result<(u8, bool), DecErr> {
        let i = usize::from(self.rd);
        let mut r = Err(DecErr::InvalidCode);
        for b in 0..256usize {
            if DATA[b][i] == code {
                r = Ok((b as u8, false));
                break;
            }
            if DATA[b][1 - i] == code {
                r = Err(DecErr::Disparity);
            }
        }
        if r.is_err() {
            if K28_3[i] == code {
                r = Ok((K28_3_BYTE, true));
            } else if K28_5[i] == code {
                r = Ok((K28_5_BYTE, true));
            } else if K28_3[1 - i] == code || K28_5[1 - i] == code {
                r = Err(DecErr::Disparity);
            }
        }
        self.rd = rd_after(code, self.rd);
        r
    }

    /// Decode four characters into a Dword; the first error is returned together with the Dword of what could be decoded.
    pub fn dword(&mut self, c: [u16; 4]) -> (Dword, Option<DecErr>) {
        let mut w = Dword::default();
        let mut e = None;
        for (i, code) in c.iter().enumerate() {
            match self.char(*code) {
                Ok((b, k)) => {
                    w.v |= u32::from(b) << (8 * i);
                    w.k |= u8::from(k) << i;
                }
                Err(x) => e = e.or(Some(x)),
            }
        }
        (w, e)
    }
}

/// The data scrambler of 9.5.1, in the parallel form of Appendix A.2.3: one call is one Dword.
#[derive(Clone, Copy, Debug)]
pub struct Scrambler {
    ctx: u16,
}

impl Default for Scrambler {
    fn default() -> Self {
        Scrambler { ctx: SCR_INIT }
    }
}

impl Scrambler {
    /// Back to the seed (before SOFP is transmitted; after COMRESET / COMINIT for the CONTP scrambler).
    pub fn reset(&mut self) {
        self.ctx = SCR_INIT;
    }
    /// The next Dword of the scrambler sequence.
    pub fn next_dword(&mut self) -> u32 {
        let mut o = 0u32;
        for (b, m) in SCR_MASKS.iter().enumerate() {
            o |= u32::from((self.ctx & m).count_ones() & 1) << b;
        }
        self.ctx = (o >> 16) as u16;
        o
    }
}

/// Initial CRC value (9.5.1).
pub const CRC_INIT: u32 = 0x5232_5032;
/// The CRC generator polynomial of 9.5.1 (X^32 + X^26 + ... + 1), without the X^32 term.
pub const CRC_POLY: u32 = 0x04C1_1DB7;

/// One Dword into the CRC (Appendix A.1).
pub fn crc_dword(crc: u32, w: u32) -> u32 {
    let mut c = crc ^ w;
    for _ in 0..32 {
        c = if c >> 31 == 1 { c << 1 ^ CRC_POLY } else { c << 1 };
    }
    c
}

/// The CRC of a FIS (Dwords before scrambling).
pub fn crc_fis(fis: &[u32]) -> u32 {
    fis.iter().fold(CRC_INIT, |c, w| crc_dword(c, *w))
}
