// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB 2.0 models written from the specification (docs: `docs/ref/usb2/README.md`, rule catalogue `docs/ref/usb2/rules.md`).
//! Pure Rust, simulator independent.

pub mod rules;
pub mod utmi_rules;

pub use periph::{Ps, Violation};
pub use rules::Rule;
pub use utmi_rules::UtmiRule;
