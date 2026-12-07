// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PIPE 7.1 USB mode for the USB 3.x model stack (docs: `docs/ref/usb3/README.md` section 5, rules `docs/ref/usb3/pipe_rules.md`): a Gen 1 PHY model whose line side is
//! the `usb3` line abstraction (idle / LFPS / 10-bit code groups), and a PIPE protocol checker. Users with their own MAC / device controller RTL attach at PIPE; the
//! `usb3` host model sits behind the PHY (see `crates/usb3-pipe-carc`).
#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::field_reassign_with_default,
    clippy::manual_range_contains,
    clippy::type_complexity
)]

pub mod checker;
pub mod phy;
pub mod pipe;
pub mod rules;

pub use rules::PipeRule;
