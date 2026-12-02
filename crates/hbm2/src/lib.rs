// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD235D HBM2 / HBM2E (and JESD235 HBM1) DRAM channel model at the pins (docs/design/hbm2.md). See README.md for the public API, the `eval`
//! contract, the rule registry and the extension points.

pub mod cmd;
pub mod command;
pub mod config;
pub mod data;
pub mod device;
pub mod engine;
#[rustfmt::skip]
pub mod generated;
pub mod loopback;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod bscan;
pub mod pins;
pub mod port1500;
pub mod power;
pub mod remap;
pub mod testregs;
pub mod rules;
pub mod spec;
pub mod timing;

pub use config::{CheckMode, Config, ConfigError, Mode, ORGS, Options, Org, Uninit, Variant};
pub use device::{Channel, Life, Pwr};
pub use memory::Addr;
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
