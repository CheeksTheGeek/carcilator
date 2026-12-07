// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Serial ATA models written from Serial ATA Revision 3.2 (Gold, 7 August 2013) (docs: `docs/ref/sata/README.md`, rule catalogue
//! `docs/ref/sata/rules.md`). Pure Rust, simulator independent. ACS-3, AHCI and the SATA-IO test documents are not on disk: the host is
//! modelled at the transport interface and ATA command semantics are limited to what the SATA text itself defines.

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
    clippy::large_enum_variant
)]

pub mod bench;
pub mod checker;
pub mod code;
pub mod device;
pub mod endpoint;
pub mod faults;
pub mod fis;
pub mod host;
pub mod link;
pub mod oob;
pub mod phy;
pub mod rules;
pub mod sim;
pub mod tables;

pub use periph::{Ps, Violation};
