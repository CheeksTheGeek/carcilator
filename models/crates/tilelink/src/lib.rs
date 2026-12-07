// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TileLink 1.8.0 (SiFive, August 2019; `docs/ref/tilelink/`): TL-UL, TL-UH and TL-C on the five channels A-E.
//!
//! * [`types`]: link configuration, the beat and the per-channel drive bundles, opcode / parameter encodings.
//! * [`check`]: the link protocol checker, one named [`check::Rule`] per normative rule (`docs/ref/tilelink/rules.md`).
//! * [`master`], [`slave`]: an uncached Master (Get, Put, atomics, hints, bursts, many outstanding sources, shadow-memory scoreboard)
//!   and a Slave (memory, atomics, out-of-order responses, backpressure, denied / corrupt windows).
//! * [`cache`], [`hub`], [`sys`]: a caching client (Acquire / Probe / Release over A-E), a coherent hub (directory, memory) and a
//!   coherent system with a golden data / single-writer scoreboard, in the style of `amba::ace_sys` / `amba::chi_sys`.
//! * [`access`], [`xbar`], [`net`], [`topo`]: the effect of an uncached access on a byte store, a crossbar agent with source / sink remapping, its monitor
//!   (rules N-1 .. N-6) and the topologies built from them (masters -> crossbar -> slaves; clients and uncached masters -> crossbar -> several hubs).
//! * [`bridge`]: TL-UL to AXI4-Lite and back, TL-UH to AXI4 and back (`amba` models on the AXI side).
//!
//! Cycle contract (as `amba::types`): a model's registered drive for the coming cycle is `model.out`; `model.clock(rst, &other.out)`
//! consumes the other side's drive at the edge and computes the next one; [`check::Checker::sample`] is shown both at the same edge.
//! `reset` is active HIGH (TileLink).

// Byte-lane loops index several equally long per-lane arrays by lane number; iterator forms would obscure them.
#![allow(clippy::needless_range_loop)]

pub mod access;
pub mod bridge;
pub mod cache;
pub mod check;
pub mod harness;
pub mod hub;
pub mod master;
pub mod net;
pub mod slave;
pub mod sys;
pub mod topo;
pub mod types;
pub mod xbar;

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
