// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Low-speed peripheral protocol models, written from public material (sources and every "defined here" choice:
//! `docs/ref/periph/README.md`, rule catalogue `docs/ref/periph/rules.md`). Pure Rust, simulator independent.
//!
//! * [`i2c`]: controller, target, EEPROM (24Cxx style), bus checker (NXP UM10204 rev 7.0).
//! * [`spi`]: controller, target engine, NOR flash (Winbond W25Q128JV), checker.
//! * [`uart`]: TX, oversampling RX, line checker, 16550 register model (TI TL16C550D).
//! * [`jtag`]: TAP controller, scan driver, timing checker.
//! * [`sd`]: SD memory card (SD bus and SPI mode), host driver, checker, FAT image generator (SanDisk SD Card Product Manual rev. 1.9).
//!
//! # Time contract
//!
//! Every pin-level model is a *time-driven* function `eval(t_ps, pins_in) -> pins_out`. The result depends on the pin values and on
//! `t`, never on how often it is called: a model acts on an input edge when it sees it and on a timer when `t` reaches the deadline
//! it armed (so a coarse caller makes a model late, never early), and a repeated call with the same `(t, pins)` changes nothing.
//! `wake()` is the earliest time at which the model wants to be called without an input change. Open-drain lines (I2C) are
//! modelled as "pull low" outputs resolved by wired-AND.

pub mod i2c;
pub mod jtag;
pub mod rules;
pub mod sd;
pub mod spi;
pub mod uart;

pub use rules::Violation;

/// Simulation time in picoseconds.
pub type Ps = u64;

pub const NS: Ps = 1_000;
pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// Small deterministic generator for randomised tests (xorshift64*).
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }
    pub fn byte(&mut self) -> u8 {
        (self.next_u64() >> 24) as u8
    }
}
