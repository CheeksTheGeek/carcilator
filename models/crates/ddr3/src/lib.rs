// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD79-3F DDR3 SDRAM device model at the pins (docs/design/ddr3.md).

pub mod addenda;
#[rustfmt::skip]
pub mod addenda_gen;
pub mod burst;
pub mod command;
pub mod config;
pub mod data;
pub mod datapath;
pub mod device;
pub mod eye;
pub mod features;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod modes;
pub mod mr;
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod speedbin;
pub mod stack;
pub mod timing;

pub use addenda::{AddRule, AddViolation, Standard};
pub use command::{BurstSel, CaFrame, Command};
pub use config::{CheckMode, Config, ConfigError, Density, Geometry, Options, Uninit, Width};
pub use device::{BankState, Device, RankState};
pub use eye::EyeCfg;
pub use memory::Addr;
pub use mr::{ModeRegisters, pasr_retained_banks};
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::{Latency, Time, Timings, Value};
