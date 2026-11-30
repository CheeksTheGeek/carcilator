// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD memory card model: the SD bus mode (CMD line with CRC7, 1- and 4-bit DAT with CRC16) and the SPI mode, the card state machine,
//! initialisation, the registers, single and multiple block read and write, erase and write protect, a pin-level host driver, a
//! protocol checker and a small FAT image generator for end-to-end tests.
//!
//! Written from the SanDisk Secure Digital Card Product Manual rev. 1.9 (December 2003, "SD-PM": the layer 1.0 / 1.01 card). Everything
//! that manual does not define (high-capacity addressing, CMD8 / R7, CMD6 high speed, CMD23, bus idle levels, output delays chosen
//! inside the specified window, busy durations) is "defined here"; `docs/ref/sd/README.md` lists every such choice.
//!
//! Pins. The card has CLK, CMD and DAT0-3. In SPI mode the same pins are CLK = SCLK, CMD = DI (host to card), DAT0 = DO (card to host)
//! and DAT3 = CS (active low). CMD and DAT have pull-up resistors: a line nobody drives reads 1, and when two sides drive a line it
//! reads the AND of the driven values (the checker reports the contention).

pub mod bench;
pub mod card;
pub mod checker;
pub mod cmds;
pub mod model;
pub mod crc;
pub mod fat;
pub mod fault;
pub mod host;
pub mod mutation;
pub mod regs;
pub mod rule;
pub mod scenario;
pub mod scripts;

pub use bench::Rig;
pub use card::{Card, CardTiming};
pub use checker::{Checker, CheckerCfg};
pub use model::{CardCfg, Core, Mode};
pub use fault::Fault;
pub use host::{Host, HostCfg};
pub use rule::Rule;

/// The bus as every device sees it after the pull-ups and the wired resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bus {
    pub clk: bool,
    pub cmd: bool,
    /// DAT3..DAT0 in bits 3..0.
    pub dat: u8,
}

impl Default for Bus {
    fn default() -> Bus {
        Bus { clk: false, cmd: true, dat: 0xf }
    }
}

/// What one device drives: the value on a line is meaningful where the output enable is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    pub cmd: bool,
    pub cmd_oe: bool,
    pub dat: u8,
    pub dat_oe: u8,
}

/// Resolve two drivers and the pull-ups: an undriven line is 1, a driven line the AND of its drivers.
pub fn resolve(a: &Drive, b: &Drive) -> (bool, u8) {
    let cmd = !(a.cmd_oe && !a.cmd) && !(b.cmd_oe && !b.cmd);
    let low = (a.dat_oe & !a.dat) | (b.dat_oe & !b.dat);
    (cmd, !low & 0xf)
}
