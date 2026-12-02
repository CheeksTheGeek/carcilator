// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB4 Logical Layer models written from the USB4 Specification 2.0 (November 2025) chapter 4 and the USB4 Re-Timer Specification 2.0
//! (docs: `docs/ref/usb4-ll/README.md`, rule catalogue `docs/ref/usb4-ll/rules.md`). Pure Rust, simulator independent.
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
    clippy::len_without_is_empty
)]

pub mod checker;
pub mod comp;
pub mod enc23;
pub mod gen4;
pub mod lane;
pub mod lane_rt;
pub mod port;
pub mod line;
pub mod retimer;
pub mod rs;
pub mod rt_exit;
pub mod rt_exit_chk;
pub mod rt_one;
pub mod rules;
pub use rules::Rule;
pub mod sbp;
pub mod skew;
pub mod t;
pub mod sb;
pub mod scr23;
