// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-5C LPDDR5 / LPDDR5X SDRAM device model at the pins (docs/design/lpddr5.md).
#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::identity_op
)]

pub mod burst;
pub mod command;
pub mod device;
pub mod ecc;
pub mod encode;
#[rustfmt::skip]
pub mod ecc_tables;
#[rustfmt::skip]
pub mod exec;
#[rustfmt::skip]
pub mod generated;
pub mod modereg;
pub mod memory;
pub mod mr;
pub mod odt;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod power;
pub mod rules;
pub mod timing;
pub mod train;

pub use device::{BankState, Device, Pm};
pub use pins::{Bits, OdtState, PinsIn, PinsOut};
pub use rules::{Rule, Violation};
pub use timing::{CheckMode, Config, Kind, Options, Org, Uninit, Width};
