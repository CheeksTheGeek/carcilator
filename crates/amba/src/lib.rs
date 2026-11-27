// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AMBA AXI3 / AXI4 / AXI4-Lite / AXI5 and AXI4-Stream models, written from the Arm specifications
//! (`docs/ref/axi/`, rule catalogue `docs/ref/axi/rules.md`). Pure Rust, simulator independent.
//!
//! * [`addr`]: burst addresses, byte lanes, 4 KB rule, atomic operators.
//! * [`check`]: the protocol checker, one named [`check::Rule`] per normative rule.
//! * [`mgr`]: the Manager model (configurable traffic, scoreboard). [`sub`]: the Subordinate model (memory with latency,
//!   backpressure, reordering, interleaving, error injection, exclusive monitor, atomics).
//! * [`lite`]: AXI4-Lite register-style Manager and Subordinate. [`stream`]: AXI4-Stream source, sink, checker, scoreboard.
//! * [`mem`]: sparse byte memory.
//!
//! Cycle contract: see [`types`].

// Byte-lane loops index several equally long per-lane arrays by lane number (the specification's `Lower_Byte_Lane..Upper_Byte_Lane`);
// iterator forms would obscure them.
#![allow(clippy::needless_range_loop)]

pub mod addr;
pub mod ahb;
pub mod apb;
pub mod bridge;
pub mod check;
pub mod harness;
pub mod lite;
pub mod mem;
pub mod mgr;
pub mod stream;
pub mod sub;
pub mod types;

pub use types::*;
