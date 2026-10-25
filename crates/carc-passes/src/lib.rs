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

pub mod expr_props;
pub mod hasher;
pub mod late_util;
pub mod v3_branch;
pub mod v3_cast;
pub mod v3_cctors;
pub mod v3_clean;
pub mod v3_combine;
pub mod v3_common;
pub mod v3_const;
pub mod v3_depth;
pub mod v3_descope;
pub mod v3_expand;
pub mod v3_funcopt;
pub mod v3_merge_cond;
pub mod v3_premit;
pub mod v3_reloop;
pub mod v3_subst;
pub mod v3_variableorder;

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
