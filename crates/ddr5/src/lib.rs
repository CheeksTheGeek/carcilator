// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-5 DDR5 SDRAM device model at the pins (docs/design/ddr5.md). See docs/ref/ddr5 for the cited reference data.

pub mod bench;
pub mod command;
pub mod config;
pub mod crc;
pub mod device;
pub mod ecc;
#[rustfmt::skip]
pub mod generated;
pub mod image;
pub mod memory;
pub mod mr;
pub mod odt;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod ppr;
pub mod rules;
pub mod spec;
pub mod timing;

pub use command::{BankAddr, BlSel, First};
pub use config::{CheckMode, Config, ConfigError, Geometry, Width};
pub use device::{BankState, Device, Fault, Options, RankState};
pub use memory::EccEvent;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::{Time, Timings};
