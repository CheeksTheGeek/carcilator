// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The four-state-aware three-level symbol of a PAM3 pin (JESD239F §2.9.1 Table 4, p.12).
//!
//! A pin carries -1, 0, +1 (PAM3) or L / H (NRZ: -1 / +1) or is unknown (X, which also stands for undriven / high-Z when read from a
//! net). Two-bit simulation encoding (defined here, the specification's internal binary representation of Table 4): 00 = -1,
//! 01 = 0, 11 = +1; the specification's invalid code 10 is the encoding of X.

/// One symbol on a pin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    /// -1 (PAM3) / L (NRZ), 50 % VDDQ nominal.
    M1,
    /// 0 (PAM3 only), 75 % VDDQ nominal.
    Z0,
    /// +1 (PAM3) / H (NRZ), 100 % VDDQ nominal.
    P1,
    /// Unknown or undriven.
    #[default]
    X,
}

impl Level {
    /// Table 4 binary [MSB:LSB]: 00 / 01 / 11; None for X.
    pub fn code2(self) -> Option<u8> {
        match self {
            Level::M1 => Some(0b00),
            Level::Z0 => Some(0b01),
            Level::P1 => Some(0b11),
            Level::X => None,
        }
    }
    /// From a two-bit code; 10 (the invalid code) is X.
    pub fn from_code2(c: u8) -> Level {
        match c & 3 {
            0b00 => Level::M1,
            0b01 => Level::Z0,
            0b11 => Level::P1,
            _ => Level::X,
        }
    }
    /// From the two planes of a four-state two-bit value (any unknown bit makes the symbol X).
    pub fn from_planes(val: u8, unk: u8) -> Level {
        if unk & 3 != 0 { Level::X } else { Level::from_code2(val) }
    }
    /// -1 / 0 / +1.
    pub fn trit(self) -> Option<i8> {
        match self {
            Level::M1 => Some(-1),
            Level::Z0 => Some(0),
            Level::P1 => Some(1),
            Level::X => None,
        }
    }
    pub fn from_trit(t: i8) -> Level {
        match t {
            -1 => Level::M1,
            0 => Level::Z0,
            1 => Level::P1,
            _ => Level::X,
        }
    }
    /// NRZ view: H = +1, L = -1; 0 and X are not NRZ levels.
    pub fn from_bit(b: bool) -> Level {
        if b { Level::P1 } else { Level::M1 }
    }
    pub fn bit(self) -> Option<bool> {
        match self {
            Level::P1 => Some(true),
            Level::M1 => Some(false),
            _ => None,
        }
    }
    pub fn is_known(self) -> bool {
        self != Level::X
    }
}
