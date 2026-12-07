// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB host controller models written from the Intel xHCI 2.0, EHCI 1.0, OHCI 1.0a and UHCI 1.1 specifications (docs:
//! `docs/ref/usbhc/README.md`, rule catalogue `docs/ref/usbhc/rules.md`). Pure Rust, simulator independent.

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
    clippy::result_large_err
)]

pub mod ehci;
pub mod legacy;
pub mod mem;
pub mod ohci;
pub mod uhci;
pub mod xhci;

pub use periph::{Ps, Violation};
