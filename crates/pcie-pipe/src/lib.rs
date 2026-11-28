// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE layer of the PCIe model stack (PLAN.md section 2, D1): a PIPE PHY model whose line side is a pcieVhost node, a PIPE protocol
//! checker (rule catalogue `docs/ref/pipe/rules.md`), and a reference MAC that trains a link over PIPE for self-tests. Users with
//! their own MAC/controller RTL attach at PIPE; this crate is the PHY and the link partner.
//!
//! GPL-3.0-or-later: it links the GPL pcieVhost crates (PLAN.md section 7).
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]

pub mod enc;
pub mod mac;
pub mod mbus;
pub mod partner;
pub mod phy;
pub mod pipe;
