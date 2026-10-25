// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Ported Verilator V3 passes.
//!
//! Every pass is a module named after its C++ file (`V3Inst.cpp` -> `v3_inst`)
//! and takes `(ast, netlist, ctx)`. [`Ctx`] stands in for Verilator's globals:
//! `v3Global.opt` is [`Ctx::opts`], `V3Error`/`FileLine` reporting and
//! `V3Stats` are [`Ctx::diag`].
#![forbid(unsafe_op_in_unsafe_fn)]

pub use carc_options::options::Options;
pub use carc_util::Diag;

pub mod v3_active_top;
pub mod v3_bitblast;
pub mod v3_clock;
pub mod v3_const;
pub mod v3_const_pool;
pub mod v3_decompose;
pub mod v3_delayed;
pub mod v3_localize;
pub mod v3_sampled;
pub mod v3_sen_tree;
pub mod v3_shared_tmps;
pub mod v3_simulate;
pub mod v3_table;

/// Verilator's global state, threaded explicitly through every pass.
pub struct Ctx {
    /// `v3Global.opt`.
    pub opts: Options,
    /// `V3Error`, `FileLine` table and `V3Stats`.
    pub diag: Diag,
}

impl Ctx {
    /// A context with default options and a buffered `Diag` (for tests).
    pub fn for_test() -> Ctx {
        Ctx {
            opts: Options::default(),
            diag: Diag::new_buffered(),
        }
    }
}
