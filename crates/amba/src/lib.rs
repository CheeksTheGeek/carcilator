// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AMBA AXI3 / AXI4 / AXI4-Lite / AXI5, AXI4-Stream, APB2-APB5 and AHB-Lite / AHB5 models, written from the Arm specifications
//! (`docs/ref/axi/`, `docs/ref/apb/`, `docs/ref/ahb/`, rule catalogues `rules.md` in each). Pure Rust, simulator independent.
//!
//! * [`addr`]: burst addresses, byte lanes, 4 KB rule, atomic operators.
//! * [`check`]: the protocol checker, one named [`check::Rule`] per normative rule.
//! * [`mgr`]: the Manager model (configurable traffic, scoreboard). [`sub`]: the Subordinate model (memory with latency,
//!   backpressure, reordering, interleaving, error injection, exclusive monitor, atomics).
//! * [`lite`]: AXI4-Lite register-style Manager and Subordinate. [`stream`]: AXI4-Stream source, sink, checker, scoreboard.
//! * [`apb`]: APB2-APB5 checker, Requester, Completer. [`ahb`]: AHB-Lite / AHB5 checker, Manager, Subordinate, interconnect.
//!   [`bridge`]: AHB-to-APB, AXI4-Lite-to-APB, AXI4-to-AHB.
//! * [`ace`], [`ace_sys`]: ACE / ACE-Lite / ACE5-Lite checker and coherent system model; [`chi`], [`chi_sys`]: CHI Issue E.b flit checker and coherent system model
//!   (`docs/ref/ace/`, `docs/ref/chi/`).
//! * [`mem`]: sparse byte memory.
//!
//! Cycle contract: see [`types`].

// Byte-lane loops index several equally long per-lane arrays by lane number (the specification's `Lower_Byte_Lane..Upper_Byte_Lane`);
// iterator forms would obscure them.
#![allow(clippy::needless_range_loop)]

pub mod ace;
pub mod ace_pin;
pub mod ace_sys;
pub mod addr;
pub mod ahb;
pub mod apb;
pub mod bridge;
pub mod chi;
pub mod chi_fabric;
pub mod chi_link;
pub mod chi_nodes;
pub mod chi_pin;
pub mod chi_sys;
pub mod check;
pub mod harness;
pub mod lite;
pub mod mem;
pub mod mgr;
pub mod stream;
pub mod sub;
pub mod trace;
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
