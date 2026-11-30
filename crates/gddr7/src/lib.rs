// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD239F GDDR7 SGRAM device model at the pins (docs/design/gddr7.md). Data symbols are PAM3 ([`Level`]: -1 / 0 / +1 / X).

#[rustfmt::skip]
pub mod generated;
pub mod ca;
pub mod level;
pub mod pam3;

pub use level::Level;
