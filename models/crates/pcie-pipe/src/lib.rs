// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE layer of the PCIe model stack (PLAN.md section 2, D1): a PIPE PHY model whose line side is a pcieVhost node, a PIPE protocol
//! checker (rule catalogue `docs/ref/pipe/rules.md`), and a reference MAC that trains a link over PIPE for self-tests. Users with
//! their own MAC/controller RTL attach at PIPE; this crate is the PHY and the link partner.
//!
//! GPL-3.0-or-later: it links the GPL pcieVhost crates (PLAN.md section 7).
// Style lints the register-transfer shape of this code trips on purpose (signal structs assigned field by field, explicit modulo
// arithmetic on cycle counters that mirrors the specification's "1 in N" wording).
#![allow(
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::field_reassign_with_default,
    clippy::manual_is_multiple_of,
    clippy::should_implement_trait,
    clippy::collapsible_match,
    clippy::manual_contains,
    clippy::collapsible_if,
    clippy::needless_bool_assign,
    clippy::wrong_self_convention
)]

pub mod blockmac;
pub mod enc;
pub mod harness;
pub mod mac;
pub mod mbagent;
pub mod mbhost;
pub mod mbreg;
pub mod mbus;
pub mod phyeq;
pub mod regrules;
pub mod partner;
pub mod phy;
pub mod pipe;
pub mod rules;
