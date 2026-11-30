// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209B LPDDR (mobile DDR) SDRAM device model at the pins (docs/design/lpddr1.md). See README.md for the public API, the
//! `eval` contract and the rule registry.

pub mod burst;
pub mod command;
pub mod config;
pub mod device;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod timing;

pub use command::{AddrMasks, CaFrame, Command};
pub use config::{Bin, CheckMode, Config, ConfigError, Density, Geometry, Grade, Options, Uninit, Width};
pub use device::{BankState, Device, LifeState};
pub use memory::Memory;
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Rule, Violation};
pub use timing::Timings;
