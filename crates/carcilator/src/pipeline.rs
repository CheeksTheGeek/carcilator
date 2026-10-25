// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The conversion pipeline: `Verilator.cpp` `process()` from `V3WidthCommit` to the emitter.
//!
//! [`Pipeline::process`] calls every stage in the exact order and under the exact option
//! gating of `process()` (Verilator.cpp:150-650), and writes the `<Mdir>/<prefix>_NNN_<stage>.tree`
//! dumps with `V3Global::dumpCheckGlobalTree` semantics: the file counter advances on every
//! call whether or not a file is written, `--dump-tree` is level 3 and each call site has its own
//! minimum level (the `level` argument of [`Pipeline::dump`]).
//!
//! Passes that are not ported yet are functions of this module with the signature of every other
//! pass (`fn(&mut Ast, NodeId, &mut Ctx)`), so that the lane porting one replaces only the body.
//! Until then a stub either skips with a log line (pure optimisation: the result is still
//! correct, only the tree differs from Verilator's) or, when the design contains a construct the
//! pass would have to lower, aborts with `%Error-CARC-UNSUPPORTED: <pass> not ported yet`.
//! `CARCILATOR_PIPELINE_LOG=1` prints the skips on stderr.

use std::path::{Path, PathBuf};

use carc_ast::{Ast, NodeId};
use carc_passes::astutil::exists;
use carc_passes::{Ctx, VWidthMinUsage};

/// A pass entry point (`V3Xxx::xxxAll(AstNetlist*)`).
pub type PassFn = fn(&mut Ast, NodeId, &mut Ctx);

/// The file number `V3Global::dumpCheckGlobalTree` has reached when `V3WidthCommit` dumps
/// (`widthcommit` is the 23rd call of a normal run).
const DUMP_COUNTER_AT_WIDTHCOMMIT: u32 = 22;
/// `Verilator.cpp:758`: the final dump has the fixed number 990.
const FINAL_DUMP_NUMBER: u32 = 990;

// ---------------------------------------------------------------------------------------
// Diagnostics of the stubs

/// Abort the run: the design needs a pass that is not ported yet.
pub fn unsupported(pass: &str, why: &str) -> ! {
    log(&format!("{pass}: design contains {why}"));
    eprintln!("%Error-CARC-UNSUPPORTED: {pass} not ported yet");
    std::process::exit(1);
}

/// Note a pass (or part of one) that is skipped; shown with `CARCILATOR_PIPELINE_LOG=1`.
pub fn skipped(pass: &str, why: &str) {
    log(&format!("{pass}: skipped ({why})"));
}

fn log(msg: &str) {
    if std::env::var_os("CARCILATOR_PIPELINE_LOG").is_some() {
        eprintln!("carcilator: {msg}");
    }
}

/// The class name of the first node under `netlist` whose kind is one of `names`.
fn first_of(ast: &Ast, netlist: NodeId, names: &[&str]) -> Option<&'static str> {
    let mut found = None;
    exists(ast, netlist, &mut |a, n| {
        let k = a.kind(n).name();
        if names.contains(&k) {
            found = Some(k);
            true
        } else {
            false
        }
    });
    found
}

/// Abort via [`unsupported`] when the design holds one of the `names` node classes.
fn require_absent(ast: &Ast, netlist: NodeId, pass: &str, names: &[&str]) {
    if let Some(k) = first_of(ast, netlist, names) {
        unsupported(pass, k);
    }
}

// ---------------------------------------------------------------------------------------
// Not-yet-ported passes (bodies to be replaced by the lane that ports each one)

/// `V3Coverage::coverage` (`--coverage*` other than FSM).
pub fn coverage_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("coverage", "--coverage");
}

/// `V3Covergroup::covergroup` (`v3Global.useCovergroup()`).
pub fn covergroup_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "covergroup", &["Covergroup", "CoverpointRef"]);
}

/// `V3RandSequence::randSequenceNetlist` (`v3Global.useRandSequence()`).
pub fn randsequence_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "randsequence", &["RandSequence"]);
}

/// `V3Randomize::randomizeNetlist` (`v3Global.useRandomizeMethods()`).
pub fn randomize_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(
        ast,
        netlist,
        "randomize",
        &["Constraint", "ConstraintRef", "RandCase", "Rand", "RandRNG"],
    );
}

/// `V3Undriven::undrivenAll`: signal lint warnings only, the tree is unchanged.
pub fn undriven_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    skipped(
        "undriven",
        "lint warnings (UNDRIVEN/UNUSED) are not produced",
    );
}

/// Node classes that the assertion passes (`V3AssertCommon`, `V3AssertNfa`, `V3AssertPre`,
/// `V3Assert`) rewrite.
const ASSERT_NODES: &[&str] = &[
    "Assert",
    "AssertIntrinsic",
    "AssertCtl",
    "Cover",
    "CoverInc",
    "Restrict",
    "Property",
    "PropSpec",
    "Sequence",
    "DefaultDisable",
    "Clocking",
    "DefaultClocking",
    "SExpr",
    "SClocked",
    "Past",
    "Rose",
    "Fell",
    "Stable",
    "Changed",
    "Sampled",
    "Triggered",
    "Implication",
];

/// `V3AssertCommon::collectDefaultDisable`.
pub fn assert_collect_default_disable(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "assert", ASSERT_NODES);
}

/// `V3AssertCommon::lowerSequenceEvents` (dump `assertseqevent`).
pub fn assert_lower_sequence_events(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "assertseqevent", ASSERT_NODES);
}

/// `V3AssertNfa::assertNfaAll` (dump `assertnfa`).
pub fn assert_nfa_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "assertnfa", ASSERT_NODES);
}

/// `V3AssertPre::assertPreAll` (dump `assertpre`).
pub fn assert_pre_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "assertpre", ASSERT_NODES);
}

/// `V3Assert::assertAll` (dump `assert`).
pub fn assert_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "assert", ASSERT_NODES);
}

/// `V3Fork::makeDynamicScopes` (only with `--timing`; dump `fork_dynscope`).
pub fn fork_make_dynamic_scopes(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "fork", &["Fork", "WaitFork", "DisableFork"]);
}

/// `V3Fork::makeTasks` (only with `--timing`; dump `fork_tasks`).
pub fn fork_make_tasks(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "fork", &["Fork", "WaitFork", "DisableFork"]);
}

/// `V3Tristate::tristateAll`.
pub fn tristate_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "tristate", &["BufIf1", "Pull"]);
    let mut tri = false;
    exists(ast, netlist, &mut |a, n| {
        if a.kind(n) == carc_ast::NodeKind::Var && a.var_data(n).tristate {
            tri = true;
        }
        tri
    });
    if tri {
        unsupported("tristate", "tristate/inout Var");
    }
}

/// `V3LiftExpr::liftExprAll`.
pub fn lift_expr_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "lift_expr", &["ExprStmt"]);
}

/// `V3FsmDetect::detect` (`--coverage-fsm`).
pub fn fsm_detect(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("fsm-detect", "--coverage-fsm");
}

/// `V3Class::classAll`.
pub fn class_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(
        ast,
        netlist,
        "class",
        &[
            "Class",
            "ClassPackage",
            "ClassRefDType",
            "ClassExtends",
            "New",
        ],
    );
}

/// `V3Task::taskAll`.
pub fn task_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(
        ast,
        netlist,
        "task",
        &[
            "Task",
            "Func",
            "TaskRef",
            "FuncRef",
            "MethodCall",
            "DpiExport",
        ],
    );
}

/// `V3Unroll::unrollAll`. Loops that stay rolled are emitted as loops, which is correct, so only
/// the constructs that must be lowered abort the run.
pub fn unroll_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "unroll", &["Foreach", "Repeat"]);
    if first_of(ast, netlist, &["Loop"]).is_some() {
        skipped("unroll", "loops are left rolled");
    }
}

/// `V3TraceDecl::traceDeclAll` (`--trace*`).
pub fn trace_decl_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("tracedecl", "--trace");
}

/// `V3Force::forceAndAssignAll` (dumps `force` / `assign-deassign` only when needed).
pub fn force_and_assign_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(
        ast,
        netlist,
        "force",
        &["AssignForce", "Release", "Deassign"],
    );
}

/// `V3DfgOptimizer::optimize` (pure optimisation).
pub fn dfg_optimize(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    skipped("dfg-optimize", "optimisation only");
}

/// `V3Gate::gateAll` (pure optimisation).
pub fn gate_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    skipped("gate", "optimisation only");
}

/// `V3CoverageJoin::coverageJoin`.
pub fn coverage_join(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("coverage_join", "--coverage");
}

/// Node classes `V3Timing::timingAll` converts into coroutines and scheduler calls.
const TIMING_NODES: &[&str] = &[
    "Delay",
    "EventControl",
    "Wait",
    "WaitFork",
    "Fork",
    "CAwait",
];

/// `V3Timing::timingAll` (only with `--timing`).
pub fn timing_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "timing", TIMING_NODES);
}

/// `V3Sched::transformForks` (dump `transform_forks` only when the design uses timing).
pub fn transform_forks(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    require_absent(ast, netlist, "transform_forks", &["Fork"]);
}

/// `V3Trace::traceAll` (`--trace*`).
pub fn trace_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("trace", "--trace");
}

/// `V3DepthBlock::depthBlockAll` (`--comp-limit-blocks`).
pub fn depth_block_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("deepblock", "--comp-limit-blocks");
}

/// `V3InlineCFuncs::inlineAll` (pure optimisation).
pub fn inline_cfuncs_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    skipped("inlinecfuncs", "optimisation only");
}

/// `V3ExecGraph::implement` (`--threads` > 1).
pub fn exec_graph_implement(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    unsupported("execgraph", "--threads > 1");
}

/// `V3CUse::cUseAll`: C++ forward declarations and includes, which the Rust emitter has no use for.
pub fn cuse_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {
    skipped("cuse", "C++ include bookkeeping only");
}

// ---------------------------------------------------------------------------------------
// The driver

/// State of one run of `process()`.
pub struct Pipeline {
    /// The AST.
    pub ast: Ast,
    /// Its `AstNetlist`.
    pub netlist: NodeId,
    /// `v3Global` and the diagnostics.
    pub ctx: Ctx,
    /// `V3Global::m_debugFileNumber`.
    counter: u32,
    /// `opt.hierTopDataDir()`.
    mdir: PathBuf,
    /// `opt.prefix()`.
    prefix: String,
}

impl Pipeline {
    /// A pipeline over a netlist in post-`V3WidthCommit` form.
    pub fn new(ast: Ast, netlist: NodeId, ctx: Ctx, mdir: &Path, prefix: &str) -> Pipeline {
        Pipeline {
            ast,
            netlist,
            ctx,
            counter: DUMP_COUNTER_AT_WIDTHCOMMIT,
            mdir: mdir.to_path_buf(),
            prefix: prefix.to_string(),
        }
    }

    /// `v3Global.debugFilename` without the directory: advances the file counter.
    fn next_debug_name(&mut self, stage: &str, new_number: u32) -> String {
        self.counter += 1;
        if new_number != 0 {
            self.counter = new_number;
        }
        format!("{}_{:03}_{stage}.tree", self.prefix, self.counter)
    }

    /// `V3Global::dumpCheckGlobalTree(stage, newNumber, dumpTreeEitherLevel() >= min_level)`.
    pub fn dump_numbered(&mut self, stage: &str, new_number: u32, min_level: i32) {
        let name = self.next_debug_name(stage, new_number);
        let level = self.ctx.opts.dump_level("tree");
        if level == 0 || level < min_level {
            return;
        }
        let ast = &mut self.ast;
        let mut text;
        if ast.edit_count_global() == ast.edit_count_last() && level < 9 {
            text = format!(
                "Verilator Tree Dump (format 0x3900) from <e{}> to <e{}>\n",
                ast.edit_count_last(),
                ast.edit_count_global()
            );
            text.push_str("\nNo changes since last dump!\n");
        } else {
            text = ast.dump_tree_file(self.netlist, &self.ctx.diag.files);
            ast.edit_count_set_last();
        }
        let path = self.mdir.join(name);
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("%Error: Can't write file: {}: {e}", path.display());
            std::process::exit(1);
        }
    }

    /// `V3Global::dumpCheckGlobalTree(stage, 0, ...)`.
    pub fn dump(&mut self, stage: &str, min_level: i32) {
        self.dump_numbered(stage, 0, min_level);
    }

    /// Run `f` and then dump `stage` at the call site's minimum level.
    fn run(&mut self, f: PassFn, stage: &str, min_level: i32) {
        f(&mut self.ast, self.netlist, &mut self.ctx);
        self.dump(stage, min_level);
    }

    /// The `V3Const` entry points dump `const` (or `const_cpp`) at level 3.
    fn constify(&mut self, f: PassFn) {
        self.run(f, "const", 3);
    }

    fn opt(&self, name: &str) -> bool {
        self.ctx.opts.fopt(name)
    }

    /// Everything of `process()` from `V3WidthCommit` up to the emitter. `ast`/`netlist` hold
    /// the `widthcommit` result on entry.
    pub fn process(&mut self) {
        let o = self.ctx.opts.clone();
        let lint_only = o.lint_only;
        let timing = o.timing == Some(true);
        let const_before_dfg = self.opt("const-before-dfg");
        let coverage_non_fsm = ["line", "branch", "toggle", "expr", "user"]
            .iter()
            .any(|k| o.flag(&format!("coverage-{k}")));

        // Verilator.cpp:221
        self.dump("widthcommit", 6);
        self.ctx.globals.assert_dtypes_resolved = true;
        self.ctx.globals.width_min_usage = VWidthMinUsage::MatchesWidth;

        // Verilator.cpp:239 (serializeOnly is never set)
        self.run(carc_passes::v3_link_level::wrap_top, "wraptop", 6);

        if coverage_non_fsm {
            self.run(coverage_all, "coverage", 3);
        }
        if first_of(&self.ast, self.netlist, &["Covergroup"]).is_some() {
            self.run(covergroup_all, "coveragefunc", 3);
        }
        if first_of(&self.ast, self.netlist, &["RandSequence"]).is_some() {
            self.run(randsequence_all, "randsequence", 3);
        }
        if first_of(&self.ast, self.netlist, &["Constraint", "RandCase", "Rand"]).is_some() {
            self.run(randomize_all, "randomize", 3);
        }

        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all_live);
        }
        undriven_all(&mut self.ast, self.netlist, &mut self.ctx);

        assert_collect_default_disable(&mut self.ast, self.netlist, &mut self.ctx);
        self.run(assert_lower_sequence_events, "assertseqevent", 3);
        self.run(assert_nfa_all, "assertnfa", 3);
        self.run(assert_pre_all, "assertpre", 3);
        self.run(assert_all, "assert", 3);

        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all_lint);
        }

        if timing {
            self.run(fork_make_dynamic_scopes, "fork_dynscope", 3);
            self.run(fork_make_tasks, "fork_tasks", 3);
        }
        self.run(carc_passes::v3_begin::debegin_all, "begin", 3);
        self.ctx.globals.statics_lifted = true;
        self.run(tristate_all, "tristate", 3);

        self.run(lift_expr_all, "lift_expr", 3);
        self.run(carc_passes::v3_unknown::unknown_all, "unknown", 3);
        self.ctx.globals.const_remove_xs = true;

        if o.trace || o.flag("vpi") {
            self.run(carc_passes::v3_interface::interface_all, "interface", 3);
        }

        // --PRE-FLAT OPTIMIZATIONS
        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all);
        }
        self.run(carc_passes::v3_dead::deadify_d_types, "deadDtypes", 3);

        // --FLATTENING
        self.run(carc_passes::v3_inst::inst_all, "inst", 3);
        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all);
        }
        self.run(carc_passes::v3_scope::scope_all, "scope", 3);
        self.link_dot_scope();
        if o.flag("coverage-fsm") {
            self.run(fsm_detect, "fsm-detect", 3);
        }
        if self.opt("inline") {
            self.run(carc_passes::v3_inline::inline_all, "inline", 3);
        }
        self.run(class_all, "class", 3);

        // --SCOPE BASED OPTIMIZATIONS
        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all);
        }
        self.run(
            carc_passes::v3_dead::deadify_d_types_scoped,
            "deadDtypesScoped",
            3,
        );

        self.run(carc_passes::v3_case::case_all, "case", 3);
        self.run(task_all, "task", 3);
        self.run(carc_passes::v3_name::name_all, "name", 6);
        self.run(unroll_all, "unroll", 3);
        self.run(carc_passes::v3_slice::slice_all, "slice", 3);
        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all);
        }
        self.run(carc_passes::v3_active::active_all, "active", 3);
        if self.opt("decompose-packed") || self.opt("decompose-unpacked") {
            self.run(carc_passes::v3_decompose::decompose_all, "decompose", 3);
        }
        if self.opt("bitblast") {
            self.run(carc_passes::v3_bitblast::bitblast_all, "bitblast", 3);
        }
        if self.opt("life") {
            self.run(carc_passes::v3_life::life_all, "life", 3);
        }
        if !lint_only && self.opt("table") {
            self.run(carc_passes::v3_table::table_all, "table", 3);
        }
        if const_before_dfg {
            self.constify(carc_passes::v3_const::constify_all);
        }
        self.run(
            carc_passes::v3_dead::deadify_d_types_scoped,
            "deadDtypesScoped",
            3,
        );
        if self.opt("split") {
            self.run(carc_passes::v3_split::split_all, "split", 3);
        }
        if o.trace {
            self.run(trace_decl_all, "tracedecl", 3);
        }
        self.force_and_assign();
        if self.opt("dfg") {
            self.run(dfg_optimize, "dfg-optimize", 3);
        }
        if self.opt("gate") {
            self.run(gate_all, "gate", 3);
        } else {
            self.ctx.diag.emit(
                carc_util::Severity::Info,
                None,
                carc_util::FileLineId::NONE,
                "Command Line disabled gate optimization with -fno-gate.  \
                 This may cause ordering problems.",
            );
        }
        if coverage_non_fsm {
            self.run(coverage_join, "coveragejoin", 3);
        }

        self.constify(carc_passes::v3_const::constify_all);
        self.run(carc_passes::v3_dead::deadify_all_scoped, "deadAllScoped", 3);
        if self.opt("reorder") {
            self.run(carc_passes::v3_reorder::reorder_all, "reorder", 3);
        }
        if timing {
            self.run(timing_all, "timing", 3);
        }
        self.run(carc_passes::v3_delayed::delayed_all, "delayed", 3);
        self.run(carc_passes::v3_active_top::active_top_all, "activetop", 3);
        if first_of(&self.ast, self.netlist, &["Sampled"]).is_some() {
            self.run(carc_passes::v3_sampled::sampled_all, "sampled", 3);
        }

        // Verilator.cpp:477: schedule dumps `sched` itself, then transformForks, then clock.
        self.run(carc_sched::v3_sched::schedule, "sched", 3);
        if timing && first_of(&self.ast, self.netlist, &["Fork", "CAwait"]).is_some() {
            self.run(transform_forks, "transform_forks", 3);
        }
        self.run(carc_sched::v3_clock::clock_all, "clock", 3);

        if self.opt("life") {
            self.constify(carc_passes::v3_const::constify_all);
            self.run(carc_passes::v3_life::life_all, "life", 3);
        }
        if self.opt("life-post") {
            self.run(carc_passes::v3_life_post::lifepost_all, "life_post", 3);
        }
        self.constify(carc_passes::v3_const::constify_all);
        self.run(carc_passes::v3_dead::deadify_all_scoped, "deadAllScoped", 3);
        if o.trace {
            self.run(trace_all, "trace", 3);
        }

        // --MODULE OPTIMIZATIONS
        if !lint_only && o.int("comp-limit-blocks") > 0 {
            self.run(depth_block_all, "deepblock", 3);
        }
        if self.opt("localize") {
            self.run(carc_passes::v3_localize::localize_all, "localize", 6);
        }
        self.run(carc_passes::v3_descope::descope_all, "descope", 3);
        if self.opt("combine") {
            self.run(carc_passes::v3_combine::combine_all, "combine", 3);
        }

        // --GENERATION
        if self.opt("func-split-cat") || self.opt("func-balance-cat") {
            self.run(carc_passes::v3_funcopt::func_opt_all, "funcopt", 3);
        }
        self.constify(carc_passes::v3_const::constify_all);
        self.run(carc_passes::v3_dead::deadify_all, "deadAll", 3);

        self.ctx.globals.width_min_usage = VWidthMinUsage::VerilogWidth;
        self.run(carc_passes::v3_clean::clean_all, "clean", 3);
        self.run(carc_passes::v3_premit::premit_all, "premit", 3);

        if !lint_only && self.opt("expand") {
            self.run(carc_passes::v3_expand::expand_all, "expand", 3);
        }
        if self.opt("subst") {
            self.run(carc_passes::v3_const::constify_cpp, "const_cpp", 3);
            self.run(carc_passes::v3_subst::subst_all, "subst", 3);
        }
        if self.opt("subst-const") {
            self.run(carc_passes::v3_const::constify_cpp, "const_cpp", 3);
            self.run(carc_passes::v3_dead::deadify_all, "deadAll", 3);
        }
        if !lint_only {
            if self.opt("merge-cond") {
                self.run(carc_passes::v3_merge_cond::merge_all, "merge_cond", 6);
            }
            if self.opt("reloop") {
                self.run(carc_passes::v3_reloop::reloop_all, "reloop", 6);
            }
            if self.opt("inline-cfuncs") {
                self.run(inline_cfuncs_all, "inlinecfuncs", 6);
            }
            self.run(carc_passes::v3_depth::depth_all, "depth", 6);
            self.run(carc_passes::v3_branch::branch_all, "branch", 3);
            self.run(carc_passes::v3_cast::cast_all, "cast", 3);
            self.run(carc_passes::v3_cctors::cctors_all, "cctors", 3);
            if o.int("threads") > 1 {
                exec_graph_implement(&mut self.ast, self.netlist, &mut self.ctx);
            }
            self.run(carc_passes::v3_common::common_all, "common", 3);
            self.run(carc_passes::v3_variableorder::order_all, "variableorder", 3);
            self.run(cuse_all, "cuse", 3);
        }
    }

    /// `V3LinkDot::linkDotScope`: the `prelinkdot*` substeps are dumped at level 9 and show the
    /// state before the pass (the port runs the whole of `linkDotGuts` in one step).
    fn link_dot_scope(&mut self) {
        for stage in [
            "prelinkdot",
            "prelinkdot-find",
            "prelinkdot-findiface",
            "prelinkdot-scoped",
        ] {
            if self.ctx.opts.dump_level("tree") >= 9 {
                self.dump(stage, 9);
            }
        }
        self.run(
            carc_passes::v3_link_dot_scoped::link_dot_scope,
            "linkdot",
            3,
        );
        if self.ctx.diag.error_count() > 0 {
            self.ctx.diag.exit_if_errors();
        }
    }

    /// `V3Force::forceAndAssignAll`: each half dumps only if the design has the construct.
    fn force_and_assign(&mut self) {
        if first_of(
            &self.ast,
            self.netlist,
            &["AssignForce", "Release", "Deassign"],
        )
        .is_some()
        {
            self.run(force_and_assign_all, "force", 3);
        }
    }

    /// `Verilator.cpp:758`.
    pub fn dump_final(&mut self) {
        self.dump_numbered("final", FINAL_DUMP_NUMBER, 3);
    }
}
