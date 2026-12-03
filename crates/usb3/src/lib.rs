// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB 3.x (Enhanced SuperSpeed) models written from the USB 3.2 Specification Revision 1.1 (docs: `docs/ref/usb3/README.md`, rule catalogue
//! `docs/ref/usb3/rules.md`). Pure Rust, simulator independent. Gen 1x1 end to end; Gen 2 codecs and a block-stream checker.

// Style lints the register-transfer shape of this code trips on purpose (explicit state machines, tick arithmetic that mirrors the specification wording).
#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::question_mark,
    clippy::unnecessary_cast,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::manual_is_multiple_of,
    clippy::new_without_default,
    clippy::type_complexity,
    clippy::field_reassign_with_default,
    clippy::identity_op,
    clippy::manual_range_contains,
    clippy::result_unit_err,
    clippy::len_without_is_empty
)]

pub mod code;
pub mod comp;
pub mod hdr;
pub mod lanes;
pub mod lanes2;
pub mod mac;
pub mod neg;
pub mod sym;
pub mod sym2;
pub mod sim;
pub mod rules;

pub use periph::{Ps, Violation};
pub use rules::Rule;
pub mod bench;
pub mod proto;
pub mod checker;
pub mod pm2;
pub mod ptm;
pub mod ssp;
pub mod hub;
pub mod hubchk;
pub mod pol;
pub mod gen2;
pub mod rev;
pub mod ess;
pub mod retimer;
pub mod ssic;
pub mod otg3;
