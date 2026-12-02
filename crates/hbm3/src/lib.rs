// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD238B.01 HBM3 DRAM channel model at the pins (docs/design/hbm3.md).

pub mod cmd;
pub mod command;
pub mod config;
pub mod datapath;
pub mod device;
pub mod ecc;
pub mod data;
pub mod dcm;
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
pub mod rules;
pub mod testregs;
pub mod timing;

pub use config::{CheckMode, Config, ConfigError, IdOpts, Options, Uninit, Vendor};
pub use device::{Bank, BankState, Channel, Mode};
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
