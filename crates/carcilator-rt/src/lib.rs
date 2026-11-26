// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Runtime library linked by Carcilator-generated models.
//!
//! This crate is the Rust counterpart of Verilator's `include/` runtime. The skeleton
//! (design.md section 1.8) contains:
//!
//! * `context`: `VerilatedContext` (time, `$finish`/`$stop`/fatal state, random seed,
//!   `$timeformat`, `+verilator+` arguments).
//! * `eval_loop`: the generic scheduler loop (`VerilatedEvalLoop::eval`) over a [`Model`].
//! * `trigger`: `VlTriggerVec`.
//! * `fmt`: `_vl_vsformat` (the `$display` formatter).
//! * `rand`: `VlRNG` and the `VL_RANDOM*` / `VL_RAND_RESET*` helpers.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod assertctl;
pub mod context;
pub mod cov;
pub mod covpts;
pub mod cspec;
pub mod driver_main;
pub mod eval_loop;
pub mod fileio;
pub mod fmt;
pub mod foreign;
pub mod hugetext;
pub mod inline;
pub mod lrm_dump;
pub mod main_support;
pub mod model;
pub mod native;
pub mod ops;
pub mod plusargs;
pub mod probdist;
pub mod rand;
pub mod randomize;
pub mod readmem;
pub mod sat;
pub mod scanf;
pub mod selfprofile;
pub mod solve;
pub mod stream;
pub mod timing;
pub mod trigger;

pub use context::{Context, FatalAction, FileLine, Sink, TimeFormat};
pub use eval_loop::{Model, Region, eval_step};
pub use fmt::{Arg, FmtSpec};
pub use model::{ContextRef, PortAccess, PortDir, PortInfo, TraceFile, VerilatedModel};
pub use rand::{ProcRng, RngScope, VlRng};
pub use trigger::TriggerVec;
