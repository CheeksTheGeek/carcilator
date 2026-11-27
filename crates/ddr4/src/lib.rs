// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-4C DDR4 SDRAM device model at the pins (docs/design/ddr4.md). See README.md for the public API, the
//! `eval` contract, the rule registry and the extension points.

pub mod config;
#[rustfmt::skip]
pub mod generated;
pub mod mr;
pub mod spec;
pub mod speedbin;
pub mod timing;

pub use config::{CheckMode, Config, ConfigError, Density, Geometry, Grade, Options, Uninit, Width};
pub use mr::ModeRegisters;
pub use timing::{Latency, Time, Timings, Value};
