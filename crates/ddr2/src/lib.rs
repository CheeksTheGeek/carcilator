// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-2F DDR2 SDRAM device model at the pins (docs/design/ddr2.md).

pub mod command;
pub mod config;
pub mod data;
pub mod device;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;

pub use command::Command;
pub use config::{CheckMode, Config, ConfigError, Density, Geometry, Options, Uninit, Width};
pub use device::{BankState, Device, RankState};
pub use memory::Addr;
pub use mr::{ModeRegisters, Ocd};
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::{Latency, Time, Timings};
