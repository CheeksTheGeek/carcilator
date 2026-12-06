// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ONFI NAND flash target at the pins, written from ONFI 5.2 (older revisions for the per-rule version history, `docs/ref/onfi/`).
//!
//! * [`device::Device`]: the target (SDR, NV-DDR, NV-DDR2, NV-DDR3 data interfaces; the command set of Table 6-1 that is in scope).
//! * [`checker::Checker`]: the picosecond-exact timing / protocol checker, every rule cited (`docs/ref/onfi/rules.md`).
//! * [`host::Host`]: a pin-level host that can offset any single timing gap, used by the tests and the Rust E2E stimulus.
//!
//! Scope and every "defined here" decision: `crates/onfi/README.md`. NV-LPDDR4 is not modelled.

#![allow(clippy::collapsible_if, clippy::collapsible_match, clippy::type_complexity, clippy::unnecessary_to_owned, clippy::identity_op, clippy::if_same_then_else, clippy::double_comparisons, clippy::manual_is_multiple_of)]

pub mod cfg;
pub mod checker_ddr;
pub mod checker_nvddr;
pub mod ddr;
pub mod nand;
pub mod nvddr;
pub mod checker;
pub mod device;
pub mod generated;
pub mod host;
pub mod host_ddr;
pub mod host_nvddr;
pub mod pins;
pub mod rules;
pub mod spec;

pub use rules::Violation;

/// Simulation time in picoseconds.
pub type Ps = u64;
pub const NS: Ps = 1_000;
pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// Small deterministic generator (xorshift64*).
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
