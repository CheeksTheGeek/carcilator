// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD250D GDDR6 SGRAM device model at the pins (docs/design/gddr6.md). See README.md for the public API.


pub mod command;
pub mod config;
pub mod crc;
pub mod device;
pub mod exec;
#[rustfmt::skip]
pub mod gen_tables;
#[rustfmt::skip]
pub mod gen_timing;
pub mod lane;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;
pub mod train;

pub use config::{CheckMode, Config, ConfigError, Density, Options, Uninit};
pub use device::{Bank, Device, Mode};
pub use memory::Addr;
pub use mr::ModeRegisters;
pub use pins::{Bits, ChIn, ChOut, PinsIn, PinsOut};
pub use rules::{Rule, Violation};
pub use timing::Timings;
