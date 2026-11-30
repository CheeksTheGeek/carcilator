// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD250D GDDR6 SGRAM device model at the pins (docs/design/gddr6.md). See README.md for the public API.

#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::identity_op, clippy::unnecessary_cast, clippy::collapsible_match, clippy::if_same_then_else, clippy::manual_is_multiple_of, clippy::unusual_byte_groupings, clippy::collapsible_if, clippy::type_complexity, clippy::nonminimal_bool, clippy::manual_range_contains, clippy::int_plus_one, clippy::overly_complex_bool_expr, clippy::neg_cmp_op_on_partial_ord, clippy::len_zero, clippy::bool_to_int_with_if, clippy::let_and_return, clippy::single_match, clippy::needless_bool)]
#![allow(dead_code)]

pub mod command;
pub mod config;
pub mod crc;
pub mod device;
pub mod exec;
#[rustfmt::skip]
pub mod gen_tables;
#[rustfmt::skip]
pub mod gen_timing;
pub mod lane;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;
pub mod train;

pub use config::{CheckMode, Config, ConfigError, Density, Options, Uninit};
pub use device::{Bank, Device, Mode};
pub use memory::Addr;
pub use mr::ModeRegisters;
pub use pins::{Bits, ChIn, ChOut, PinsIn, PinsOut};
pub use rules::{Rule, Violation};
pub use timing::Timings;
