// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR5/LPDDR5X serial presence detect (JEDEC JESD406-5D, Document Release 1.3), written from the licensed spec text (sources, errata
//! and every "defined here" choice: `docs/ref/spd/README.md`; field table `docs/ref/spd/fields.md`; rule catalogue `docs/ref/spd/rules.md`).
//! Pure Rust, simulator independent.
//!
//! * [`image`]: the typed 1024-byte image ([`Spd`]), lossless `from_bytes` / `to_bytes`, CRC sealing, derived timings and capacity.
//! * [`rules`]: the validity rules ([`rules::Rule`], `check`) and the per-rule negative images.
//! * [`part`]: a part description ([`part::Part`]) to a sealed image, with the spec's MTB / FTB rounding.
//! * [`hub`]: the I2C SPD EEPROM device (block-protected), built on `periph::i2c`.
//!
//! The spec defines contents only, not a bus: see the README for what the device model defines itself.

pub mod crc;
pub mod fieldtab;
pub mod part;
pub mod hub;
pub mod image;
pub mod layout;
pub mod mutation;
pub mod rules;

pub use image::{LenError, Spd};
pub use layout::{IMAGE_LEN, ModuleKind};
pub use rules::{Finding, Rule, check, check_spd, negative};
