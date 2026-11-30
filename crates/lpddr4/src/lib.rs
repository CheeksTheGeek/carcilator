// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-4E LPDDR4 / LPDDR4X SDRAM device model at the pins (docs/design/lpddr4.md). One [`Device`] is a die with one or two
#![allow(clippy::too_many_arguments, clippy::collapsible_if, clippy::collapsible_match)]
//! channels; [`Device::eval`] takes the time and every pin and returns the outputs; every protocol or timing violation is reported
//! as a named [`Rule`] with its citation.

pub mod config;
pub mod device;
#[rustfmt::skip]
pub mod generated;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;

mod data;
mod exec;
mod train;

pub use config::{CheckMode, Config, ConfigError, Options, Uninit, Variant};
pub use device::Device;
pub use mr::ModeRegisters;
pub use pins::{Bits, ChanIn, ChanOut, PinsIn, PinsOut};
pub use rules::{Rule, Violation};
pub use spec::Timings;
