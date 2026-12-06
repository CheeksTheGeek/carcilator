// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JEDEC xSPI (JESD251D, JESD251-1.01) NOR flash target model with SFDP (JESD216H), a controller driver and a cited-rule checker.
//! Pure Rust, simulator independent. Data: `docs/ref/xspi/*.toml` -> `generated.rs` (tools/xspi/gen_tables.py).
//!
//! # Time contract
//! Every pin-level model is a time-driven function `eval(t_ps, pins) -> pins_out`: the result depends on the pin values and `t`, never
//! on how often it is called; a repeated call with the same `(t, pins)` changes nothing. `wake()` is the earliest time at which the
//! model wants to be evaluated without an input change (scheduled output edges, busy timers).

#![allow(clippy::collapsible_if)]

pub mod bench;
pub mod checker;
pub mod controller;
pub mod device;
pub mod fault;
pub mod generated;
pub mod mutation;
pub mod proto;
pub mod rules;
pub mod script;
pub mod sfdp;
pub mod timing;

pub use checker::{Checker, CheckerCfg, Sample};
pub use controller::{Controller, Xfer};
pub use device::{Device, DeviceCfg};
pub use generated::Grade;
pub use proto::{Mode, Profile};
pub use rules::{Rule, Violation};

/// Simulation time in picoseconds.
pub type Ps = u64;
pub const NS: Ps = 1_000;
pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// Pins driven INTO a device: the resolved bus as the device sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub cs_n: bool,
    pub ck: bool,
    /// Resolved IO[7:0] (what the controller drives where it drives, what the device drives where it drives).
    pub io: u8,
    /// Resolved DS.
    pub ds: bool,
}

impl Default for PinsIn {
    fn default() -> Self {
        PinsIn { cs_n: true, ck: false, io: 0, ds: false }
    }
}

/// What a device drives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub io: u8,
    pub io_oe: u8,
    pub ds: bool,
    pub ds_oe: bool,
}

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
