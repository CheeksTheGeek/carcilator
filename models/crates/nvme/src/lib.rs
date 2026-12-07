// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NVMe models written from NVM Express Base 2.1 (and 2.3), NVM Command Set 1.1 (and 1.2) and NVMe over PCIe Transport 1.3 (docs:
//! `docs/ref/nvme/README.md`, rule catalogue `docs/ref/nvme/rules.md`). Pure Rust, simulator independent.

// Style lints the register-transfer shape of this code trips on purpose (explicit state machines, bit arithmetic that mirrors the
// specification wording, many-field descriptor builders).
#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::manual_is_multiple_of,
    clippy::unnecessary_cast,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::new_without_default,
    clippy::identity_op,
    clippy::manual_range_contains,
    clippy::result_large_err,
    clippy::large_enum_variant
)]

pub mod checker;
pub mod cmd;
pub mod driver;
pub mod mem;
pub mod model;
pub mod regs;
pub mod scenario;
pub mod sim;

pub use periph::{Ps, Violation};
