// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (3.11.5.8 s5.2 Table 5) and the two-cycle address multiplexing (s5.1 Table 3).

/// A decoded command (CKE# handling for power-down / self refresh is in the device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Act,
    Rd,
    Wr,
    Pre,
    Aref,
    Mrs,
    /// DATA TERMINATOR DISABLE (CS# high, RAS# high, CAS# low, WE# high).
    Dtd,
    /// CS# low, RAS# high, CAS# high, WE# low: not in Table 5.
    Reserved,
}

impl Cmd {
    pub fn is_nop(self) -> bool {
        matches!(self, Cmd::Des | Cmd::Nop)
    }
    /// Commands that take two address cycles (ACT, RD, WR, PRE, MRS, AREF; s5.1). DTD is a single-cycle command.
    pub fn two_cycle(self) -> bool {
        matches!(
            self,
            Cmd::Act | Cmd::Rd | Cmd::Wr | Cmd::Pre | Cmd::Mrs | Cmd::Aref
        )
    }
    pub fn name(self) -> &'static str {
        match self {
            Cmd::Des => "DES",
            Cmd::Nop => "NOP",
            Cmd::Act => "ACT",
            Cmd::Rd => "RD",
            Cmd::Wr => "WR",
            Cmd::Pre => "PRE",
            Cmd::Aref => "AREF",
            Cmd::Mrs => "MRS",
            Cmd::Dtd => "DTD",
            Cmd::Reserved => "RESERVED",
        }
    }
    /// (CS#, RAS#, CAS#, WE#) levels, true = high.
    pub fn pins(self) -> (bool, bool, bool, bool) {
        match self {
            Cmd::Des => (true, true, true, true),
            Cmd::Nop => (false, true, true, true),
            Cmd::Act => (false, false, true, true),
            Cmd::Rd => (false, true, false, true),
            Cmd::Wr => (false, true, false, false),
            Cmd::Pre => (false, false, true, false),
            Cmd::Aref => (false, false, false, true),
            Cmd::Mrs => (false, false, false, false),
            Cmd::Dtd => (true, true, false, true),
            Cmd::Reserved => (false, true, true, false),
        }
    }
}

/// Table 5 decode of (CS#, RAS#, CAS#, WE#), true = high.
pub fn decode(cs: bool, ras: bool, cas: bool, we: bool) -> Cmd {
    if cs {
        return if ras && !cas && we {
            Cmd::Dtd
        } else {
            Cmd::Des
        };
    }
    match (ras, cas, we) {
        (true, true, true) => Cmd::Nop,
        (false, true, true) => Cmd::Act,
        (true, false, true) => Cmd::Rd,
        (true, false, false) => Cmd::Wr,
        (false, true, false) => Cmd::Pre,
        (false, false, true) => Cmd::Aref,
        (false, false, false) => Cmd::Mrs,
        (true, true, false) => Cmd::Reserved,
    }
}

/// First-cycle logical address fields as carried by the eight address pins (Table 3: BA2 BA1 BA0 A12 A11 A10 A9 A8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cycle1 {
    pub ba: u8,
    pub a8: bool,
    pub a9: bool,
    pub a10: bool,
    pub a11: bool,
    pub a12: bool,
}

/// Pin index (bit of `PinsIn::a`) of each first-cycle signal: A10 = pin 0, BA0 = 1, A12 = 2, A11 = 3, A8 = 4, BA1 = 5, BA2 = 6, A9 = 7.
pub fn cycle1_from_pins(p: u8) -> Cycle1 {
    let b = |i: u32| (p >> i) & 1 == 1;
    Cycle1 {
        ba: (b(1) as u8) | (b(5) as u8) << 1 | (b(6) as u8) << 2,
        a10: b(0),
        a12: b(2),
        a11: b(3),
        a8: b(4),
        a9: b(7),
    }
}

pub fn cycle1_to_pins(c: Cycle1) -> u8 {
    (c.a10 as u8)
        | (c.ba & 1) << 1
        | (c.a12 as u8) << 2
        | (c.a11 as u8) << 3
        | (c.a8 as u8) << 4
        | ((c.ba >> 1) & 1) << 5
        | ((c.ba >> 2) & 1) << 6
        | (c.a9 as u8) << 7
}

/// A command with its address, split into the two cycles (what a controller drives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaFrame {
    pub cmd: Cmd,
    /// BA2:BA0.
    pub ba: u8,
    /// A12:A0 as one value (row, column with A8 = auto precharge, or the MRS op-code).
    pub a: u16,
}

impl CaFrame {
    pub fn new(cmd: Cmd, ba: u8, a: u16) -> CaFrame {
        CaFrame { cmd, ba, a }
    }
    /// The eight address pins of cycle 1: BA2..BA0, A12..A8.
    pub fn pins1(&self) -> u8 {
        cycle1_to_pins(Cycle1 {
            ba: self.ba,
            a8: self.a >> 8 & 1 == 1,
            a9: self.a >> 9 & 1 == 1,
            a10: self.a >> 10 & 1 == 1,
            a11: self.a >> 11 & 1 == 1,
            a12: self.a >> 12 & 1 == 1,
        })
    }
    /// The eight address pins of cycle 2: A7..A0 (pin k = A<k>).
    pub fn pins2(&self) -> u8 {
        (self.a & 0xff) as u8
    }
}

/// Column word address from the A pins: A0-A7 and A9 (bit 8), A10 (bit 9).
pub fn column(c1: Cycle1, a7_0: u8) -> u32 {
    a7_0 as u32 | (c1.a9 as u32) << 8 | (c1.a10 as u32) << 9
}

/// Row address from the A pins: A0-A7, A8 (bit 8), A9, A10, A11, A12.
pub fn row(c1: Cycle1, a7_0: u8) -> u32 {
    a7_0 as u32
        | (c1.a8 as u32) << 8
        | (c1.a9 as u32) << 9
        | (c1.a10 as u32) << 10
        | (c1.a11 as u32) << 11
        | (c1.a12 as u32) << 12
}

/// The full A12:A0 op-code (MRS) from the two cycles.
pub fn opcode(c1: Cycle1, a7_0: u8) -> u16 {
    row(c1, a7_0) as u16
}
