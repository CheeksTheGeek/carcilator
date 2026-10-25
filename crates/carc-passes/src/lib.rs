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

pub mod astutil;
pub mod p3util;
pub mod v3_active;
pub mod v3_begin;
pub mod v3_case;
pub mod v3_const;
pub mod v3_const_pool;
pub mod v3_dead;
pub mod v3_inline;
pub mod v3_inst;
pub mod v3_interface;
pub mod v3_language_words;
pub mod v3_life;
pub mod v3_life_post;
pub mod v3_link_dot_scoped;
pub mod v3_link_level;
pub mod v3_name;
pub mod v3_reorder;
pub mod v3_scope;
pub mod v3_shared_tmps;
pub mod v3_slice;
pub mod v3_split;
pub mod v3_unknown;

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
