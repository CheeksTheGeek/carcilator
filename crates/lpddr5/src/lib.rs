// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-5C LPDDR5 / LPDDR5X SDRAM device model at the pins (docs/design/lpddr5.md).
#![allow(clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments)]

pub mod command;
pub mod ecc;
#[rustfmt::skip]
pub mod ecc_tables;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod timing;
