// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD232A.01 GDDR5X SGRAM device model at the pins (docs/design/gddr5x.md). See README.md for the public API, the `eval`
//! contract, the rule registry and the list of what is and is not modelled.

pub mod command;
pub mod config;
pub mod crc;
pub mod data;
pub mod device;
mod exec;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;

pub use command::{Cmd, Mask, WHalf};
pub use config::{CheckMode, Config, Density, Options, Uninit, Width};
pub use device::{BankState, Device, Phase, Power};
pub use memory::Memory;
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Class, Rule, Violation};
pub use timing::{Lim, Timings};
