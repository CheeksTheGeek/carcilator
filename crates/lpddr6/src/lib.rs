// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-6 LPDDR6 SDRAM device model at the pins (docs/design/lpddr6.md). `Device::eval(t_ps, &PinsIn) -> PinsOut` is the whole
//! interface: it sees every CK / WCK edge with its time, samples command / address at CK crossings and data at WCK crossings, checks
//! every named rule of [`rules`] and produces the read data, RDQS and ALERT.

#![allow(clippy::too_many_arguments, clippy::collapsible_if, clippy::needless_range_loop)]

pub mod command;
pub mod config;
pub mod device;
pub mod exec;
#[rustfmt::skip]
pub mod generated;
pub mod link_ecc;
#[rustfmt::skip]
pub mod link_ecc_table;
pub mod memory;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod mr;
pub mod packet;
pub mod pins;
pub mod rules;
pub mod train;

pub use command::{Cmd, Frame};
pub use config::{CheckMode, Config, ConfigError, Latency, Options, Uninit, Variant};
pub use device::Device;
pub use pins::{Bits, PinsIn, PinsOut, ScIn, ScOut};
pub use rules::{Owner, Rule, Violation};
