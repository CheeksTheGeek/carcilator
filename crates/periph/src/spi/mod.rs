// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPI controller, target engine, NOR flash target and checker.
//!
//! SPI has no formal standard. Everything the models and the checker assume that a datasheet does not state is "defined here"
//! (docs/ref/periph/README.md): the four clock modes (the Motorola SPI block guide convention: CPOL = the idle level of SCLK,
//! CPHA = 0 samples on the leading edge and shifts on the trailing edge, CPHA = 1 shifts on the leading and samples on the
//! trailing edge), MSB- or LSB-first bit order, lane mapping for dual and quad transfers, what an undriven lane reads as, and the
//! chip-select behaviour. The flash (`flash`) follows the Winbond W25Q128JV datasheet revision F (2018-03-27), cited by section.

pub mod bench;
pub mod checker;
pub mod controller;
pub mod flash;
pub mod target;

pub use bench::Rig;
pub use checker::{Checker, CheckerCfg, Rule};
pub use controller::{Controller, ControllerCfg, Phase, Xfer, XferResult};
pub use flash::{Flash, FlashTiming};
pub use target::{Slave, SlavePhase, Target, TargetCfg};

/// How many lanes carry data in a phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// One lane: IO0 is MOSI (controller to target), IO1 is MISO (target to controller).
    Single,
    /// Two bidirectional lanes IO0, IO1.
    Dual,
    /// Four bidirectional lanes IO0..IO3.
    Quad,
}

impl Width {
    pub fn lanes(self) -> u32 {
        match self {
            Width::Single => 1,
            Width::Dual => 2,
            Width::Quad => 4,
        }
    }
    /// Lane mask of the lanes the controller drives (`Single`: IO0 only) or the target drives (`Single`: IO1 only).
    pub fn mask(self, target_drives: bool) -> u8 {
        match (self, target_drives) {
            (Width::Single, false) => 0b0001,
            (Width::Single, true) => 0b0010,
            (Width::Dual, _) => 0b0011,
            (Width::Quad, _) => 0b1111,
        }
    }
    /// Clock cycles per byte.
    pub fn clocks_per_byte(self) -> u32 {
        8 / self.lanes()
    }
}

/// SPI clock mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// Idle level of SCLK.
    pub cpol: bool,
    /// false: sample on the leading edge, shift on the trailing edge; true: shift on the leading edge, sample on the trailing.
    pub cpha: bool,
}

impl Mode {
    pub const M0: Mode = Mode { cpol: false, cpha: false };
    pub const M1: Mode = Mode { cpol: false, cpha: true };
    pub const M2: Mode = Mode { cpol: true, cpha: false };
    pub const M3: Mode = Mode { cpol: true, cpha: true };
    pub fn from_index(i: u8) -> Mode {
        Mode { cpol: i & 2 != 0, cpha: i & 1 != 0 }
    }
    /// SCLK level after the sampling edge's transition (true: the sample edge is a rising edge). Modes 0 and 3 sample on the
    /// rising edge, modes 1 and 2 on the falling edge.
    pub fn sample_on_rising(self) -> bool {
        self.cpol == self.cpha
    }
}

/// Resolved pins as seen by every device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pins {
    pub sclk: bool,
    pub cs_n: bool,
    /// IO3..IO0 in bits 3..0.
    pub io: u8,
}

impl Default for Pins {
    fn default() -> Pins {
        Pins { sclk: false, cs_n: true, io: 0 }
    }
}

/// The lanes a device drives: `val` where `oe` is set (the other lanes are undriven).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lanes {
    pub val: u8,
    pub oe: u8,
}

/// Resolve two drivers onto the lanes. An undriven lane reads 0 (defined here); a lane both drive reads the OR (and the checker
/// reports the contention).
pub fn resolve(a: Lanes, b: Lanes) -> u8 {
    ((a.val & a.oe) | (b.val & b.oe)) & 0xf
}

/// Split a byte into the lane value of clock `c` of a `w`-wide transfer (MSB first unless `lsb`).
pub fn chunk(byte: u8, w: Width, c: u32, lsb: bool) -> u8 {
    let n = w.lanes();
    let mask = (1u32 << n) - 1;
    let sh = if lsb { c * n } else { 8 - (c + 1) * n };
    ((byte as u32 >> sh) & mask) as u8
}

/// Place the lane value of clock `c` back into a byte under construction.
pub fn unchunk(acc: u8, v: u8, w: Width, c: u32, lsb: bool) -> u8 {
    let n = w.lanes();
    let mask = (1u32 << n) - 1;
    let sh = if lsb { c * n } else { 8 - (c + 1) * n };
    (acc & !((mask << sh) as u8)) | (((v as u32 & mask) << sh) as u8)
}
