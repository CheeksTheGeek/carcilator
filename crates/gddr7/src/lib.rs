// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD239F GDDR7 SGRAM device model at the pins (docs/design/gddr7.md). Data symbols are PAM3 ([`Level`]: -1 / 0 / +1 / X).

#![allow(clippy::needless_range_loop, clippy::manual_range_contains, clippy::collapsible_if, clippy::too_many_arguments)]

#[rustfmt::skip]
pub mod generated;
pub mod bench;
pub mod ca;
pub mod device;
pub mod gap;
pub mod level;
pub mod lfsr;
pub mod memory;
pub mod mgmt;
pub mod mr;
pub mod mutation;
pub mod pam3;
pub mod profile;
pub mod rck;
pub mod rules;

pub use level::Level;
pub use device::{Chip, Device, Event, PinsIn, PinsOut, St};
pub use profile::{CheckMode, Config, Density, Options, Profile, Timings, Uninit};
pub use rules::{Rule, Violation};
