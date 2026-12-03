// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-4C DDR4 SDRAM device model at the pins (docs/design/ddr4.md). See README.md for the public API, the
//! `eval` contract, the rule registry and the extension points.

pub mod burst;
pub mod command;
pub mod config;
pub mod datapath;
pub mod device;
pub mod eye;
pub mod feature;
pub mod features;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod speedbin;
pub mod stack;
#[rustfmt::skip]
pub mod stack_gen;
pub mod timing;

pub use command::{BurstSel, CaFrame, Command};
pub use config::{
    CheckMode, Config, ConfigError, Density, Geometry, Grade, Options, ReadDbiCl, Uninit, Width,
    Wpre2Cwl,
};
pub use device::{BankState, Device, RankState};
pub use eye::EyeCfg;
pub use memory::Addr;
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::{Latency, Time, Timings, Value};
