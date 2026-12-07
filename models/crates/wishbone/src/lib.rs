// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Wishbone B4 (OpenCores, 2010): signal bundles, the protocol checker (every rule of `docs/ref/wishbone/rules.md` as a named
//! [`check::Rule`] with its citation), a Master (single, block, read-modify-write and registered-feedback burst cycles, classic or
//! pipelined, with a shadow-memory scoreboard), a Slave (memory with wait states, anticipating acknowledges for registered
//! feedback bursts, pipelined stall and latency, ERR / RTY injection) and bridges to AXI4 (`amba` models).
//!
//! Cycle contract (as `amba::types`): a model's registered drive for the coming cycle is `model.sig`;
//! `model.clock(rst, &other.sig)` consumes the other side's value at the edge and computes its next drive;
//! [`check::Checker::sample`] is shown both at the same edge. `ADR` is a word address (the port granularity of the data bus).

pub mod bridge;
pub mod check;
pub mod harness;
pub mod intercon;
pub mod master;
pub mod slave;
pub mod types;

pub use types::*;

/// Limit hook (crates/busmut, tools/mutate/run.sh): the limit `v` itself, or offset by the active `lit:<key>` mutation. Without the
/// `mutation` feature this is the identity.
#[cfg(feature = "mutation")]
#[inline]
pub(crate) fn lim(key: &str, v: u64) -> u64 {
    busmut::lim(key, v)
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub(crate) fn lim(_key: &str, v: u64) -> u64 {
    v
}
