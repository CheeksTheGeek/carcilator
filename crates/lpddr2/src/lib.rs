// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-2F LPDDR2 (S2, S4 and LPDDR2-N / NVM) device model at the pins (docs/design/lpddr2.md). See README.md for the public
//! API, the `eval` contract and the rule registry.

pub mod burst;
pub mod command;
pub mod config;
pub mod device;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
pub mod mutation;
pub mod nvm;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;

pub use command::Cmd;
pub use config::{CheckMode, Config, ConfigError, Density, Geometry, Kind, NvmOptions, Options, SpeedGrade, Uninit, Width, ZqConn};
pub use device::Device;
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, ParamUse, Rule, Violation, classify_param};
pub use timing::Timings;
