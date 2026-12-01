// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD270-4A HBM4 channel device model at the pins (docs/design/hbm4.md). See README.md for the public API, the `eval` contract and the rule registry.

pub mod cmd;
pub mod config;
pub mod ctl;
pub mod data;
pub mod device;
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
pub mod remap;
pub mod rules;
pub mod testregs;
pub mod timing;

pub use config::{CheckMode, Config, ConfigError, DeviceId, Options, Stack, Uninit, Variant, Vendor};
pub use device::{Device, Mode};
pub use memory::{Addr, Severity, Word};
pub use mr::ModeRegisters;
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::Timings;
