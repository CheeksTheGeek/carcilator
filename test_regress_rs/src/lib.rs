// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Rust ports of the hand-written C++ testbenches in Verilator's `test_regress/t/*.cpp`.
//!
//! Each port lives in `t/<test>.rs` next to the name of the C++ file it replaces and exposes
//! `pub fn run<M: Dut>(env: &Env) -> i32` (the body of `main`). A port sees the design only
//! through [`Dut`] (`VerilatedModel` + `PortAccess`), so the same source drives the
//! interpreter-backed model and a native generated `V<top>`.
//!
//! The ports keep the checks and the output text of the C++; each file's header records the
//! C++ constructs that have no Rust counterpart here and what was done instead.

mod check;
mod env;
pub mod vpi_main;
pub use carcilator_rt::{ContextRef, PortAccess, TraceFile, VerilatedModel};
pub use carcilator_vpi::sim::{self, CbReason, Format, Value, Vpi, WithVpi};
pub use check::Check;
pub use env::{Dut, Env, GlibcRandom, PortFn};

include!(concat!(env!("OUT_DIR"), "/registry.rs"));
