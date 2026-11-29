// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UART: asynchronous serial framing (start bit, 5-8 data bits LSB first, optional parity, 1 / 1.5 / 2 stop bits), a transmitter
//! with break and fault injection, an oversampling receiver, a line checker and a 16550 register-level model (TI TL16C550D).
//!
//! Sources: the framing is the asynchronous serial format described for the 16550 family in the TL16C550D datasheet (SLLS597E,
//! `/mnt/ssd/carc-models-specs/periph/TL16C550D.pdf`: 16-bit-like LCR Table 6 word length, Table 7 stop bits, 10.x parity); the PC16550D
//! datasheet itself could not be downloaded, the TL16C550D is the register- and behaviour-compatible TI part. Everything not stated
//! there (receiver tolerance, checker tolerances) is "defined here".

pub mod checker;
pub mod mirror;
pub mod rx;
pub mod tx;
pub mod u16550;

pub use checker::{Checker, CheckerCfg, Rule};
pub use mirror::Mirror16550;
pub use rx::{Rx, RxChar, RxCfg};
pub use tx::{Tx, TxCfg};
pub use u16550::{Pins16550, U16550};

use crate::Ps;

/// Parity of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parity {
    None,
    Odd,
    Even,
    /// The parity bit is always 1.
    Mark,
    /// The parity bit is always 0.
    Space,
}

/// Stop bit length in bit times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    One,
    /// 1.5 stop bits (the 16550 generates it for 5 data bits, TL16C550D Table 7).
    OnePointFive,
    Two,
}

impl Stop {
    /// In 16ths of a bit time.
    pub fn sixteenths(self) -> u64 {
        match self {
            Stop::One => 16,
            Stop::OnePointFive => 24,
            Stop::Two => 32,
        }
    }
}

/// The format of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// 5 to 8.
    pub data_bits: u8,
    pub parity: Parity,
    pub stop: Stop,
}

impl Format {
    pub const N81: Format = Format { data_bits: 8, parity: Parity::None, stop: Stop::One };
    /// The parity bit for `data` (the low `data_bits` bits), or None.
    pub fn parity_bit(&self, data: u8) -> Option<bool> {
        let ones = (data & self.mask()).count_ones() % 2 == 1;
        match self.parity {
            Parity::None => None,
            Parity::Odd => Some(!ones),
            Parity::Even => Some(ones),
            Parity::Mark => Some(true),
            Parity::Space => Some(false),
        }
    }
    pub fn mask(&self) -> u8 {
        if self.data_bits >= 8 { 0xFF } else { (1u8 << self.data_bits) - 1 }
    }
    /// Bits of a frame before the stop bit(s): start + data + parity.
    pub fn bits_before_stop(&self) -> u64 {
        1 + u64::from(self.data_bits) + u64::from(self.parity != Parity::None)
    }
    /// Frame time in 16ths of a bit time (start .. end of the stop bit(s)).
    pub fn frame_sixteenths(&self) -> u64 {
        16 * self.bits_before_stop() + self.stop.sixteenths()
    }
    /// One character time in ps at `bit_ps` per bit.
    pub fn char_ps(&self, bit_ps: Ps) -> Ps {
        self.frame_sixteenths() * bit_ps / 16
    }
}

/// Bit time in ps for a baud rate.
pub fn bit_ps(baud: u64) -> Ps {
    (1_000_000_000_000u64 + baud / 2) / baud
}
