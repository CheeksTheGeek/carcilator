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
pub mod expr_props;
pub mod hasher;
pub mod late_util;
pub mod p3util;
pub mod v3_active;
pub mod v3_active_top;
pub mod v3_begin;
pub mod v3_bitblast;
pub mod v3_branch;
pub mod v3_case;
pub mod v3_cast;
pub mod v3_cctors;
pub mod v3_clean;
pub mod v3_clock;
pub mod v3_combine;
pub mod v3_common;
pub mod v3_const;
pub mod v3_const_pool;
pub mod v3_dead;
pub mod v3_decompose;
pub mod v3_delayed;
pub mod v3_depth;
pub mod v3_descope;
pub mod v3_expand;
pub mod v3_funcopt;
pub mod v3_inline;
pub mod v3_inst;
pub mod v3_interface;
pub mod v3_language_words;
pub mod v3_life;
pub mod v3_life_post;
pub mod v3_link_dot_scoped;
pub mod v3_link_level;
pub mod v3_localize;
pub mod v3_merge_cond;
pub mod v3_name;
pub mod v3_premit;
pub mod v3_reloop;
pub mod v3_reorder;
pub mod v3_sampled;
pub mod v3_scope;
pub mod v3_sen_tree;
pub mod v3_shared_tmps;
pub mod v3_simulate;
pub mod v3_slice;
pub mod v3_split;
pub mod v3_subst;
pub mod v3_table;
pub mod v3_unknown;
pub mod v3_variableorder;

/// `VWidthMinUsage` (V3Global.h).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VWidthMinUsage {
    /// Default: widthMin is unreliable during linking.
    #[default]
    LintWidth,
    /// widthMin() == width() everywhere.
    MatchesWidth,
    /// widthMin() must be honoured.
    VerilogWidth,
}

/// The `v3Global` flags that V3Const (and later passes) consult.
#[derive(Clone, Debug, Default)]
pub struct Globals {
    /// `v3Global.assertDTypesResolved()` (set after V3Width commit).
    pub assert_dtypes_resolved: bool,
    /// `v3Global.widthMinUsage()`.
    pub width_min_usage: VWidthMinUsage,
    /// `v3Global.staticsLifted()`.
    pub statics_lifted: bool,
    /// `v3Global.constRemoveXs()`.
    pub const_remove_xs: bool,
    /// `V3Global::s_globalPassNum` (V3Const.cpp:4701 concswap names).
    pub global_pass_num: u32,
}

/// Verilator's global state, threaded explicitly through every pass.
pub struct Ctx {
    /// `v3Global` flags.
    pub globals: Globals,
    /// `v3Global.opt`.
    pub opts: Options,
    /// `V3Error`, `FileLine` table and `V3Stats`.
    pub diag: Diag,
}

impl Ctx {
    /// A context with default options and a buffered `Diag` (for tests).
    pub fn for_test() -> Ctx {
        Ctx {
            globals: Globals::default(),
            opts: Options::default(),
            diag: Diag::new_buffered(),
        }
    }
}
