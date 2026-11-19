// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Expression and place lowering.
//!
//! slang has already propagated contexts: every expression carries its final type and implicit
//! conversions are explicit `Conversion` nodes. Lowering therefore mirrors slang's tree one to one
//! and calls [`Lower::fit`] after each op so the CIR value has exactly the shape slang computed
//! (the builder's shape inference only agrees with slang for well-formed operands).

use crate::Msg;
use crate::defs::DefInfo;
use crate::loc::Locs;
use crate::types::{Mode, const_of, lower_type, resolve_unknown, svint_bits, zero_const};
use carc_ir::{
    AggOp, Arg, BinOp, BlockId, BodyBuilder, Callee, Const, ConstBits, Idx, InsideItem, LocalId,
    Op, Place, RealBinOp, RealUnOp, SliceDir, SrcLoc, StrOp, TypeId, UnOp, ValueId, VarId,
    WriteKind,
};
use std::collections::{HashMap, HashSet};
use sv_lang::{BinaryOp, Expression, SourceSpan, Symbol, SymbolId, Type, UnaryOp};
use sv_lang_kinds::{ExpressionKind as EK, SymbolKind as YK, TimingControlKind as TK};

/// Per-worker context: the frozen slang design, the phase-1 tables and the diagnostics.
/// A virtual interface member whose handle can designate several instances.
pub(crate) struct VifMulti {
    pub handle: ValueId,
    pub places: Vec<(Place, TypeId)>,
}

/// The subroutine, the places bound to its `ref` formals and the types of their address values.
pub(crate) type CloneKey = (SymbolId, Vec<(SymbolId, Place)>, Vec<TypeId>);

/// A copy of a subroutine whose `ref` formals are replaced by places of the caller's world.
#[derive(Clone)]
pub(crate) struct CloneReq<'d> {
    pub id: carc_ir::FuncId,
    pub sym: Symbol<'d>,
    /// Formal and the actual's place; the values the place computes its address from are
    /// numbered holes (`ValueId` 0, 1, ...) that the clone takes as leading `input` parameters.
    pub binds: Vec<(SymbolId, Place)>,
    pub hole_tys: Vec<TypeId>,
}

pub(crate) struct Cx<'a, 'd> {
    pub design: &'d sv_lang::Design,
    pub all: &'a [DefInfo<'d>],
    pub tree: &'a crate::defs::InstTree,
    pub pkgs: &'a crate::defs::PkgTable,
    pub classes: &'a crate::class::ClassTable,
    /// Every class with its methods (virtual dispatch of by-reference calls, `Lower::virtual_chain`);
    /// empty where calls are not cloned.
    pub class_infos: &'a [crate::class::ClassInfo<'d>],
    pub me: usize,
    pub msgs: Vec<Msg>,
    pub locs: Locs<'d>,
    pub mode: Mode,
    /// A literal with a Z bit was lowered (the design needs four-state nets in two-state mode).
    pub saw_z: bool,
    /// Actual arguments of the `ref` formals of covergroup constructors lowered so far, by
    /// (covergroup, formal name): sampling reads the actual through them.
    pub cov_refs: HashMap<(SymbolId, String), Expression<'d>>,
    /// Package subroutines called by the code lowered so far (reachability of package code).
    pub pkg_calls: Vec<(carc_ir::PkgId, carc_ir::FuncId)>,
    /// Conditions of `wait (cond)` statements lowered so far. The terminator names the body of
    /// condition `k` as `BodyId(WAIT_BODY_BASE + k)`; `defs::finish_waits` builds these bodies
    /// once the enclosing body has released the type table, and patches the ids.
    pub waits: Vec<Expression<'d>>,
    /// End-of-simulation liveness flags of strong properties lowered so far: the flag variable
    /// and the assertion's span. `defs` builds one `final` process for each.
    pub eos: Vec<Eos<'d>>,
    /// `--vpi`: the property trees of the concurrent assertions lowered so far, as objects to merge
    /// into the assertion's static VPI object (`vpiassert.rs`).
    pub vpi_trees: Vec<(u32, crate::defs::vpiexpr::Frag)>,
    /// Cycle-delayed clocking drives (`cb.v <= ##2 x`) lowered so far: `defs` builds one process
    /// per site that applies them when they mature.
    pub cyc_drives: Vec<CycDrive>,
    /// `disable iff` conditions of concurrent assertions, which abort the live attempts at once,
    /// also between two clock ticks (16.12.14): a process per assertion clears its state.
    pub dis_clears: Vec<DisClear<'d>>,
    /// Asynchronous `accept_on` / `reject_on` conditions (`lower_async_abort`).
    pub async_aborts: Vec<AsyncAbort<'d>>,
    /// Procedural concurrent assertions to lower as processes of their own (`concurrent_assert`).
    pub hoisted: Vec<Hoisted<'d>>,
    /// The pending-report variables of the concurrent assertion that was just lowered as a static
    /// clocked unit (`assertion.rs`, `docs/spikes/v9-svast.md`); `lower_proc` then builds the
    /// Reactive reporting process from it.
    pub sva_pend: Option<SvaPend<'d>>,
    /// Reporting processes of static assertions, built while a process was lowered.
    pub sva_p2: Vec<(carc_ir::EventExpr, carc_ir::Body)>,
    /// Set while the reporting process of such an assertion is lowered.
    pub sva_phase2: Option<SvaPend<'d>>,
    /// Symbols that some procedural block of this definition assigns with a blocking assignment
    /// (computed on first use): an assertion reading one of them keeps the Preponed shadow.
    pub blk_written: Option<HashSet<SymbolId>>,
    /// The module item being lowered (the elaborator's key of a static assertion, with `me`).
    pub item_idx: usize,
    /// The item just lowered became a static clocked unit (`lower_proc`).
    pub sva_cur_static: bool,
    /// The hidden `disable iff` variable of the static assertion just lowered (`SvaDis`).
    pub sva_cur_dis: Option<carc_ir::VarId>,
    /// Processes of static assertion families that are not the item's own process: the live
    /// sampled-value chains, by the item that requested them.
    pub sva_chains: Vec<(usize, carc_ir::ProcId)>,
    /// Deferred assertions (`assert #0`, `assert final`) lowered so far: `defs` builds the process
    /// that runs their reports in the Reactive (or Postponed) region.
    pub deferred: Vec<DeferredSite<'d>>,
    /// The pending-report variables of the deferred assertions a named block holds, so
    /// `disable name` can cancel them (16.4.4).
    pub deferred_labels: HashMap<SymbolId, Vec<carc_ir::VarId>>,
    /// Per clockvar: `(event number, issue number)` of the drive last applied by a matured
    /// cycle-delayed drive, so the later-issued of two that mature together wins.
    pub cyc_applied: HashMap<(usize, usize), (carc_ir::VarId, carc_ir::VarId)>,
    /// The counter of cycle-delayed drives issued (their order).
    pub cyc_seq: Option<carc_ir::VarId>,
    /// Sequence events (`@seq`) lowered so far: the hidden event variable and the sequence
    /// instance. `defs` builds one matching process for each.
    pub seq_events: Vec<(carc_ir::VarId, Expression<'d>)>,
    /// While lowering a driver of a user-nettype net with a resolution function: the net's symbol
    /// and the hidden variable the driver writes instead.
    pub drv_redirect: Option<(SymbolId, carc_ir::VarId)>,
    /// `seq.matched` (16.13.6): the flag the matching process of sequence event `.0` sets at each
    /// match; the assertion that reads it clears it at its next tick.
    pub seq_flags: Vec<(carc_ir::VarId, carc_ir::VarId)>,
    /// Scope numbers of the named blocks of this definition (`Target::Scope`).
    pub scope_ids: HashMap<SymbolId, u32>,
    /// Named blocks of this definition that some `disable` outside the block names (another
    /// process, or the same one after it): they are entered as scopes (LRM 9.6.2). Built on first use.
    pub ext_disabled: Option<HashSet<SymbolId>>,
    /// `force lhs = rhs` sites that keep following `rhs` until released (LRM 10.6.2), lowered to
    /// one process each by `defs` once the item bodies are done.
    pub force_sites: Vec<ForceSite<'d>>,
    /// Hidden variables that follow an expression used as an event (`@(a + b)`), and the
    /// expression; `defs` builds the process that keeps each up to date.
    pub expr_events: Vec<(carc_ir::VarId, Expression<'d>)>,
    /// Per forced lvalue (root symbol, selection key): the hidden variable naming the site in force.
    pub force_act: HashMap<(SymbolId, String), VarId>,
    /// Per forced root symbol: hidden variables (force epoch, assign epoch, force-active flag).
    pub force_epoch: HashMap<SymbolId, [VarId; 3]>,
    /// Virtual interface variables resolved to the one instance they can designate
    /// (`Cx::vif_target`); `None` when they can designate several or the analysis gives up.
    pub vif_pts: HashMap<SymbolId, Option<usize>>,
    /// Sampled-value helpers of the definition being lowered (`crate::sampled`).
    pub samp: crate::sampled::Sampling<'d>,
    /// Drive strength of the process just lowered (`prim.rs`, `assign (strong0, weak1)`).
    pub drive: Option<carc_ir::DriveStrength>,
    /// Lowering class methods: `me` names no definition, so module variables are found by
    /// searching every definition (`Lower::class_module_var`).
    pub in_class: bool,
    /// By-reference arguments (LRM 13.5.2): the clones of subroutines made for call sites whose
    /// `ref` actuals are places that stay valid inside the callee (a variable of the definition, a
    /// package variable, a class property or an element of those). Only the definition's own
    /// lowering makes clones (`defs::lower_definition`), which drains this list.
    pub allow_clones: bool,
    /// Named blocks that a `disable` in another process or subroutine of the definition names.
    pub ext_disables: Option<HashSet<SymbolId>>,
    pub clone_reqs: Vec<CloneReq<'d>>,
    pub clone_ids: HashMap<CloneKey, carc_ir::FuncId>,
    /// The item being lowered can carry Z (`zset`): its expressions stay four-state in `nets4` mode.
    pub item_z: bool,
    /// Lowering an `initial`/`always` process (not a function or a continuous assignment).
    pub proc_item: bool,
    /// The process being lowered is a static assertion of a procedurally instantiated checker
    /// (17.3): the variable holding the time (plus one) its instantiation was last reached.
    pub checker_reach: Option<carc_ir::VarId>,
    /// The process being lowered is the hoisted form of a procedural concurrent assertion that
    /// has no clock of its own to run in: the flag the statement sets when it is reached.
    pub arm: Option<carc_ir::VarId>,
    /// With `arm`: the time and the resumption count of the owning process when the statement was
    /// reached, and that process's resumption counter. An instance still pending (reached in this
    /// time step) is flushed when the process resumed after reaching it (16.14.6.2).
    pub arm_flush: Option<(carc_ir::VarId, carc_ir::VarId, carc_ir::VarId)>,
    /// The checker instance holding the process being lowered (innermost), for `$inferred_clock`,
    /// `$inferred_disable` and the default disable of the instantiation scope (17.4).
    pub checker_inst: Option<sv_lang::Symbol<'d>>,
    /// `default disable iff` text per scope node (`defdis.rs`).
    pub defdis_cache: crate::defdis::DisCache,
    /// Variables of this definition that a procedural assignment drives with Z (`zset`).
    pub ptv: Vec<(Option<carc_ir::HierPath>, carc_ir::VarId)>,
    /// Code coverage points of this definition (`--coverage-line` and friends); `None` when off.
    pub cov: Option<crate::codecov::CovGen>,
}

/// Can the value of `e` have a Z bit that reaches the assignment target: a Z literal, or one
/// that an arm of `?:`, a concatenation or a conversion passes on (not through an operator).
pub(crate) fn rhs_drives_z(e: Expression<'_>) -> bool {
    if let (Some(cv), Some(t)) = (e.constant_value(), e.expr_type())
        && let Some(Const::Bits(b)) = const_of(&cv, &t)
    {
        return b.value.iter().zip(&b.unknown).any(|(v, u)| v & u != 0);
    }
    match e.kind() {
        EK::ConditionalOp => e.operands().iter().skip(1).any(|o| rhs_drives_z(*o)),
        EK::Concatenation => e.operands().iter().any(|o| rhs_drives_z(*o)),
        EK::Replication => e.operands().last().is_some_and(|o| rhs_drives_z(*o)),
        EK::Conversion => e.conversion_operand().is_some_and(rhs_drives_z),
        _ => false,
    }
}

impl Cx<'_, '_> {
    /// Four-state expressions for the item being lowered?
    pub(crate) fn expr4_item(&self) -> bool {
        self.mode.nets4 && self.item_z
    }
}

/// First placeholder body id of a pending `wait` condition.
pub(crate) const WAIT_BODY_BASE: usize = 0x4000_0000;

/// An assignment pattern repeating one constant expression over at least this many elements is
/// lowered to a fill loop.
const FILL_LOOP_MIN: usize = 16;

/// A left-deep chain of binary operators (`a | b | c | ...`) at least this long is lowered by
/// `expr_spine` with a loop instead of one native stack frame group per link (a 850-link
/// `assign` overflowed the 2 MiB stack of a rayon worker in NVDLA).
const SPINE_MIN: usize = 32;

/// State of `expr_spine` for the link being lowered: the span and lowered value of its left
/// operand.
#[derive(Clone, Copy)]
struct Spine {
    left: Option<SourceSpan>,
    val: Option<ValueId>,
}

/// Case/wildcard equality lowers its operands as wildcards (`expr_wild`), so such a link cannot
/// be fed a value lowered in the ambient context.
fn spine_op_ok(op: BinaryOp) -> bool {
    !matches!(
        op,
        BinaryOp::CaseEquality
            | BinaryOp::CaseInequality
            | BinaryOp::WildcardEquality
            | BinaryOp::WildcardInequality
    )
}

impl<'a, 'd> Cx<'a, 'd> {
    pub(crate) fn info(&self) -> &'a DefInfo<'d> {
        &self.all[self.me]
    }
    pub(crate) fn loc(&mut self, span: SourceSpan) -> SrcLoc {
        self.locs.of(span)
    }
    /// Base name and line of `span`, as Verilator prints them in assertion messages.
    pub(crate) fn base_line(&self, span: SourceSpan) -> (String, u32) {
        match self.design.session().resolve_location(span.start) {
            Some(l) => (
                std::path::Path::new(&l.file)
                    .file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
                l.line as u32,
            ),
            None => (String::new(), 0),
        }
    }
    /// Record `%Error-<code>` (an LRM rule slang does not check) at `span`.
    pub(crate) fn lrm_error(&mut self, span: SourceSpan, code: &'static str, what: &str) {
        let (file, line, col) = match self.design.session().resolve_location(span.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        };
        self.msgs.push(Msg {
            file,
            line,
            col,
            text: what.to_string(),
            diag: Some(Box::new(crate::DiagInfo {
                error: true,
                code,
                len: 1,
                inst: String::new(),
                other: None,
            })),
        });
    }

    /// Record `%Error-UNSUPPORTED` at `span`.
    pub(crate) fn unsup(&mut self, span: SourceSpan, what: &str) {
        let (file, line, col) = match self.design.session().resolve_location(span.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        };
        self.msgs.push(Msg {
            file,
            line,
            col,
            text: format!("Unsupported in carcilator: {what}"),
            diag: None,
        });
    }
}

/// A `force` or procedural `assign` that follows its right-hand side (see `Cx::force_sites`).
pub(crate) struct ForceSite<'d> {
    /// 1-based site number, stored in `act` while this site is the one in force.
    pub id: i64,
    pub act: carc_ir::VarId,
    pub snap: carc_ir::VarId,
    pub epoch: carc_ir::VarId,
    /// The root variable's force-active flag (an `assign` yields while it is set).
    pub fon: carc_ir::VarId,
    pub lhs: Expression<'d>,
    pub rhs: Expression<'d>,
    /// `assign`/`deassign` (10.6.1) instead of `force`/`release` (10.6.2).
    pub assign: bool,
}

/// A pending-report variable and its type.
pub(crate) type PendVar = (carc_ir::VarId, TypeId);

/// The hand-off of a static concurrent assertion to its Reactive reporting process: the clocked
/// unit stores what went wrong at a tick here (non-blocking, only when an attempt fails) and bumps
/// `wake`; the Reactive process runs the fail action block per failing attempt (16.14.1).
#[derive(Clone)]
pub(crate) struct SvaPend<'d> {
    pub wake: carc_ir::VarId,
    pub implication: bool,
    pub attempt_bads: bool,
    pub bads: Vec<PendVar>,
    pub fail_vec: Option<(PendVar, u32)>,
    pub bad_n: Option<PendVar>,
    pub bad_mult: Option<Vec<PendVar>>,
    pub replay: Option<Vec<PendVar>>,
    pub fail: Option<sv_lang::Statement<'d>>,
    pub sp: SourceSpan,
    pub dir: u8,
    /// The pass action and what decides it (the outcome of the engine at the tick): only when the
    /// assertion has a pass action or is a cover directive.
    pub pass: Option<sv_lang::Statement<'d>>,
    pub kind: Option<sv_lang::AssertionKind>,
    pub is_cover: bool,
    pub user: Option<u64>,
    pub matched: Option<PendVar>,
    pub vacuous: Option<PendVar>,
    pub matched_vec: Option<(PendVar, u32)>,
    pub matched_n: Option<PendVar>,
    pub pass_n: Option<PendVar>,
    /// `disable iff`: the reporting process also clears the attempts when the condition holds.
    pub dis: Option<SvaDis>,
}

/// What the reporting process of a static assertion with `disable iff` needs (IEEE 1800-2023 16.12:
/// the condition reads current values, so it is evaluated in the Reactive region, not by the clocked
/// unit).
#[derive(Clone)]
pub(crate) struct SvaDis {
    /// The hidden variable that follows the condition (a combinational process).
    pub var: carc_ir::VarId,
    /// The attempt state, cleared while the condition holds.
    pub state: Vec<(carc_ir::VarId, u32)>,
    /// The value of the wake counter this process last acted on: a wake caused by the condition
    /// alone must not report the previous tick's outcome again.
    pub seen: carc_ir::VarId,
}

/// A procedural concurrent assertion run by a clocked process of its own.
pub(crate) struct Hoisted<'d> {
    pub stmt: sv_lang::Statement<'d>,
    pub arm: carc_ir::VarId,
    pub flush: Option<(carc_ir::VarId, carc_ir::VarId, carc_ir::VarId)>,
    pub clock: carc_ir::EventExpr,
}

/// An asynchronous `accept_on` / `reject_on` (IEEE 1800-2023 16.12.14): whenever `cond` holds, the
/// attempts in `state` are dropped; for a reject they also leave `fail` set, to be reported at the
/// next clock tick.
pub(crate) struct AsyncAbort<'d> {
    pub cond: sv_lang::Expression<'d>,
    pub state: Vec<(carc_ir::VarId, u32)>,
    pub fail: Option<carc_ir::VarId>,
}

/// The asynchronous abort of a concurrent assertion's attempts (`lower_disable_clear`).
pub(crate) struct DisClear<'d> {
    pub disable: Vec<sv_lang::Expression<'d>>,
    /// The `default disable iff` condition of the scope.
    pub default: Option<crate::defdis::DisExpr<'d>>,
    pub state: Vec<(carc_ir::VarId, u32)>,
    /// A static assertion (`SvaDis`): the process only keeps this variable equal to the condition;
    /// the reporting process clears the attempts.
    pub dis_var: Option<carc_ir::VarId>,
}

impl Cx<'_, '_> {
    /// Assertion semantics of IEEE 1800-2023: each attempt is evaluated and reported on its own
    /// (16.14), and assertions evaluate in the Reactive region, after the NBA updates of their
    /// clock edge (16.14.1). Verilator merges attempts that end at one tick and evaluates in the
    /// Active region; the `--verilator-compat` switch (docs/divergences.md) selects that by making
    /// this return `false`.
    pub(crate) fn lrm_assertions(&self) -> bool {
        self.mode.lrm_assertions
    }
}

/// A deferred assertion (`stmt.rs`): its pending report and what runs when it matures.
pub(crate) struct DeferredSite<'d> {
    /// `0`: nothing pending, `1`: a pass is pending, `2`: a failure is pending.
    pub pend: carc_ir::VarId,
    /// The process epoch the report was queued in; a later epoch means the process resumed
    /// since and flushed it (16.4.2).
    pub queued_in: carc_ir::VarId,
    pub epoch: Option<carc_ir::VarId>,
    /// No process epoch (the assertion is in a subroutine that several processes may call):
    /// `pend` counts the pending failures and `queued_in` the pending passes instead.
    pub counting: bool,
    /// Counts the queued reports, to wake the Reactive process.
    pub gen_var: carc_ir::VarId,
    pub pass: Option<sv_lang::Statement<'d>>,
    pub fail: Option<sv_lang::Statement<'d>>,
    pub ty: u8,
    pub dir: u8,
    pub is_cover: bool,
    pub is_final: bool,
    pub user: Option<u64>,
    pub span: sv_lang::SourceSpan,
    /// Actual arguments of the action calls passed by value, evaluated when queued.
    pub captured: Vec<(sv_lang::SourceSpan, carc_ir::VarId, TypeId)>,
}

/// A cycle-delayed clocking drive site (`clocking.rs`): `n` slots, slot `i` holding the drive
/// that matures at the clocking event whose number is `n` ticks after its issue, modulo `n`.
pub(crate) struct CycDrive {
    pub ci: usize,
    pub k: usize,
    /// `(valid, due event number, issue number, value)` of each slot.
    pub slots: Vec<(
        carc_ir::VarId,
        carc_ir::VarId,
        carc_ir::VarId,
        carc_ir::VarId,
    )>,
}

/// A strong property's end-of-simulation obligation (`lower_eos_final`).
pub(crate) struct Eos<'d> {
    /// Set while attempts are still open.
    pub flag: carc_ir::VarId,
    pub span: sv_lang::SourceSpan,
    /// Assertion directive type (assert, assume, cover).
    pub dir: u8,
    /// The else action, run for each report.
    pub fail: Option<sv_lang::Statement<'d>>,
    /// The assertion's clock, which sampled value functions of the action read.
    pub clock: Option<carc_ir::EventExpr>,
}

/// Lowers one body.
/// What a rule keeps of the return values of the productions it names (18.17.7): the variable
/// slang declares for each production (an array when the rule names it more than once), the
/// number of occurrences and the next one to fill.
pub(crate) type RandSeqRuleVars<'d> =
    std::collections::HashMap<SymbolId, (sv_lang::Symbol<'d>, u32, u32)>;

pub(crate) struct Lower<'x, 'a, 'd, 't> {
    pub b: BodyBuilder<'t>,
    pub cx: &'x mut Cx<'a, 'd>,
    pub locals: HashMap<SymbolId, (LocalId, TypeId)>,
    /// Inside the expansion of a `with` clause: the local holding `item.index`.
    pub with_index: Option<(LocalId, TypeId)>,
    pub inited: HashSet<SymbolId>,
    /// Automatic locals living in a box object (`ClassTable::boxed`): the local holding the box
    /// handle, the box class type and the value type.
    pub boxes: HashMap<SymbolId, (LocalId, TypeId, TypeId)>,
    /// Compound assignment: the current value of the left-hand side, for `LValueReference`.
    pub lv_stack: Vec<(Place, TypeId, ValueId)>,
    /// Set by an rvalue select: the outermost unpacked select clamps an out-of-range index to the
    /// first element when it selects a sub-array (Verilator V3Unknown "mid-multidimension read").
    pub clamp_mid: bool,
    /// The queues being indexed, innermost last: what a `$` in the index refers to.
    pub queue_stack: Vec<Place>,
    /// `(break target, continue target)` of the enclosing loops.
    pub loops: Vec<(BlockId, BlockId)>,
    /// Function result local and the block that returns it.
    pub ret: Option<(LocalId, TypeId)>,
    pub exit_blk: Option<BlockId>,
    /// The `randsequence` productions being expanded, innermost last (recursion is unsupported).
    pub randseq_active: Vec<SymbolId>,
    /// The rule variables (18.17.7) of the rules being lowered, innermost last.
    pub randseq_rules: Vec<RandSeqRuleVars<'d>>,
    /// The recursive productions of the `randsequence` being lowered (18.17.1), see `randseq.rs`.
    pub randseq_rec: crate::randseq::RecState<'d>,
    /// Inside a subroutine clone: the formals bound to places of the caller's world.
    pub ref_alias: HashMap<SymbolId, (Place, TypeId)>,
    /// Enclosing named sequential blocks of this thread and their exit blocks (`disable name`).
    pub named_blocks: Vec<(SymbolId, BlockId, bool)>,
    /// The epoch counter of the process being lowered (it advances every time the process
    /// resumes), when the design has deferred assertions.
    pub proc_epoch: Option<carc_ir::VarId>,
    /// Actual arguments whose values a deferred assertion captured when it queued its report.
    pub captured: HashMap<sv_lang::SourceSpan, (carc_ir::VarId, TypeId)>,
    /// The label of the `cover` directive about to be lowered (a named block holding only it).
    pub cover_label: Option<String>,
    /// The label of the assertion being lowered (`a1: assert ...`), for a scoped assertion control.
    pub assert_label: Option<String>,
    /// Names of the enclosing named blocks, outermost first: `%m` ends with them (`top.u.B.C`).
    pub m_path: Vec<String>,
    /// `%m` of a scope no instance prefixes (package function, class method), without `m_path`.
    pub m_base: Option<String>,
    /// The last source range `set_loc` saw (location of last resort for diagnostics).
    pub last_span: Option<SourceSpan>,
    /// The subroutine being lowered (`disable task_name`).
    pub func_sym: Option<SymbolId>,
    /// Named blocks that `disable` must reach through the interpreter (see `Lower::scope_of`):
    /// targets of a disable inside a fork branch, and targeted blocks that fork.
    pub disable_scan: Option<(HashSet<SymbolId>, HashSet<SymbolId>)>,
    /// Nesting depth of fork branches being lowered.
    pub fork_depth: usize,
    /// The current block already has its terminator.
    pub terminated: bool,
    /// The next constant lowered keeps its X/Z bits (a wildcard operand: case item, `===`,
    /// `==?`, `inside` item; `V3Unknown.cpp:191-199` skips these constants) instead of being
    /// resolved to a two-state value.
    pub wild: bool,
    /// The `wild` request that the expression being lowered was entered with, for the arms of
    /// `?:` and the selects below it.
    cur_wild: bool,
    /// The left-spine driver (`expr_spine`): the span and the already lowered value of the left
    /// operand of the link being lowered, handed back when `expr` is asked for that operand.
    spine: Option<Spine>,
    /// Lowering the right-hand side of a net driver in a design with tri-state nets
    /// (`Mode::nets4`): expression types stay four-state so a `z` reaches the net resolution.
    pub expr4: bool,
    /// Net delay of the continuous assignment being lowered: its write is a delayed update.
    pub net_delay: Option<ValueId>,
    /// Inside a class method: the `this` handle local.
    pub this: Option<(LocalId, TypeId)>,
    /// The class whose method or initialiser is being lowered.
    pub cur_class: Option<carc_ir::ClassId>,
    /// While a default argument of a method call is lowered: the receiver, which is the `this`
    /// of the callee's scope the expression was written in.
    pub this_override: Option<ValueId>,
    /// The slang symbol of `cur_class` (randomization needs its members).
    pub cur_class_sym: Option<Symbol<'d>>,
    /// While the inline constraints of `obj.randomize() with {...}` are translated: the
    /// receiver, and the classes whose properties name its members.
    pub rand_recv: Option<(ValueId, HashSet<SymbolId>)>,
    /// The `with ()` (restricted, empty list, 18.7.1) of the inline constraints being translated:
    /// every name resolves in the caller's scope, never into the randomized object.
    pub rand_empty_with: bool,
    /// The subroutine being lowered (the start of the caller-scope lookup of `with ()`).
    pub func_symbol: Option<Symbol<'d>>,
    /// A constructor starting with `super.new`: the property initialisers to run after it.
    pub pending_inits: Option<Vec<Symbol<'d>>>,
    /// Delay of the continuous assignment being lowered (`assign #d x = y;`): the write
    /// becomes a delayed (transport) update, as Verilator's timing lowering does.
    pub cont_delay: Option<ValueId>,
    /// The rise, fall and turn-off delays of a delay list `#(r, f, o)` of the continuous
    /// assignment being lowered (two or three amounts); `cont_delay` holds the first.
    pub cont_delays: Option<Vec<ValueId>>,
    /// As `cont_delays`, for the delay of the net declaration being lowered.
    pub net_delays: Option<Vec<ValueId>>,
    /// As `cont_delays`, for the gate instance being lowered (`prim.rs`).
    pub gate_delays: Option<Vec<ValueId>>,
    /// The `highz0`/`highz1` side of the drive strength of the gate being lowered: the bits it
    /// would drive with that value drive nothing instead (LRM 28.11; see `mask_highz`).
    pub gate_highz: Option<carc_ir::DriveStrength>,
    /// Lowering the patterns of a `casez`/`casex ... matches`: constant patterns match with
    /// their x/z bits as wildcards.
    pub pattern_wild: bool,
    /// Set by `event_terms` for a signal event through a virtual interface handle that can
    /// designate several instances: the handle value and the candidate count (the terms are
    /// the candidates' in order, `edges` per candidate).
    pub vif_dispatch: Option<(ValueId, usize)>,
    /// Variables read through their sampled shadow (`$sampled`, the value side of `$past`).
    pub sampled: bool,
    /// Sampled reads (`sampled`) read the variable itself, not its Preponed shadow: the assertion
    /// is a static clocked unit that runs with the pre-edge values (`assertion.rs`).
    pub live_sampled: bool,
    /// A guarded clocking event (`@(posedge clk iff en)`) was lowered before the assertion.
    pub no_static_sva: bool,
    /// The process being lowered is a module-level concurrent assertion (`lower_proc`): the only
    /// shape that may become a static clocked unit with a Reactive reporting process.
    pub sva_site: bool,
    /// `concurrent_assert` built nothing (a `restrict`, an X check on two-state storage): the
    /// process is an empty clocked one, not a Reactive process the kernel wakes at every tick.
    pub sva_dropped: bool,
    /// Values of the assertion local variables a sequence boolean reads (`sva.rs` binds them for
    /// the tick distance since their assignment).
    pub assert_locals: HashMap<SymbolId, ValueId>,
    /// The concurrent assertion statement being lowered: where `$inferred_disable` looks for the
    /// `default disable iff` of its scope.
    pub cur_assert: Option<sv_lang::Statement<'d>>,
    /// Nesting of `$inferred_disable` evaluations: a checker formal whose default is
    /// `$inferred_disable` is evaluated in the scope the checker is instantiated in.
    pub dis_depth: usize,
    /// Lowering an expression with a future value function (`$future_gclk`): variables outside
    /// it read the previous tick of this (global) clock.
    pub defuture: Option<carc_ir::EventExpr>,
    /// Inside the operand of a future value function.
    pub in_future: bool,
    /// Variables read as their declaration initializer (initial value of a `$past` chain).
    pub default_mode: bool,
    /// The clocking event of the enclosing `always @(...)`, for inferred clocks.
    pub clock: Option<carc_ir::EventExpr>,
    /// `seq.matched` flags read so far, with the clock they were read at.
    pub matched_reads: Vec<(carc_ir::VarId, Option<carc_ir::EventExpr>)>,
    /// `iff` guard of the event control being read (`allow_event_guard`), applied by the caller.
    pub event_guard: Option<Expression<'d>>,
    /// The caller of `event_expr` applies a guard left in `event_guard`.
    pub allow_event_guard: bool,
    /// Number of `SignalEvent`s the last `event_expr` read.
    pub signal_events: u32,
    /// The signals of the event control being read, as written (see `Lower::wait_event`).
    pub lterms: Vec<LTerm<'d>>,
    /// The event control needs the check loop of `wait_event`: an `iff` guard the caller does not
    /// apply, or an expression instead of a signal.
    pub need_plan: bool,
    /// The check loop `wait_event` emits for the control `event_expr` just read.
    pub pending_plan: Option<Vec<LTerm<'d>>>,
}

/// One signal of an event control: `[edge] expr [iff guard]`.
#[derive(Clone)]
pub(crate) struct LTerm<'d> {
    pub expr: Expression<'d>,
    pub edge: sv_lang::EdgeKind,
    pub guard: Option<Expression<'d>>,
    /// The signals the expression reads are found where the wait loop starts (`Lower::wait_event`),
    /// not when the control is read: the expression is not a plain signal, or its address depends
    /// on a value that can change while waiting.
    pub in_loop: bool,
    /// The terms of the control that this signal event produced (a range of `EventExpr::terms`).
    pub range: (usize, usize),
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    pub(crate) fn new(cx: &'x mut Cx<'a, 'd>, b: BodyBuilder<'t>) -> Self {
        Lower {
            b,
            cx,
            locals: HashMap::new(),
            with_index: None,
            inited: HashSet::new(),
            boxes: HashMap::new(),
            lv_stack: Vec::new(),
            clamp_mid: false,
            queue_stack: Vec::new(),
            loops: Vec::new(),
            ret: None,
            exit_blk: None,
            randseq_active: Vec::new(),
            randseq_rules: Vec::new(),
            randseq_rec: Default::default(),
            ref_alias: HashMap::new(),
            named_blocks: Vec::new(),
            proc_epoch: None,
            captured: HashMap::new(),
            cover_label: None,
            assert_label: None,
            m_path: Vec::new(),
            m_base: None,
            last_span: None,
            func_sym: None,
            disable_scan: None,
            fork_depth: 0,
            terminated: false,
            wild: false,
            cur_wild: false,
            spine: None,
            expr4: false,
            net_delay: None,
            this: None,
            cur_class: None,
            cur_class_sym: None,
            this_override: None,
            rand_recv: None,
            rand_empty_with: false,
            func_symbol: None,
            pending_inits: None,
            cont_delay: None,
            cont_delays: None,
            net_delays: None,
            gate_delays: None,
            gate_highz: None,
            pattern_wild: false,
            vif_dispatch: None,
            sampled: false,
            live_sampled: false,
            no_static_sva: false,
            sva_site: false,
            sva_dropped: false,
            assert_locals: HashMap::new(),
            cur_assert: None,
            dis_depth: 0,
            defuture: None,
            in_future: false,
            default_mode: false,
            clock: None,
            matched_reads: Vec::new(),
            event_guard: None,
            allow_event_guard: false,
            signal_events: 0,
            lterms: Vec::new(),
            need_plan: false,
            pending_plan: None,
        }
    }

    /// Lower `e` as a wildcard operand (see [`Lower::wild`]).
    pub(crate) fn expr_wild(&mut self, e: Expression<'d>) -> ValueId {
        self.wild = true;
        let v = self.expr(e);
        self.wild = false;
        v
    }

    /// An LRM rule slang does not check: `%Error-<code>: <what>` at `span`.
    pub(crate) fn lrm_error(&mut self, span: SourceSpan, code: &'static str, what: &str) {
        self.cx.lrm_error(span, code, what);
    }

    pub(crate) fn unsup(&mut self, span: SourceSpan, what: &str) {
        // A statement slang could not bind (`Invalid`) has no range: report the last place the
        // body reached instead of no location at all.
        let span = match self.last_span {
            Some(l) if span.start.buffer == 0 => l,
            _ => span,
        };
        self.cx.unsup(span, what);
    }

    pub(crate) fn set_loc(&mut self, span: SourceSpan) {
        let l = self.cx.loc(span);
        self.b.set_loc(l);
        // Buffer 0 is slang's "no location" (an `Invalid` statement or expression).
        if span.start.buffer != 0 {
            self.last_span = Some(span);
        }
    }

    pub(crate) fn lty(&mut self, t: &Type<'d>) -> Result<TypeId, String> {
        let four = self.cx.mode.four_state;
        lower_type(self.b.types(), t, four, self.cx.classes)
    }

    /// The CIR type of `e`, or report and return `None`.
    pub(crate) fn expr_ty(&mut self, e: Expression<'d>) -> Option<TypeId> {
        let Some(t) = e.expr_type() else {
            self.unsup(e.source_range(), "expression without a type");
            return None;
        };
        match self.lty(&t) {
            Ok(x) => Some(x),
            Err(m) => {
                self.unsup(e.source_range(), &m);
                None
            }
        }
    }

    pub(crate) fn bi(&mut self, v: ValueId) -> Option<carc_ir::BitsInfo> {
        let t = self.b.ty(v);
        self.b.types().bits_info(t)
    }

    pub(crate) fn poison(&mut self, ty: TypeId) -> ValueId {
        let c = zero_const(self.b.types(), ty);
        self.b.konst(ty, c)
    }

    pub(crate) fn poison_bit(&mut self) -> ValueId {
        let ty = self.b.types().bits(1, false, false);
        self.poison(ty)
    }

    pub(crate) fn is_bits(&mut self, ty: TypeId) -> bool {
        self.b.types().bits_info(ty).is_some()
    }

    /// Make `v` exactly of type `ty` (bit-vectors only; other types are returned unchanged).
    pub(crate) fn fit(&mut self, v: ValueId, ty: TypeId) -> ValueId {
        if self.b.ty(v) == ty {
            return v;
        }
        let vt = self.b.ty(v);
        if self.is_bits(vt) && self.is_bits(ty) {
            return self.convert(v, ty);
        }
        match (
            self.b.types().get(vt).clone(),
            self.b.types().get(ty).clone(),
        ) {
            (
                carc_ir::Type::Unpacked {
                    elem: se,
                    range: sr,
                },
                carc_ir::Type::Unpacked {
                    elem: de,
                    range: dr,
                },
            ) if sr.len() == dr.len()
                && (se != de || !carc_ir::verify::unpacked_equiv(self.b.types(), vt, ty)) =>
            {
                self.unpacked_convert(v, se, sr, ty, de, dr)
            }
            // A queue of one bound assigned to a queue or dynamic array of another (`q = q[1:$]`
            // with `int q[$:5]`): the elements, spread into a value of the target type.
            (
                carc_ir::Type::Queue { elem: se, .. } | carc_ir::Type::Dynamic { elem: se },
                carc_ir::Type::Queue { elem: de, .. } | carc_ir::Type::Dynamic { elem: de },
            ) if se == de => self.b.emit(ty, Op::Build(vec![(v, true)])),
            // A class handle of a derived class where the base (or an interface class) is wanted
            // (the arms of `?:`, LRM 11.4.11): the same object under the wider type.
            (carc_ir::Type::Class(_), carc_ir::Type::Class(c)) => {
                self.b.emit(ty, Op::DownCast(v, c))
            }
            _ => v,
        }
    }

    /// An unpacked array value converted element by element, left to right, into another of the
    /// same length (LRM 7.6: `bit [9:0] a [5]` connected to a `logic [9:0] p [0:4]` port, X to 0
    /// the other way): a loop over a copy of `v`.
    fn unpacked_convert(
        &mut self,
        v: ValueId,
        se: TypeId,
        sr: carc_ir::Range,
        ty: TypeId,
        de: TypeId,
        dr: carc_ir::Range,
    ) -> ValueId {
        let vt = self.b.ty(v);
        let int = self.b.types().bits(32, true, false);
        let src = self.b.local("$conv_src", vt);
        self.b.assign(Place::Local(src), v);
        let dst = self.b.local("$conv_dst", ty);
        let k = self.b.local("$conv_k", int);
        let zero = self.b.sint(32, 0);
        self.b.assign(Place::Local(k), zero);
        let (cond, body, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(cond);
        self.b.switch_to(cond);
        let kv = self.b.read(Place::Local(k), int);
        let n = self.b.sint(32, i64::from(sr.len()));
        let more = self.b.bin(BinOp::Lt, kv, n);
        self.b.branch(more, body, done);
        self.b.switch_to(body);
        // index = left + k * (left >= right ? -1 : 1)
        let at = |me: &mut Self, r: carc_ir::Range, kv: ValueId| {
            let l = me.b.sint(32, i64::from(r.left));
            if r.left >= r.right {
                me.b.bin(BinOp::Sub, l, kv)
            } else {
                me.b.bin(BinOp::Add, l, kv)
            }
        };
        let si = at(self, sr, kv);
        let di = at(self, dr, kv);
        let e = self.b.read(BodyBuilder::index(Place::Local(src), si), se);
        let e = self.fit(e, de);
        self.b.assign(BodyBuilder::index(Place::Local(dst), di), e);
        let one = self.b.sint(32, 1);
        let k1 = self.b.bin(BinOp::Add, kv, one);
        self.b.assign(Place::Local(k), k1);
        self.b.jump(cond);
        self.b.switch_to(done);
        self.b.read(Place::Local(dst), ty)
    }

    /// Width change (extending by the source sign), then sign/four-state reinterpretation.
    pub(crate) fn convert(&mut self, v: ValueId, ty: TypeId) -> ValueId {
        let Some(t) = self.b.types().bits_info(ty) else {
            return v;
        };
        let s = self.b.info(v);
        let mut v = v;
        if t.width > s.width {
            v = if s.signed {
                self.b.sext(v, t.width)
            } else {
                self.b.zext(v, t.width)
            };
        } else if t.width < s.width {
            v = self.b.trunc(v, t.width);
        }
        let i = self.b.info(v);
        if i.signed != t.signed || i.four_state != t.four_state {
            v = self.b.cast(v, t.signed, t.four_state);
        }
        v
    }

    /// A one-bit truth value of `v`.
    pub(crate) fn cond_bit(&mut self, v: ValueId) -> ValueId {
        let t = self.b.ty(v);
        if let carc_ir::Type::Real(_) = self.b.types().get(t).clone() {
            let z = self.b.konst(t, Const::Real(0.0));
            let bt = self.b.types().bits(1, false, false);
            return self.b.emit(bt, Op::RealBin(RealBinOp::Ne, v, z));
        }
        if matches!(self.b.types().get(t), carc_ir::Type::String) {
            // A string is its integral value (LRM 6.16, 11.4.11): false only when empty.
            let int = self.b.types().bits(32, true, false);
            let len = self.b.emit(int, Op::Str(carc_ir::StrOp::Len, vec![v]));
            return self.b.un(UnOp::RedOr, len);
        }
        if matches!(self.b.types().get(t), carc_ir::Type::Class(_)) {
            // A handle is true when it is not null.
            let null = self.b.konst(t, Const::Null);
            let bt = self.b.types().bits(1, false, false);
            return self.b.emit(
                bt,
                Op::HandleEq {
                    a: v,
                    b: null,
                    ne: true,
                },
            );
        }
        match self.b.types().bits_info(t) {
            Some(i) if i.width == 1 => v,
            Some(_) => self.b.un(UnOp::RedOr, v),
            None => v,
        }
    }

    /// Index expression as a signed 32-bit value (keeps x).
    pub(crate) fn idx32(&mut self, e: Expression<'d>) -> ValueId {
        if let Some(cv) = e.constant_value()
            && let Some(sv) = cv.as_integer()
            && !sv.has_unknown()
            && let Some(n) = sv.as_i64()
        {
            return self.b.sint(32, n);
        }
        let v = self.expr(e);
        let Some(i) = self.bi(v) else {
            self.unsup(e.source_range(), "non-integral index");
            return self.b.sint(32, 0);
        };
        let ty = self.b.types().bits(32, true, i.four_state);
        self.convert(v, ty)
    }

    pub(crate) fn const_i64(e: Expression<'d>) -> Option<i64> {
        let cv = e.constant_value()?;
        let sv = cv.as_integer()?;
        if sv.has_unknown() {
            return None;
        }
        sv.as_i64()
    }

    // ---- packed geometry --------------------------------------------------------------------

    /// `(left, right, element width)` of the outermost packed dimension of `t`.
    pub(crate) fn packed_dim(t: &Type<'d>) -> (i32, i32, u32) {
        let t = t.canonical();
        if t.is_packed_array() {
            let r = t.packed_array_range();
            let ew = t.element_type().map_or(1, |e| e.bit_width() as u32);
            (r.left, r.right, ew)
        } else {
            (t.bit_width() as i32 - 1, 0, 1)
        }
    }

    /// Zero-based bit offset of packed element `i` (a signed 32-bit value).
    fn elem_offset(&mut self, i: ValueId, left: i32, right: i32, ew: u32) -> ValueId {
        let r = self.b.sint(32, i64::from(right));
        let pos = if left >= right {
            self.b.bin(BinOp::Sub, i, r)
        } else {
            self.b.bin(BinOp::Sub, r, i)
        };
        if ew > 1 {
            let k = self.b.sint(32, i64::from(ew));
            self.b.bin(BinOp::Mul, pos, k)
        } else {
            pos
        }
    }

    /// Bit offset (lsb) and width of a packed select of `base_ty`; `None` after reporting.
    /// The value of `a[l:r]` of a fixed-size unpacked array with constant bounds: the selected
    /// elements copied, left to right, into a temporary of the slice type `ty` (LRM 7.4.6).
    /// `a == b` / `a != b` of two fixed-size unpacked arrays of integral or string elements
    /// (7.6, 11.4.5): the elements are compared in order and combined with `&&`. `None` when the
    /// operands are not such arrays of the same length.
    /// `v` of type `ty` rounded to single precision when `ty` is `shortreal` (LRM 6.12): the
    /// value is kept in a double, so each operation that produces a shortreal rounds.
    fn round_short(&mut self, v: ValueId, ty: TypeId, short: bool) -> ValueId {
        if short && matches!(self.b.types().get(ty), carc_ir::Type::Real(_)) {
            self.b.emit(ty, Op::RealUn(carc_ir::RealUnOp::ToShort, v))
        } else {
            v
        }
    }

    fn unpacked_compare(
        &mut self,
        a: ValueId,
        b: ValueId,
        ne: bool,
        ty: TypeId,
    ) -> Option<ValueId> {
        let (at, bt) = (self.b.ty(a), self.b.ty(b));
        let (ta, tb) = (
            self.b.types().get(at).clone(),
            self.b.types().get(bt).clone(),
        );
        // queues, dynamic and associative arrays, structs, and nested unpacked arrays: equal
        // shape and elements, at run time (LRM 11.4.5; the operands have equivalent types)
        let agg = |t: &carc_ir::Type| {
            matches!(
                t,
                carc_ir::Type::Queue { .. }
                    | carc_ir::Type::Dynamic { .. }
                    | carc_ir::Type::Assoc { .. }
                    | carc_ir::Type::Struct { .. }
            )
        };
        let nested = |me: &mut Self, t: &carc_ir::Type| match t {
            carc_ir::Type::Unpacked { elem, .. } => {
                !me.is_bits(*elem) && !matches!(me.b.types().get(*elem), carc_ir::Type::String)
            }
            _ => false,
        };
        if std::env::var_os("CARC_NO_QUEUE_EQ").is_none()
            && ((agg(&ta) || nested(self, &ta)) && (agg(&tb) || nested(self, &tb)))
        {
            let bit = self.b.types().bits(1, false, false);
            let eq = self.sys_emit(
                bit,
                carc_ir::SysFn::ArrEq,
                vec![carc_ir::Arg::Val(a), carc_ir::Arg::Val(b)],
            );
            let r = if ne { self.b.un(UnOp::LogNot, eq) } else { eq };
            return Some(self.convert(r, ty));
        }
        let (
            carc_ir::Type::Unpacked {
                elem: ea,
                range: ra,
            },
            carc_ir::Type::Unpacked {
                elem: eb,
                range: rb,
            },
        ) = (ta, tb)
        else {
            return None;
        };
        if ra.len() != rb.len() || ra.len() > 4096 {
            return None;
        }
        let strings = matches!(self.b.types().get(ea), carc_ir::Type::String)
            && matches!(self.b.types().get(eb), carc_ir::Type::String);
        if !strings && !(self.is_bits(ea) && self.is_bits(eb)) {
            return None;
        }
        let (la, lb) = (self.b.local("cmp_a", at), self.b.local("cmp_b", bt));
        self.b.write(Place::Local(la), a, WriteKind::Blocking);
        self.b.write(Place::Local(lb), b, WriteKind::Blocking);
        let bit = self.b.types().bits(1, false, false);
        let mut all: Option<ValueId> = None;
        for k in 0..i64::from(ra.len()) {
            let da = if ra.left >= ra.right { -k } else { k };
            let db = if rb.left >= rb.right { -k } else { k };
            let ia = self.b.sint(32, i64::from(ra.left) + da);
            let ib = self.b.sint(32, i64::from(rb.left) + db);
            let x = self.b.read(BodyBuilder::index(Place::Local(la), ia), ea);
            let y = self.b.read(BodyBuilder::index(Place::Local(lb), ib), eb);
            let eq = if strings {
                self.b.emit(bit, Op::Str(StrOp::Eq, vec![x, y]))
            } else {
                self.b.bin(BinOp::Eq, x, y)
            };
            all = Some(match all {
                None => eq,
                Some(acc) => self.b.bin(BinOp::LogAnd, acc, eq),
            });
        }
        let all = match all {
            Some(v) => v,
            None => self.b.uint(1, 1),
        };
        let r = if ne {
            self.b.un(UnOp::LogNot, all)
        } else {
            all
        };
        Some(self.convert(r, ty))
    }

    /// The constant `(first, last)` indices a range select picks out of an unpacked array whose
    /// declared range is `range`, in the written direction (`[a:b]`, `[b +: w]`, `[b -: w]`).
    fn slice_bounds(e: Expression<'d>, range: carc_ir::Range) -> Option<(i64, i64)> {
        let (lv, rv) = (e.range_left()?, e.range_right()?);
        let desc = range.left >= range.right;
        match e.range_selection_kind().unwrap_or(0) {
            0 => Some((Self::const_i64(lv)?, Self::const_i64(rv)?)),
            k => {
                let (base, w) = (Self::const_i64(lv)?, Self::const_i64(rv)?);
                Some(match (k, desc) {
                    (1, true) => (base + w - 1, base),
                    (1, false) => (base, base + w - 1),
                    (_, true) => (base, base - w + 1),
                    (_, false) => (base - w + 1, base),
                })
            }
        }
    }

    /// `arr_b[5:3] = arr_a[2:0];` of fixed-size unpacked arrays: element by element, the value
    /// first (the two sides may overlap).
    fn unpacked_slice_assign(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
        nb: bool,
    ) -> Option<ValueId> {
        if lhs.kind() != EK::RangeSelect {
            return None;
        }
        let base = lhs.select_value()?;
        if !base.expr_type()?.canonical().is_unpacked_array() {
            return None;
        }
        let (bp, bty) = self.place(base)?;
        let carc_ir::Type::Unpacked { elem, range } = self.b.types().get(bty).clone() else {
            return None;
        };
        let (a, b) = Self::slice_bounds(lhs, range)?;
        let n = a.abs_diff(b) + 1;
        let v = self.expr(rhs);
        let vt = self.b.ty(v);
        let carc_ir::Type::Unpacked { range: rr, .. } = self.b.types().get(vt).clone() else {
            return None;
        };
        if u64::from(rr.len()) != n {
            return None;
        }
        let tmp = self.b.local("slice_src", vt);
        self.b.write(Place::Local(tmp), v, WriteKind::Blocking);
        let (da, dr) = (
            if a >= b { -1 } else { 1 },
            if rr.left >= rr.right { -1 } else { 1 },
        );
        for k in 0..n as i64 {
            let si = self.b.sint(32, i64::from(rr.left) + k * dr);
            let x = self.b.read(BodyBuilder::index(Place::Local(tmp), si), elem);
            let di = self.b.sint(32, a + k * da);
            let kind = if nb {
                WriteKind::NonBlocking { delay: None }
            } else {
                WriteKind::Blocking
            };
            self.b.write(BodyBuilder::index(bp.clone(), di), x, kind);
        }
        Some(v)
    }

    /// `q[a:b]` of a queue or dynamic array (7.10.1): a new queue of the elements `a..b`, clamped
    /// to the array; `$` in the bounds is the last index.
    fn queue_slice(
        &mut self,
        e: Expression<'d>,
        base: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        if e.range_selection_kind().unwrap_or(0) != 0 {
            return None;
        }
        let (bp, bty) = self.place(base)?;
        if !matches!(
            self.b.types().get(bty),
            carc_ir::Type::Queue { .. } | carc_ir::Type::Dynamic { .. }
        ) {
            return None;
        }
        let (lv, rv) = (e.range_left()?, e.range_right()?);
        let int = self.b.types().bits(32, true, false);
        self.queue_stack.push(bp.clone());
        let (lo, hi) = (self.expr(lv), self.expr(rv));
        self.queue_stack.pop();
        // An x/z bit in either bound gives the empty queue (LRM 7.10.1): bounds 1 > 0.
        let mut unk: Option<ValueId> = None;
        for v in [lo, hi] {
            if self.b.info(v).four_state {
                let r = self.b.un(UnOp::RedXor, v);
                let (z, o) = (self.b.uint(1, 0), self.b.uint(1, 1));
                let k0 = self.b.bin(BinOp::CaseEq, r, z);
                let k1 = self.b.bin(BinOp::CaseEq, r, o);
                let known = self.b.bin(BinOp::LogOr, k0, k1);
                let u = self.b.un(UnOp::LogNot, known);
                unk = Some(match unk {
                    None => u,
                    Some(a) => self.b.bin(BinOp::LogOr, a, u),
                });
            }
        }
        let (mut lo, mut hi) = (self.convert(lo, int), self.convert(hi, int));
        if let Some(u) = unk {
            let (one, zero) = (self.b.sint(32, 1), self.b.sint(32, 0));
            lo = self.b.mux(u, one, lo);
            hi = self.b.mux(u, zero, hi);
        }
        self.set_loc(e.source_range());
        Some(self.b.emit(
            ty,
            Op::Agg {
                op: carc_ir::AggOp::Slice,
                target: bp,
                args: vec![lo, hi],
                with: None,
            },
        ))
    }

    fn unpacked_slice(
        &mut self,
        e: Expression<'d>,
        base: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let carc_ir::Type::Unpacked { elem, range } = self.b.types().get(ty).clone() else {
            return None;
        };
        let (bp, bty) = self.place(base)?;
        let carc_ir::Type::Unpacked { range: brange, .. } = self.b.types().get(bty).clone() else {
            return None;
        };
        let sp = e.source_range();
        // `a[i +: 2]` with a run-time position: the width is constant, the first element's index
        // is `i` plus a constant (LRM 7.4.3).
        let dynamic = match Self::slice_bounds(e, brange) {
            Some(_) => None,
            None => {
                let kind = e.range_selection_kind().unwrap_or(0);
                let w = Self::const_i64(e.range_right()?)?;
                let desc = brange.left >= brange.right;
                let off = match (kind, desc) {
                    (1, true) | (2, false) => {
                        if kind == 1 {
                            w - 1
                        } else {
                            1 - w
                        }
                    }
                    _ => 0,
                };
                if kind == 0 || w < 1 {
                    return None;
                }
                let int = self.b.types().bits(32, true, false);
                let bv = self.expr(e.range_left()?);
                let bv = self.convert(bv, int);
                Some((bv, off, w))
            }
        };
        let desc = brange.left >= brange.right;
        let (a, b) = match &dynamic {
            None => Self::slice_bounds(e, brange)?,
            Some((_, _, w)) => (0, if desc { 1 - w } else { w - 1 }),
        };
        if u64::from(range.len()) != a.abs_diff(b) + 1 {
            return None;
        }
        self.set_loc(sp);
        let tmp = self.b.local("slice", ty);
        let (step, tstep) = (
            if desc { -1 } else { 1 },
            if range.left >= range.right { -1 } else { 1 },
        );
        for k in 0..i64::from(range.len()) {
            let si = match &dynamic {
                None => self.b.sint(32, a + k * step),
                Some((bv, off, _)) => {
                    let c = self.b.sint(32, off + k * step);
                    self.b.bin(BinOp::Add, *bv, c)
                }
            };
            let v = self.b.read(BodyBuilder::index(bp.clone(), si), elem);
            let ti = self.b.sint(32, i64::from(range.left) + k * tstep);
            self.b.assign(BodyBuilder::index(Place::Local(tmp), ti), v);
        }
        Some(self.b.read(Place::Local(tmp), ty))
    }

    fn select_geometry(&mut self, e: Expression<'d>, base_ty: &Type<'d>) -> Option<(ValueId, u32)> {
        let (l, r, ew) = Self::packed_dim(base_ty);
        let desc = l >= r;
        match e.kind() {
            EK::ElementSelect => {
                let sel = e.selector()?;
                let i = self.idx32(sel);
                Some((self.elem_offset(i, l, r, ew), ew))
            }
            EK::RangeSelect => {
                let width = e.expr_type()?.bit_width() as u32;
                let kind = e.range_selection_kind().unwrap_or(0);
                let (lv, rv) = (e.range_left()?, e.range_right()?);
                match kind {
                    0 => {
                        let (Some(a), Some(b)) = (Self::const_i64(lv), Self::const_i64(rv)) else {
                            self.unsup(e.source_range(), "non-constant range select");
                            return None;
                        };
                        let pos = |i: i64| -> i64 {
                            (if desc {
                                i - i64::from(r)
                            } else {
                                i64::from(r) - i
                            }) * i64::from(ew)
                        };
                        let lsb = pos(a).min(pos(b));
                        Some((self.b.sint(32, lsb), width))
                    }
                    k => {
                        let Some(w) = Self::const_i64(rv) else {
                            self.unsup(e.source_range(), "non-constant indexed part-select width");
                            return None;
                        };
                        let base = self.idx32(lv);
                        // Lowest selected index, as a value.
                        let lo = match (k, desc) {
                            (1, true) => base,
                            (1, false) => {
                                let c = self.b.sint(32, w - 1);
                                self.b.bin(BinOp::Add, base, c)
                            }
                            (_, true) => {
                                let c = self.b.sint(32, w - 1);
                                self.b.bin(BinOp::Sub, base, c)
                            }
                            (_, false) => base,
                        };
                        // `lo` is the index whose position is the lowest bit: descending dims count
                        // from `right` upwards; ascending ones from `right` downwards.
                        let off = if desc {
                            self.elem_offset(lo, l, r, ew)
                        } else {
                            // ascending: highest index has the lowest offset
                            let hi = match k {
                                1 => {
                                    let c = self.b.sint(32, w - 1);
                                    self.b.bin(BinOp::Add, base, c)
                                }
                                _ => base,
                            };
                            self.elem_offset(hi, l, r, ew)
                        };
                        Some((off, width))
                    }
                }
            }
            _ => None,
        }
    }

    // ---- places -------------------------------------------------------------------------------

    fn var_ty(&self, v: VarId) -> TypeId {
        self.cx.info().var_ty[v.index()]
    }

    /// The place of a variable named through a hierarchical path (`u.x`, `ifc.sig`).
    pub(crate) fn hier_place(
        &mut self,
        sym: Symbol<'d>,
        span: SourceSpan,
    ) -> Option<(Place, TypeId)> {
        self.hier_place_in(sym, span, None)
    }

    /// The instance (index), its definition and the variable name a hierarchical name designates.
    pub(crate) fn hier_target(
        &mut self,
        sym: Symbol<'d>,
        span: SourceSpan,
        owner: Option<usize>,
    ) -> Option<(usize, usize, String)> {
        let mut cur = sym.parent();
        let body = loop {
            match cur {
                Some(s) if s.kind() == YK::InstanceBody => break s,
                Some(s) => cur = s.parent(),
                None => {
                    self.unsup(span, &format!("hierarchical reference to '{}'", sym.name()));
                    return None;
                }
            }
        };
        let t = owner.or_else(|| {
            body.instance_body_parent_instance()
                .and_then(|i| self.cx.tree.by_sym.get(&i.id()).copied())
        });
        let mut ms = Vec::new();
        crate::defs::flatten(body, "", &mut ms);
        let name = ms
            .iter()
            .find(|(m, _)| m.id() == sym.id())
            .map(|(m, pre)| format!("{pre}{}", m.name()))
            .or_else(|| crate::defs::scope_key(sym, body));
        let (Some(t), Some(name)) = (t, name) else {
            self.unsup(span, &format!("hierarchical reference to '{}'", sym.name()));
            return None;
        };
        Some((t, self.cx.tree.def[t], name))
    }

    /// [`Cx::hier_place`] with the owning instance given (`Some`) instead of taken from the
    /// symbol's body: a member reached through a `virtual` interface handle belongs to the
    /// handle type's own body, not to an instance of the tree.
    fn hier_place_in(
        &mut self,
        sym: Symbol<'d>,
        span: SourceSpan,
        owner: Option<usize>,
    ) -> Option<(Place, TypeId)> {
        let mut sym = sym;
        if sym.kind() == YK::ModportPort {
            sym = match sym.modport_port_internal_symbol() {
                Some(s) => s,
                // `modport m(input .a(sig_a))`: the port is named by an explicit expression.
                None => sym
                    .modport_port_explicit_connection()?
                    .referenced_symbol()?,
            };
        }
        if let Some(&v) = self.cx.info().iface_var_of.get(&sym.id()) {
            return Some((Place::Var(v), self.var_ty(v)));
        }
        let (t, tdef, name) = self.hier_target(sym, span, owner)?;
        let Some(&v) = self.cx.all[tdef].var_by_name.get(&name) else {
            self.unsup(span, &format!("hierarchical reference to '{}'", sym.name()));
            return None;
        };
        let ty = self.cx.all[tdef].var_ty[v.index()];
        let from = self.cx.info().rep_inst;
        // Class code runs in no instance: its names are absolute.
        if self.cx.in_class {
            let Some(path) = self.cx.tree.abs_path(t) else {
                self.unsup(span, &format!("hierarchical reference to '{}'", sym.name()));
                return None;
            };
            return Some((Place::Hier(path, v), ty));
        }
        if t == from {
            return Some((Place::Var(v), ty));
        }
        let Some(path) = self.cx.tree.rel_path(from, t) else {
            self.unsup(span, &format!("hierarchical reference to '{}'", sym.name()));
            return None;
        };
        Some((Place::Hier(path, v), ty))
    }

    /// A whole variable of this instance (or of a child, through a hierarchical name) of exactly
    /// type `ty`, or a constant bit or part select of a packed variable that is as wide as the
    /// port, for an inout/ref port alias.
    pub(crate) fn alias_target(
        &mut self,
        e: Expression<'d>,
        ty: TypeId,
    ) -> Option<carc_ir::HierPlace> {
        let e = if e.kind() == EK::Assignment {
            *e.operands().first()?
        } else {
            e
        };
        if matches!(e.kind(), EK::ElementSelect | EK::RangeSelect) {
            let base = e.select_value()?;
            let bt = base.expr_type()?;
            if !bt.canonical().is_integral() || bt.canonical().is_unpacked_array() {
                return None;
            }
            let (l, r, ew) = Self::packed_dim(&bt);
            let desc = l >= r;
            let pos = |i: i64| -> i64 {
                (if desc {
                    i - i64::from(r)
                } else {
                    i64::from(r) - i
                }) * i64::from(ew)
            };
            let (lsb, w) = match e.kind() {
                EK::ElementSelect => (pos(Self::const_i64(e.selector()?)?), ew),
                _ if e.range_selection_kind().unwrap_or(0) == 0 => {
                    let (a, b) = (
                        Self::const_i64(e.range_left()?)?,
                        Self::const_i64(e.range_right()?)?,
                    );
                    (pos(a).min(pos(b)), e.expr_type()?.bit_width() as u32)
                }
                _ => return None,
            };
            let pw = self.b.types().bits_info(ty)?.width;
            let whole = bt.bit_width() as u32;
            if lsb < 0 || pw != w || i64::from(whole) < lsb + i64::from(w) {
                return None;
            }
            let (mut hp, vty) = self.alias_whole(base)?;
            if w == whole {
                // the whole variable, written as a select of all its bits
                return (vty == ty).then_some(hp);
            }
            hp.sel = Some((lsb as u32, w));
            return Some(hp);
        }
        let (hp, vty) = self.alias_whole(e)?;
        (vty == ty).then_some(hp)
    }

    /// Is output port `port` (of the child with `cinfo`) a four-state `wire` net that the
    /// connection `e` merges with a whole four-state `wire` of this definition? Only Z-carrying
    /// nets are merged: an alias leaves the static schedule, and a net that cannot carry Z or a
    /// strength gains nothing from it.
    pub(crate) fn collapses_output_net(
        &mut self,
        cinfo: &crate::defs::DefInfo<'d>,
        port: VarId,
        e: Expression<'d>,
        pty: TypeId,
        def: &carc_ir::Definition,
    ) -> bool {
        if !self.cx.mode.nets4 || !cinfo.wire_ports.contains(&port) {
            return false;
        }
        if !self.b.types().bits_info(pty).is_some_and(|i| i.four_state) {
            return false;
        }
        let Some(t) = self.alias_target(e, pty) else {
            return false;
        };
        t.sel.is_none()
            && t.path == carc_ir::HierPath::here()
            && (matches!(
                def.vars[t.var].kind,
                carc_ir::VarKind::Net {
                    resolution: carc_ir::Resolution::Wire,
                    ..
                }
            ) || self.cx.info().wire_ports.contains(&t.var))
    }

    /// The variable `e` names (this instance's own, or another's through a path) and its type.
    fn alias_whole(&mut self, e: Expression<'d>) -> Option<(carc_ir::HierPlace, TypeId)> {
        if e.kind() == EK::HierarchicalValue {
            // `.io(ifc.data)`: the variable of another instance, named through a path.
            let (place, pty) = self.hier_place(e.referenced_symbol()?, e.source_range())?;
            return match place {
                Place::Hier(path, var) => Some((
                    carc_ir::HierPlace {
                        path,
                        var,
                        sel: None,
                    },
                    pty,
                )),
                Place::Var(var) => Some((
                    carc_ir::HierPlace {
                        path: carc_ir::HierPath::here(),
                        var,
                        sel: None,
                    },
                    pty,
                )),
                _ => None,
            };
        }
        if e.kind() != EK::NamedValue {
            return None;
        }
        let v = *self.cx.info().var_of.get(&e.referenced_symbol()?.id())?;
        Some((
            carc_ir::HierPlace {
                path: carc_ir::HierPath::here(),
                var: v,
                sel: None,
            },
            self.var_ty(v),
        ))
    }

    /// The place of a named symbol and its type.
    pub(crate) fn sym_place(
        &mut self,
        sym: Symbol<'d>,
        span: SourceSpan,
    ) -> Option<(Place, TypeId)> {
        let id = sym.id();
        if let Some((p, t)) = self.ref_alias.get(&id) {
            return Some((p.clone(), *t));
        }
        if self.cx.in_class {
            let hit = self
                .cx
                .all
                .iter()
                .enumerate()
                .find_map(|(d, i)| i.var_of.get(&id).map(|v| (d, *v)));
            if let Some((d, v)) = hit {
                return self.class_module_var(d, v, sym.name(), span);
            }
        } else if let Some(&v) = self.cx.info().var_of.get(&id) {
            let ty = self.var_ty(v);
            if self.sampled && !self.live_sampled {
                return Some((Place::Var(self.cx.shadow_of(v)), ty));
            }
            return Some((Place::Var(v), ty));
        }
        if let Some(&(h, cty, vty)) = self.boxes.get(&id) {
            let hv = self.b.read(Place::Local(h), cty);
            return Some((
                Place::ClassField(hv, carc_ir::id::<carc_ir::FieldId>(0)),
                vty,
            ));
        }
        if let Some(&(l, t)) = self.locals.get(&id) {
            return Some((Place::Local(l), t));
        }
        if let Some(&(p, v, t)) = self.cx.pkgs.vars.get(&id) {
            return Some((Place::Pkg(p, v), t));
        }
        if self.cx.pkgs.bad.contains(&id) {
            self.unsup(
                span,
                &format!("package variable '{}' of this type", sym.name()),
            );
            return None;
        }
        if sym.kind() == YK::ClassProperty
            && self.rand_empty_with
            && self
                .rand_recv
                .as_ref()
                .is_some_and(|(_, chain)| sym.parent().is_some_and(|p| chain.contains(&p.id())))
            && !self.span_is_local_qualified(span)
            && let Some(found) = self.caller_scope_lookup(sym.name())
            && found.id() != id
        {
            // 18.7.1: a name of a `with ()` block is the caller's, even when the object has a
            // member of that name
            let saved = self.rand_recv.take();
            let r = self.sym_place(found, span);
            self.rand_recv = saved;
            return r;
        }
        if sym.kind() == YK::ClassProperty || self.cx.classes.stat.contains_key(&id) {
            let recv = self
                .rand_recv
                .as_ref()
                .filter(|(_, chain)| sym.parent().is_some_and(|p| chain.contains(&p.id())))
                // 18.7.1: `local::name` names the caller's member even when the randomized
                // object has one of that name
                .filter(|_| !self.span_is_local_qualified(span))
                .map(|(h, _)| *h);
            let this = if self.cx.classes.stat.contains_key(&id) {
                None
            } else if recv.is_some() {
                recv
            } else {
                Some(self.this_value(span)?)
            };
            let r = self.property_place(this, id);
            if r.is_none() {
                self.unsup(
                    span,
                    &format!("class property '{}' of this type", sym.name()),
                );
            }
            return r;
        }
        match sym.kind() {
            // An upward name (23.8: a nested module or program naming a variable of an enclosing
            // module): the variable of another instance, reached like a hierarchical name.
            YK::Variable | YK::Net if !self.cx.in_class && self.is_other_instance_var(sym) => {
                self.hier_place(sym, span)
            }
            YK::Variable | YK::FormalArgument | YK::Net | YK::Iterator => {
                let Some(dt) = sym.declared_type().or_else(|| sym.value_type()) else {
                    self.unsup(span, "symbol without a type");
                    return None;
                };
                let ty = match self.lty(&dt) {
                    Ok(t) => t,
                    Err(m) => {
                        self.unsup(span, &m);
                        return None;
                    }
                };
                let l = self.b.local(sym.name(), ty);
                self.locals.insert(id, (l, ty));
                Some((Place::Local(l), ty))
            }
            // A parameter of an unpacked or aggregate type selected at run time
            // (`PartInfo[k].offset` with a loop `k`, OpenTitan): a temporary holding its value.
            YK::Parameter | YK::Specparam => {
                let (Some(t), Some(cv)) = (sym.value_type(), sym.constant_value()) else {
                    self.unsup(span, &format!("reference to parameter '{}'", sym.name()));
                    return None;
                };
                let (Ok(ty), Some(c)) = (self.lty(&t), const_of(&cv, &t)) else {
                    self.unsup(span, &format!("parameter '{}' of this type", sym.name()));
                    return None;
                };
                self.set_loc(span);
                let l = self.b.local(sym.name(), ty);
                let v = self.b.konst(ty, c);
                self.b.assign(Place::Local(l), v);
                Some((Place::Local(l), ty))
            }
            k => {
                self.unsup(span, &format!("reference to {k:?} '{}'", sym.name()));
                None
            }
        }
    }

    /// Is `sym` declared in the body of an instance other than the one being lowered?
    fn is_other_instance_var(&self, sym: Symbol<'d>) -> bool {
        let mut cur = sym.parent();
        while let Some(s) = cur {
            if s.kind() == YK::InstanceBody {
                let t = s
                    .instance_body_parent_instance()
                    .and_then(|i| self.cx.tree.by_sym.get(&i.id()).copied());
                return t.is_some_and(|t| t != self.cx.info().rep_inst);
            }
            cur = s.parent();
        }
        false
    }

    /// A variable of module definition `d` used by a class declared in that module: the one
    /// instance of `d`, by its path from the top (a class object does not know which instance
    /// made it, so a module with several instances is not supported).
    fn class_module_var(
        &mut self,
        d: usize,
        v: carc_ir::VarId,
        name: &str,
        span: SourceSpan,
    ) -> Option<(Place, TypeId)> {
        let tree = self.cx.tree;
        let insts: Vec<usize> = (0..tree.def.len()).filter(|&i| tree.def[i] == d).collect();
        let [inst] = insts[..] else {
            self.unsup(
                span,
                &format!("class method using variable '{name}' of a module with several instances"),
            );
            return None;
        };
        let path = tree.abs_path(inst)?;
        Some((Place::Hier(path, v), self.cx.all[d].var_ty[v.index()]))
    }

    /// The storage place designated by an lvalue expression.
    pub(crate) fn place(&mut self, e: Expression<'d>) -> Option<(Place, TypeId)> {
        match e.kind() {
            EK::NamedValue => {
                let Some(sym) = e.referenced_symbol() else {
                    self.unsup(e.source_range(), "unresolved name");
                    return None;
                };
                self.sym_place(sym, e.source_range())
            }
            EK::HierarchicalValue => {
                let Some(sym) = e.referenced_symbol() else {
                    self.unsup(e.source_range(), "unresolved hierarchical name");
                    return None;
                };
                self.hier_place(sym, e.source_range())
            }
            EK::ArbitrarySymbol
                if e.referenced_symbol()
                    .is_some_and(|s| s.kind() == YK::ClockingBlock) =>
            {
                // `@(cb)`: the block's event variable.
                let csym = e.referenced_symbol()?;
                let id = csym.id();
                let Some(v) = self
                    .cx
                    .info()
                    .clocking
                    .iter()
                    .find(|c| c.sym.id() == id)
                    .map(|c| c.event)
                else {
                    // `@(inst.cb)`: the block belongs to another instance (14.9).
                    return self.hier_place(csym, e.source_range());
                };
                let ty = self.cx.info().var_ty[v.index()];
                Some((Place::Var(v), ty))
            }
            EK::Assignment => self.place(*e.operands().first()?),
            EK::Conversion => self.place(e.conversion_operand()?),
            EK::LValueReference => {
                let (p, t, _) = self.lv_stack.last()?.clone();
                Some((p, t))
            }
            EK::ElementSelect => {
                let base = e.select_value()?;
                let bt = base.expr_type()?;
                if bt.canonical().is_unpacked_array() {
                    let clamp = self.clamp_mid;
                    let (bp, bty) = self.place(base)?;
                    let (carc_ir::Type::Unpacked { elem, .. }
                    | carc_ir::Type::Dynamic { elem }
                    | carc_ir::Type::Queue { elem, .. }
                    | carc_ir::Type::Assoc { elem, .. }) = self.b.types().get(bty).clone()
                    else {
                        self.unsup(e.source_range(), "select of a non-array");
                        return None;
                    };
                    let sel = e.selector()?;
                    self.clamp_mid = false;
                    let is_queue = matches!(self.b.types().get(bty), carc_ir::Type::Queue { .. });
                    if is_queue {
                        self.queue_stack.push(bp.clone());
                    }
                    let mut i = self.expr(sel);
                    if is_queue {
                        self.queue_stack.pop();
                    }
                    self.clamp_mid = clamp;
                    if clamp
                        && let carc_ir::Type::Unpacked { range, .. } =
                            self.b.types().get(bty).clone()
                        && matches!(self.b.types().get(elem), carc_ir::Type::Unpacked { .. })
                        && let Some(info) = self.bi(i)
                    {
                        let ity = self.b.types().bits(32, true, info.four_state);
                        let iv = self.convert(i, ity);
                        let (lo, hi) = (
                            i64::from(range.left.min(range.right)),
                            i64::from(range.left.max(range.right)),
                        );
                        let (lo, hi) = (self.b.sint(32, lo), self.b.sint(32, hi));
                        let a = self.b.bin(BinOp::Ge, iv, lo);
                        let c = self.b.bin(BinOp::Le, iv, hi);
                        let ok = self.b.bin(BinOp::LogAnd, a, c);
                        let one = self.b.uint(1, 1);
                        let ok = self.b.bin(BinOp::CaseEq, ok, one);
                        let first = self.b.sint(32, i64::from(range.left));
                        i = self.b.mux(ok, iv, first);
                    }
                    Some((BodyBuilder::index(bp, i), elem))
                } else if bt.canonical().is_integral() {
                    let (bp, bty) = self.place(base)?;
                    let (lsb, w) = self.select_geometry(e, &bt)?;
                    let fs = self.b.types().bits_info(bty).is_some_and(|i| i.four_state);
                    let ty = self.b.types().bits(w, false, fs);
                    Some((BodyBuilder::slice(bp, lsb, w, SliceDir::Fixed), ty))
                } else {
                    self.unsup(e.source_range(), "element select of this type");
                    None
                }
            }
            EK::RangeSelect => {
                let base = e.select_value()?;
                let bt = base.expr_type()?;
                if !bt.canonical().is_integral() {
                    self.unsup(e.source_range(), "range select of this type");
                    return None;
                }
                let (bp, bty) = self.place(base)?;
                let (lsb, w) = self.select_geometry(e, &bt)?;
                let fs = self.b.types().bits_info(bty).is_some_and(|i| i.four_state);
                let ty = self.b.types().bits(w, false, fs);
                Some((BodyBuilder::slice(bp, lsb, w, SliceDir::Fixed), ty))
            }
            EK::MemberAccess => {
                let base = e.operands().first().copied().or_else(|| e.operand())?;
                let bt = base.expr_type()?;
                let f = e.member_symbol()?;
                if bt.canonical().is_virtual_interface() {
                    return self.vif_member(e, base, f, e.source_range());
                }
                if bt.canonical().is_tagged_union() || self.is_payload_union(&bt) {
                    return self.tagged_member_place(e, base, f);
                }
                if bt.canonical().is_class() {
                    let h = if self.cx.classes.stat.contains_key(&f.id()) {
                        None
                    } else {
                        Some(self.expr(base))
                    };
                    let r = self.property_place(h, f.id());
                    if r.is_none() {
                        self.unsup(
                            e.source_range(),
                            &format!("class member '{}' of this kind", f.name()),
                        );
                    }
                    return r;
                }
                if !((bt.canonical().is_struct() || bt.canonical().is_union())
                    && bt.canonical().is_integral())
                {
                    let (bp, bty) = self.place(base)?;
                    return self.field_place(bp, bty, f.name(), e.source_range());
                }
                let (bp, bty) = self.place(base)?;
                let w = e.expr_type()?.bit_width() as u32;
                let lsb = self.b.sint(32, f.field_bit_offset() as i64);
                let fs = self.b.types().bits_info(bty).is_some_and(|i| i.four_state);
                let ty = self.b.types().bits(w, false, fs);
                Some((BodyBuilder::slice(bp, lsb, w, SliceDir::Fixed), ty))
            }
            EK::Concatenation => {
                let mut ps = Vec::new();
                let mut total = 0u32;
                let mut fs = false;
                for o in e.operands() {
                    let (p, t) = self.place(o)?;
                    let i = self.b.types().bits_info(t)?;
                    total += i.width;
                    fs |= i.four_state;
                    // A nested concatenation splices in (most significant part first).
                    match p {
                        Place::Concat(inner) => ps.extend(inner),
                        p => ps.push(p),
                    }
                }
                let ty = self.b.types().bits(total, false, fs);
                Some((Place::Concat(ps), ty))
            }
            _ if e.expr_type().is_some_and(|t| !t.canonical().is_integral()) => {
                // A value without storage (call result, pattern, `?:`): spill it to a temporary
                // so selects and member accesses can address into it.
                let ty = self.expr_ty(e)?;
                let v = self.expr(e);
                Some((self.spill(v, ty), ty))
            }
            k => {
                self.unsup(e.source_range(), &format!("{k:?} as an assignment target"));
                None
            }
        }
    }

    /// The instances a `virtual` interface handle can designate for a member `f` of its type:
    /// every instance of the interface's definition.
    fn vif_candidates(&self, f: Symbol<'d>) -> Vec<usize> {
        let mut cur = f.parent();
        while let Some(s) = cur {
            if s.kind() == YK::InstanceBody {
                let name = s
                    .instance_body_parent_instance()
                    .and_then(|i| i.instance_definition())
                    .map(|d| d.name().to_string());
                return name
                    .and_then(|n| self.cx.tree.by_defname.get(&n).cloned())
                    .unwrap_or_default();
            }
            cur = s.parent();
        }
        Vec::new()
    }

    /// For a member `f` reached through the virtual interface value `base` in expression
    /// `whole` (`vif.x`, `vif.f()`), the instance of `f`'s definition that each handle
    /// designates (entry `k` for handle `k + 1`). slang folds a path through sub-interfaces into
    /// the member (`vif.a.f()` calls `f` with receiver `vif`; the `a` is only in the source), so
    /// each instance of the receiver's interface is followed down by the names written between
    /// the receiver and the member.
    fn vif_targets(
        &mut self,
        whole: Expression<'d>,
        base: Expression<'d>,
        f: Symbol<'d>,
    ) -> Result<Vec<usize>, String> {
        let tree = self.cx.tree;
        let inner = self.vif_candidates(f);
        let recv = base
            .expr_type()
            .and_then(|t| vif_type_def(&t.canonical()))
            .ok_or("virtual interface of unknown type")?;
        let Some(outer) = tree.by_defname.get(&recv).cloned() else {
            return Err(format!("virtual interface '{recv}' with no instance"));
        };
        if inner.first().is_some_and(|i| outer.contains(i)) {
            return Ok(inner);
        }
        let names = self
            .vif_path_names(whole, base)
            .ok_or_else(|| format!("path to '{}' through a virtual interface", f.name()))?;
        outer
            .iter()
            .map(|&o| {
                names.iter().try_fold(o, |at, n| {
                    tree.children[at]
                        .iter()
                        .copied()
                        .find(|&c| &tree.name[c] == n)
                        .ok_or_else(|| format!("no instance '{n}' inside an instance of '{recv}'"))
                })
            })
            .collect()
    }

    /// The instance names written between the receiver `base` and the member in `whole`
    /// (`a`, `m` for `vif.m.a.f()`), read from the source text.
    fn vif_path_names(&self, whole: Expression<'d>, base: Expression<'d>) -> Option<Vec<String>> {
        let text = |e: Expression<'d>| {
            self.cx.design.syntax_trees().iter().find_map(|t| {
                e.syntax(t).map(|n| {
                    strip_comments(&n.text())
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect::<String>()
                })
            })
        };
        // slang synthesizes the receiver of `vif.a.f()` (no syntax): a plain name then.
        let recv = text(base).or_else(|| {
            (base.kind() == EK::NamedValue)
                .then(|| base.referenced_symbol().map(|s| s.name().to_string()))
                .flatten()
        });
        let (all, recv) = (text(whole)?, recv?);
        let callee = all.split('(').next()?;
        let rest = callee.strip_prefix(recv.as_str())?.strip_prefix('.')?;
        let mut parts: Vec<String> = rest.split('.').map(str::to_string).collect();
        parts.pop()?;
        parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .then_some(parts)
    }

    /// `vif.member` of a handle that can designate several instances (and that `vif_target`
    /// cannot narrow): the handle value and, for every instance of the interface's definition,
    /// the member's place there. Handle `k + 1` designates candidate `k`.
    pub(crate) fn vif_multi(&mut self, e: Expression<'d>) -> Option<VifMulti> {
        if e.kind() != EK::MemberAccess {
            return None;
        }
        let base = e.operands().first().copied().or_else(|| e.operand())?;
        if !base.expr_type()?.canonical().is_virtual_interface() {
            return None;
        }
        let f = e.member_symbol()?;
        if self.vif_target(base).is_some() {
            return None;
        }
        let cands = self.vif_targets(e, base, f).ok()?;
        if cands.len() < 2 {
            return None;
        }
        let sp = e.source_range();
        let mut places = Vec::new();
        for t in cands {
            places.push(self.hier_place_in(f, sp, Some(t))?);
        }
        let h = self.expr(base);
        Some(VifMulti { handle: h, places })
    }

    /// For a clockvar `sym` named through a virtual interface handle (`vif.cb.x`): the handle value
    /// (`None` when the handle's one possible instance is known) and the instances (in handle
    /// order) the clockvar may belong to; `None` when `lhs` is not such a reference.
    pub(crate) fn vif_clockvar_owners(
        &mut self,
        lhs: Expression<'d>,
        sym: Symbol<'d>,
    ) -> Option<(Option<ValueId>, Vec<usize>)> {
        if lhs.kind() != EK::MemberAccess {
            return None;
        }
        let base = lhs.operands().first().copied().or_else(|| lhs.operand())?;
        if !base.expr_type()?.canonical().is_virtual_interface() {
            return None;
        }
        let cands = self.vif_targets(lhs, base, sym).ok()?;
        if let Some(o) = self.vif_target(base)
            && let Some(t) = self.vif_narrow(lhs, base, sym, o)
        {
            return Some((None, vec![t]));
        }
        let h = self.expr(base);
        Some((Some(h), cands))
    }

    /// `vif.sub` for an interface instance `sub` inside the interface `vif` designates: the
    /// handle of that inner instance (its position among the instances of its definition, plus
    /// one), chosen by `vif`'s own handle; 0 (null) for a null `vif`.
    fn vif_sub_handle(
        &mut self,
        base: Expression<'d>,
        sub: Symbol<'d>,
        ty: TypeId,
        sp: SourceSpan,
    ) -> ValueId {
        let tree = self.cx.tree;
        let inner: Vec<usize> = sub
            .instance_definition()
            .and_then(|d| tree.by_defname.get(d.name()).cloned())
            .unwrap_or_default();
        let outer = self.vif_candidates(sub);
        let mut pairs = Vec::new();
        for (k, &o) in outer.iter().enumerate() {
            let child = tree.children[o]
                .iter()
                .copied()
                .find(|&c| tree.name[c] == sub.name());
            match child.and_then(|c| inner.iter().position(|&x| x == c)) {
                Some(j) => pairs.push((k as u64 + 1, j as u64 + 1)),
                None => {
                    self.unsup(
                        sp,
                        &format!(
                            "virtual interface member '{}' (an instance array?)",
                            sub.name()
                        ),
                    );
                    return self.poison(ty);
                }
            }
        }
        let h = self.expr(base);
        self.set_loc(sp);
        let mut acc = self.b.konst(ty, Const::uint(32, 0));
        for (outer_h, inner_h) in pairs.into_iter().rev() {
            let id = self.b.uint(32, outer_h);
            let eq = self.b.bin(BinOp::Eq, h, id);
            let r = self.b.konst(ty, Const::uint(32, inner_h));
            acc = self.b.mux(eq, r, acc);
        }
        acc
    }

    /// The instance of member `f`'s definition reached from receiver instance `o`.
    fn vif_narrow(
        &mut self,
        whole: Expression<'d>,
        base: Expression<'d>,
        f: Symbol<'d>,
        o: usize,
    ) -> Option<usize> {
        let recv = vif_type_def(&base.expr_type()?.canonical())?;
        let outer = self.cx.tree.by_defname.get(&recv)?;
        let k = outer.iter().position(|&x| x == o)?;
        self.vif_targets(whole, base, f).ok()?.get(k).copied()
    }

    /// Read of a multi-candidate virtual interface member: a mux chain over the handle.
    fn vif_multi_read(&mut self, m: &VifMulti) -> ValueId {
        let (_, pty) = m.places[0].clone();
        let mut acc = self.poison(pty);
        for (k, (p, _)) in m.places.iter().enumerate().rev() {
            let r = self.b.read(p.clone(), pty);
            let id = self.b.uint(32, k as u64 + 1);
            let eq = self.b.bin(BinOp::Eq, m.handle, id);
            acc = self.b.mux(eq, r, acc);
        }
        acc
    }

    /// Write of a multi-candidate virtual interface member: `if (h == k + 1) place_k = v`.
    fn vif_multi_write(&mut self, m: &VifMulti, val: ValueId, kind: WriteKind) {
        for (k, (p, _)) in m.places.iter().enumerate() {
            let (go, next) = (self.b.new_block(), self.b.new_block());
            let id = self.b.uint(32, k as u64 + 1);
            let eq = self.b.bin(BinOp::Eq, m.handle, id);
            self.b.branch(eq, go, next);
            self.b.switch_to(go);
            self.b.write(p.clone(), val, kind);
            self.b.jump(next);
            self.b.switch_to(next);
        }
    }

    /// `vif.member`. Departure from Verilator (a pointer to the interface instance): the handle
    /// is an index, and only an interface with a single instance is resolved, statically. A
    /// handle that can designate several instances needs a dynamic place (CIR has none).
    fn vif_member(
        &mut self,
        whole: Expression<'d>,
        base: Expression<'d>,
        f: Symbol<'d>,
        span: SourceSpan,
    ) -> Option<(Place, TypeId)> {
        let cands = match self.vif_targets(whole, base, f) {
            Ok(c) => c,
            Err(why) => {
                self.unsup(span, &why);
                return None;
            }
        };
        // The one instance the handle variable can hold, when its uses show it.
        let cands = match self.vif_target(base) {
            Some(o) => match self.vif_narrow(whole, base, f, o) {
                Some(t) => vec![t],
                None => cands,
            },
            None => cands,
        };
        if cands.len() != 1 {
            self.unsup(
                span,
                &format!(
                    "virtual interface member '{}' of an interface with {} instances",
                    f.name(),
                    cands.len()
                ),
            );
            return None;
        }
        self.hier_place_in(f, span, Some(cands[0]))
    }

    /// The position (in `InstTree`) of the interface instance that `e` names, and its position
    /// among the instances of its definition.
    fn vif_instance_of(&self, e: Expression<'d>) -> Option<(usize, usize)> {
        let sym = e.arbitrary_symbol().or_else(|| e.referenced_symbol())?;
        let t = self.cx.tree.by_sym.get(&sym.id()).copied()?;
        let v = self
            .cx
            .tree
            .by_defname
            .get(sym.instance_definition()?.name())?;
        Some((t, v.iter().position(|&x| x == t)?))
    }

    /// The handle of the interface instance named by `e`: its position among the instances of
    /// its definition, plus one (0 is null).
    fn vif_handle(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some((_, i)) = self.vif_instance_of(e) else {
            self.unsup(
                sp,
                "virtual interface assigned from this interface reference",
            );
            return self.poison(ty);
        };
        self.b.konst(ty, Const::uint(32, i as u64 + 1))
    }

    /// The only interface instance the virtual interface variable named by `base` can hold, found
    /// by reading every use of the variable in its declaring body: its initializer and the
    /// right-hand sides of its assignments must all name one instance (or be `null`), and every
    /// other use must be a member access or a comparison. Anything else (passed to a
    /// subroutine, copied from another handle, class fields) gives `None`.
    /// Departure from Verilator, which keeps a pointer at run time.
    fn vif_target(&mut self, base: Expression<'d>) -> Option<usize> {
        if base.kind() != EK::NamedValue {
            return None;
        }
        let v = base.referenced_symbol()?;
        if let Some(r) = self.cx.vif_pts.get(&v.id()) {
            return *r;
        }
        let mut body = v.parent();
        while let Some(b) = body {
            if b.kind() == YK::InstanceBody {
                break;
            }
            body = b.parent();
        }
        let mut targets = std::collections::BTreeSet::new();
        let mut bad = body.is_none();
        if let Some(body) = body {
            let mut members = Vec::new();
            crate::defs::flatten(body, "", &mut members);
            for (m, _) in &members {
                let mut roots = Vec::new();
                match m.kind() {
                    YK::Variable | YK::Net => {
                        if let Some(i) = m.initializer() {
                            if m.id() == v.id() {
                                self.vif_record(i, &mut targets, &mut bad);
                            }
                            roots.push(i.as_sem_node());
                        }
                    }
                    YK::ContinuousAssign => {
                        roots.extend(m.continuous_assign_assignment().map(|a| a.as_sem_node()))
                    }
                    YK::ProceduralBlock | YK::Subroutine => {
                        roots.extend(m.body().map(|b| b.as_sem_node()))
                    }
                    _ => {}
                }
                for r in roots {
                    self.vif_scan(r, &v.id(), false, &mut targets, &mut bad);
                }
            }
        }
        let r = match (bad, targets.len()) {
            (false, 1) => targets.into_iter().next(),
            _ => None,
        };
        self.cx.vif_pts.insert(v.id(), r);
        r
    }

    fn vif_record(
        &self,
        mut r: Expression<'d>,
        targets: &mut std::collections::BTreeSet<usize>,
        bad: &mut bool,
    ) {
        while r.kind() == EK::Conversion {
            match r.operands().first().copied().or_else(|| r.operand()) {
                Some(x) => r = x,
                None => break,
            }
        }
        if r.kind() == EK::NullLiteral {
            return;
        }
        match self.vif_instance_of(r) {
            Some((t, _)) => {
                targets.insert(t);
            }
            None => *bad = true,
        }
    }

    fn vif_scan(
        &self,
        n: sv_lang::SemNode<'d>,
        v: &SymbolId,
        ok: bool,
        targets: &mut std::collections::BTreeSet<usize>,
        bad: &mut bool,
    ) {
        let mut child_ok = false;
        if let Some(e) = n.as_expression() {
            let is_v = |x: Expression<'d>| {
                x.kind() == EK::NamedValue && x.referenced_symbol().is_some_and(|s| s.id() == *v)
            };
            match e.kind() {
                EK::NamedValue | EK::HierarchicalValue
                    if e.referenced_symbol().is_some_and(|s| s.id() == *v) =>
                {
                    if !ok {
                        *bad = true;
                    }
                    return;
                }
                EK::Assignment => {
                    if let (Some(l), Some(r)) = (e.left(), e.right()) {
                        if is_v(l) {
                            self.vif_record(r, targets, bad);
                        } else {
                            self.vif_scan(l.as_sem_node(), v, false, targets, bad);
                        }
                        self.vif_scan(r.as_sem_node(), v, false, targets, bad);
                        return;
                    }
                }
                EK::MemberAccess => child_ok = true,
                EK::BinaryOp => {
                    child_ok = matches!(
                        e.binary_op(),
                        Some(BinaryOp::Equality | BinaryOp::Inequality)
                    )
                }
                _ => {}
            }
        }
        for c in n.children() {
            self.vif_scan(c, v, child_ok, targets, bad);
        }
    }

    /// Store `v` in a fresh local and return its place.
    pub(crate) fn spill(&mut self, v: ValueId, ty: TypeId) -> Place {
        let l = self.b.local("$tmp", ty);
        let p = Place::Local(l);
        self.b.write(p.clone(), v, WriteKind::Blocking);
        p
    }

    /// Member `name` of the unpacked struct or union at `bp` (of CIR type `bty`).
    fn field_place(
        &mut self,
        bp: Place,
        bty: TypeId,
        name: &str,
        span: SourceSpan,
    ) -> Option<(Place, TypeId)> {
        // An unpacked union of vectors is one storage with a member view (`lower_type`).
        if let carc_ir::Type::Bits {
            view: Some(carc_ir::PackedView::Union(fs)),
            ..
        } = self.b.types().get(bty).clone()
        {
            let i = fs.iter().position(|f| f.name.as_str() == name)?;
            return Some((Place::Field(Box::new(bp), i as u32), fs[i].ty));
        }
        let (carc_ir::Type::Struct { fields } | carc_ir::Type::Union { fields }) =
            self.b.types().get(bty).clone()
        else {
            self.unsup(span, "member access of this type");
            return None;
        };
        let Some(i) = fields.iter().position(|(n, _)| n.as_str() == name) else {
            self.unsup(span, &format!("unknown member '{name}'"));
            return None;
        };
        Some((Place::Field(Box::new(bp), i as u32), fields[i].1))
    }

    // ---- expressions --------------------------------------------------------------------------

    /// Lower `e`; the result has exactly the CIR type of `e.expr_type()`.
    pub(crate) fn expr(&mut self, e: Expression<'d>) -> ValueId {
        if let Some(sp) = self.spine
            && sp.left == Some(e.source_range())
            && let Some(v) = sp.val
        {
            self.spine = None;
            return v;
        }
        if e.kind() == EK::BinaryOp
            && let Some(v) = self.expr_spine(e)
        {
            return v;
        }
        self.expr_node(e)
    }

    /// The binary links `e`, `e.left()`, ... while each is a plain binary operator, when there are
    /// at least `SPINE_MIN` of them (else `None`, and the caller recurses as usual).
    fn left_spine(e: Expression<'d>) -> Option<Vec<Expression<'d>>> {
        let mut links = Vec::new();
        let mut cur = e;
        loop {
            links.push(cur);
            let Some(op) = cur.binary_op() else { break };
            if !spine_op_ok(op) {
                break;
            }
            match cur.left() {
                Some(l) if l.kind() == EK::BinaryOp => cur = l,
                _ => break,
            }
        }
        (links.len() >= SPINE_MIN).then_some(links)
    }

    /// Lower a long left-deep chain of binary operators with a loop: the bottom link first, then
    /// each link up with its left operand's value handed to `expr` (`Spine`), so the native stack
    /// does not grow with the chain. The order in which operands are lowered and their code is
    /// emitted is the recursive one (left operand, then right operand, per link).
    fn expr_spine(&mut self, e: Expression<'d>) -> Option<ValueId> {
        let links = Self::left_spine(e)?;
        let wild = std::mem::take(&mut self.wild);
        let n = links.len();
        let mut val = None;
        for i in (0..n).rev() {
            let node = links[i];
            let left = links.get(i + 1).map(|l| l.source_range());
            self.spine = Some(Spine {
                left,
                val: if left.is_some() { val } else { None },
            });
            // only the outermost link keeps the caller's wildcard request
            self.wild = i == 0 && wild;
            val = Some(self.expr_node(node));
            self.spine = None;
        }
        self.wild = false;
        val
    }

    fn expr_node(&mut self, e: Expression<'d>) -> ValueId {
        if !self.captured.is_empty()
            && let Some(&(v, ty)) = self.captured.get(&e.source_range())
        {
            return self.b.read(Place::Var(v), ty);
        }
        self.set_loc(e.source_range());
        let Some(t) = e.expr_type() else {
            self.unsup(e.source_range(), "expression without a type");
            return self.poison_bit();
        };
        if e.kind() == EK::UnboundedLiteral {
            return self.queue_last_index(e);
        }
        let wild = std::mem::take(&mut self.wild);
        self.cur_wild = wild;
        // A wildcard operand that can produce X on its own (an arm of `?:` holding an X/Z
        // literal, an out-of-range select) stays four-state (V3Unknown.cpp:190-196 keeps X in
        // case items; the X of an out-of-range select is V3Unknown.cpp:417-435).
        let keep4 = wild
            && matches!(
                e.kind(),
                EK::ConditionalOp | EK::ElementSelect | EK::RangeSelect
            );
        let lowered = if self.expr4 || keep4 {
            lower_type(self.b.types(), &t, true, self.cx.classes)
        } else {
            self.lty(&t)
        };
        let ty = match lowered {
            Ok(x) => x,
            Err(m) => {
                self.unsup(e.source_range(), &m);
                return self.poison_bit();
            }
        };
        if e.kind() == EK::Call
            && e.is_system_call() == Some(true)
            && e.call_subroutine_name().as_deref() == Some("$typename")
            && let Some(name) = e
                .operands()
                .first()
                .and_then(|a| a.expr_type())
                .and_then(|at| self.cov_typename(&at))
        {
            return self.b.konst(ty, Const::Str(name));
        }
        if let Some(cv) = e.constant_value()
            && !self.names_label_specparam(e)
            && !calls_stateful(e)
            && !names_class_type(e)
            && !formats_enum(e)
            && !folds_unsized_unknown(e)
            && !nested_default_pattern(e, &t)
            && let Some(mut c) = const_of(&cv, &t)
        {
            if let Const::Bits(b) = &mut c {
                extend_unsized_unknown(e, b);
            }
            // slang scales `5ns` to its own context unit, 1ns when the body declares none;
            // Verilator's default is 1ps (V3Options.h:110), the unit the definition carries.
            if let (EK::TimeLiteral, Const::Real(r), Some(sc)) =
                (e.kind(), &mut c, e.time_literal_scale())
            {
                let from = crate::defs::time_exp(sc.base.unit, sc.base.magnitude);
                *r *= 10f64.powi(i32::from(from) - i32::from(self.cx.info().time_exp));
            }
            if let Some(v) = self.xrand_const(ty, &c, wild) {
                return v;
            }
            let (ty, c) = self.two_state_const(ty, c, wild);
            return self.b.konst(ty, c);
        }
        let v = self.expr_inner(e, &t, ty);
        // `$past_gclk(x)` has the type of `x` (16.9.3) though slang types it as one bit: keep the
        // value's own width (`sampled_call`).
        if e.kind() == EK::Call
            && match e.call_subroutine_name().as_deref() {
                Some("$past_gclk") => true,
                // 20.7: `$low`/`$high` of an empty associative array is 'x (an `integer`)
                Some("$low" | "$high") => {
                    self.cx.mode.four_state
                        && e.operands()
                            .first()
                            .and_then(|a| a.expr_type())
                            .is_some_and(|t| t.canonical().is_associative_array())
                }
                _ => false,
            }
        {
            return v;
        }
        self.fit(v, ty)
    }

    /// Does `e` refer to a specparam that SDF `LABEL` can change (32.4.3)? Such an expression
    /// is evaluated at run time, not folded.
    fn names_label_specparam(&self, e: Expression<'d>) -> bool {
        let info = self.cx.info();
        if info.sparams.is_empty() {
            return false;
        }
        let mut names = Vec::new();
        crate::specify::specparams_of(e, &mut names);
        !names.is_empty() && info.sparam_list.iter().any(|p| names.contains(&p.name))
    }

    /// `$` in the index of a queue select: the index of the last element (`size() - 1`).
    fn queue_last_index(&mut self, e: Expression<'d>) -> ValueId {
        let int = self.b.types().bits(32, true, false);
        let Some(target) = self.queue_stack.last().cloned() else {
            self.unsup(
                e.source_range(),
                "'$' outside a queue index or inside range",
            );
            return self.poison(int);
        };
        self.set_loc(e.source_range());
        let n = self.b.emit(
            int,
            Op::Agg {
                op: AggOp::Size,
                target,
                args: Vec::new(),
                with: None,
            },
        );
        let one = self.b.sint(32, 1);
        self.b.bin(BinOp::Sub, n, one)
    }

    /// A constant of type `ty` in the design's value domain. In two-state mode its X/Z bits are
    /// replaced by `--x-assign` (`V3Unknown.cpp:330-355`) unless it is a wildcard operand, which
    /// keeps them in a four-state type.
    fn two_state_const(&mut self, ty: TypeId, c: Const, wild: bool) -> (TypeId, Const) {
        let Const::Bits(mut b) = c else {
            return (ty, c);
        };
        if self.cx.mode.four_state || b.unknown.iter().all(|u| *u == 0) {
            return (ty, Const::Bits(b));
        }
        let has_z = b.value.iter().zip(&b.unknown).any(|(v, u)| v & u != 0);
        // a wildcard (`?` in casez/casex/`==?`) is not a tri-state driver
        self.cx.saw_z |= has_z && !wild;
        if wild || (has_z && self.cx.mode.nets4) {
            // Wildcards keep their X/Z; in a tri-state design a Z literal must reach the net
            // resolution as Z (it is cast to two-state where it meets two-state operands).
            let t = self.b.types().bits(b.width, b.signed, true);
            return (t, Const::Bits(b));
        }
        resolve_unknown(&mut b, self.cx.mode.x_ones);
        (ty, Const::Bits(b))
    }

    #[inline(never)]
    /// An arm of `?:` of target type `ty`: a `null` becomes the null handle of that type.
    fn arm_value(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        if e.expr_type().is_some_and(|t| t.canonical().is_null())
            && matches!(self.b.types().get(ty), carc_ir::Type::Class(_))
            && std::env::var_os("CARC_NO_NULL_ARM").is_none()
        {
            return self.null_literal(ty);
        }
        self.expr(e)
    }

    fn null_literal(&mut self, ty: TypeId) -> ValueId {
        let c = zero_const(self.b.types(), ty);
        let c = if matches!(c, Const::Bits(_)) {
            c
        } else {
            Const::Null
        };
        self.b.konst(ty, c)
    }

    fn expr_inner(&mut self, e: Expression<'d>, t: &Type<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        // an event used as a value: the object number of a dynamic event (`events.rs`)
        if t.canonical().is_event()
            && let Some(v) = self.ev_value(e)
        {
            return v;
        }
        match e.kind() {
            EK::StringLiteral => {
                if t.canonical().is_string() {
                    let s = e.string_literal_value().unwrap_or_default();
                    return self.b.konst(ty, Const::Str(s));
                }
                if let Some(cv) = e.string_literal_int_value()
                    && let Some(sv) = cv.as_integer()
                {
                    let c = svint_bits(sv);
                    let w = c.width;
                    let lt = self.b.types().bits(w, false, false);
                    let v = self.b.konst(lt, Const::Bits(c));
                    return self.convert(v, ty);
                }
                self.unsup(sp, "string literal");
                self.poison(ty)
            }
            EK::NamedValue => {
                let Some(sym) = e.referenced_symbol() else {
                    self.unsup(sp, "unresolved name");
                    return self.poison(ty);
                };
                if let Some(&v) = self.cx.info().sparams.get(&sym.id()) {
                    let real = self.b.types().real();
                    let rv = self.b.read(Place::Var(v), real);
                    return self.fit(rv, ty);
                }
                if self.default_mode
                    && self.cx.info().var_of.contains_key(&sym.id())
                    && sym.kind() != YK::Net
                {
                    return match sym.initializer() {
                        Some(init) => {
                            let v = self.expr(init);
                            self.fit(v, ty)
                        }
                        // A four-state variable without an initializer starts as `x` (6.8).
                        None => match self.b.types().get(ty) {
                            carc_ir::Type::Bits {
                                width,
                                four_state: true,
                                ..
                            } if self.cx.mode.four_state => {
                                let mut c = carc_ir::ConstBits::zero(*width);
                                c.unknown.iter_mut().for_each(|u| *u = !0);
                                c.normalize();
                                self.b.konst(ty, Const::Bits(c))
                            }
                            _ => self.poison(ty),
                        },
                    };
                }
                if let Some(&v) = self.assert_locals.get(&sym.id()) {
                    return self.fit(v, ty);
                }
                if self.defuture.is_some()
                    && self.cx.info().var_of.contains_key(&sym.id())
                    && let Some(v) = self.defuture_ref(e, ty)
                {
                    return v;
                }
                match self.sym_place(sym, sp) {
                    Some((p, pty)) => self.b.read(p, pty),
                    None => self.poison(ty),
                }
            }
            EK::HierarchicalValue => {
                let Some(sym) = e.referenced_symbol() else {
                    self.unsup(sp, "unresolved hierarchical name");
                    return self.poison(ty);
                };
                match self.hier_place(sym, sp) {
                    // Sampled reads (assertions, IEEE 1800-2023 16.5.1) of another instance's
                    // variable go through a Preponed shadow, as those of a local one do.
                    Some((Place::Hier(path, v), pty))
                        if self.sampled && !self.live_sampled && self.cx.samp.enabled =>
                    {
                        let sh = self.cx.hier_shadow_of(&path, v, pty);
                        self.b.read(Place::Var(sh), pty)
                    }
                    Some((Place::Var(v), pty))
                        if self.sampled && !self.live_sampled && self.cx.samp.enabled =>
                    {
                        let sh = self.cx.shadow_of(v);
                        self.b.read(Place::Var(sh), pty)
                    }
                    Some((p, pty)) => self.b.read(p, pty),
                    None => self.poison(ty),
                }
            }
            EK::LValueReference => match self.lv_stack.last() {
                Some(&(_, _, v)) => v,
                None => {
                    self.unsup(sp, "stray lvalue reference");
                    self.poison(ty)
                }
            },
            EK::UnaryOp => self.unary(e, ty),
            EK::BinaryOp => self.binary(e, ty),
            EK::ConditionalOp => {
                let conds = e.conditions();
                if conds.len() != 1 || conds[0].pattern().is_some() {
                    return self.pattern_cond_expr(e, &conds, ty);
                }
                let wild = self.cur_wild;
                let c = self.expr(conds[0].expr());
                let c = self.cond_bit(c);
                let (Some(a), Some(b)) = (e.true_value(), e.false_value()) else {
                    return self.poison(ty);
                };
                // An arm that calls a subroutine runs only when taken (LRM 11.4.11).
                let cov = self.cov_has_site(crate::codecov::SiteKind::CondThen, sp, 0);
                if cov
                    || !self.is_bits(ty)
                    || crate::stmt::needs_lazy(a)
                    || crate::stmt::needs_lazy(b)
                {
                    return self.cond_aggregate(c, a, b, ty, sp);
                }
                // The arms of a wildcard `?:` are wildcard operands themselves.
                self.wild = wild;
                let a = self.expr(a);
                self.wild = wild;
                let b = self.expr(b);
                self.set_loc(sp);
                let a = self.fit(a, ty);
                let b = self.fit(b, ty);
                self.b.mux(c, a, b)
            }
            EK::SimpleAssignmentPattern
            | EK::StructuredAssignmentPattern
            | EK::ReplicatedAssignmentPattern => self.pattern(e, ty),
            EK::NewArray => {
                let Some(size) = e.new_array_size() else {
                    return self.poison(ty);
                };
                let mut args = vec![self.expr(size)];
                if let Some(init) = e.new_array_init() {
                    args.push(self.expr(init));
                }
                self.set_loc(sp);
                self.b.emit(ty, Op::New { ty, args })
            }
            // `x dist {...}` outside a constraint is `x inside {...}`; the weights are ignored (16.14.2).
            EK::Inside | EK::Dist => self.inside(e, ty),
            EK::Assignment => self.assign_expr(e, ty),
            EK::Concatenation => {
                if t.canonical().is_string() {
                    return self.string_concat(e, ty);
                }
                let mut ops = e.operands();
                if t.canonical().is_unpacked_array() {
                    return self.array_concat(&ops, ty);
                }
                // `{a, {0{b}}}`: a zero-count replication is void and contributes nothing
                // (LRM 11.4.12.1); slang keeps it as an operand.
                ops.retain(|o| {
                    !(o.kind() == EK::Replication
                        && o.replication_count().and_then(Self::const_i64) == Some(0))
                });
                if ops.is_empty() {
                    return self.poison(ty);
                }
                let vs: Vec<ValueId> = ops.iter().map(|o| self.expr(*o)).collect();
                self.set_loc(sp);
                if vs.iter().any(|v| self.bi(*v).is_none()) {
                    self.unsup(sp, "concatenation of non-integral operands");
                    return self.poison(ty);
                }
                self.b.concat(&vs)
            }
            EK::Streaming => self.streaming(e, ty),
            EK::Replication => {
                let (Some(cnt), Some(inner)) = (e.replication_count(), e.replication_concat())
                else {
                    return self.poison(ty);
                };
                if t.canonical().is_string() {
                    return self.string_replicate(cnt, inner, ty);
                }
                let Some(n) = Self::const_i64(cnt) else {
                    self.unsup(sp, "non-constant replication count");
                    return self.poison(ty);
                };
                let v = self.expr(inner);
                self.set_loc(sp);
                if n <= 0 || self.bi(v).is_none() {
                    self.unsup(sp, "replication with this count or operand");
                    return self.poison(ty);
                }
                self.b.replicate(v, n as u32)
            }
            EK::ElementSelect => {
                let Some(base) = e.select_value() else {
                    return self.poison(ty);
                };
                let Some(bt) = base.expr_type() else {
                    return self.poison(ty);
                };
                if bt.canonical().is_unpacked_array() {
                    let saved = std::mem::replace(&mut self.clamp_mid, true);
                    let pl = self.place(e);
                    self.clamp_mid = saved;
                    match pl {
                        Some((p, pty)) => {
                            self.set_loc(sp);
                            self.b.read(p, pty)
                        }
                        None => self.poison(ty),
                    }
                } else if bt.canonical().is_integral() {
                    self.packed_select(e, base, &bt, ty)
                } else if bt.canonical().is_string()
                    && let Some(sel) = e.selector()
                {
                    // `s[i]` reads like `s.getc(i)` (IEEE 1800-2023 6.16)
                    let s = self.expr(base);
                    let i = self.expr(sel);
                    self.set_loc(sp);
                    let byte = self.b.types().bits(8, true, false);
                    let v = self.b.emit(byte, Op::Str(StrOp::Getc, vec![s, i]));
                    self.convert(v, ty)
                } else {
                    self.unsup(sp, "element select of this type");
                    self.poison(ty)
                }
            }
            EK::RangeSelect => {
                let Some(base) = e.select_value() else {
                    return self.poison(ty);
                };
                let Some(bt) = base.expr_type() else {
                    return self.poison(ty);
                };
                if bt.canonical().is_unpacked_array()
                    && let Some(v) = self.unpacked_slice(e, base, ty)
                {
                    return v;
                }
                if bt.canonical().is_unpacked_array()
                    && let Some(v) = self.queue_slice(e, base, ty)
                {
                    return v;
                }
                if !bt.canonical().is_integral() {
                    self.unsup(sp, "range select of this type");
                    return self.poison(ty);
                }
                self.packed_select(e, base, &bt, ty)
            }
            EK::MemberAccess => {
                if let Some(v) = self.cov_option_read(e, ty) {
                    return v;
                }
                let base = e.operands().first().copied().or_else(|| e.operand());
                let (Some(base), Some(f)) = (base, e.member_symbol()) else {
                    return self.poison(ty);
                };
                let Some(bt) = base.expr_type() else {
                    return self.poison(ty);
                };
                if bt.canonical().is_virtual_interface() && f.kind() == YK::Instance {
                    return self.vif_sub_handle(base, f, ty, sp);
                }
                if bt.canonical().is_tagged_union() || self.is_payload_union(&bt) {
                    return self.tagged_member_read(e, base, f, ty);
                }
                // `obj.P` of a class parameter (8.25): its value in that specialization.
                if f.kind() == YK::Parameter
                    && bt.canonical().is_class()
                    && let Some(c) = f
                        .constant_value()
                        .and_then(|cv| crate::types::const_of(&cv, t))
                {
                    return self.b.konst(ty, c);
                }
                if !((bt.canonical().is_struct() || bt.canonical().is_union())
                    && bt.canonical().is_integral())
                {
                    if let Some(m) = self.vif_multi(e) {
                        let v = self.vif_multi_read(&m);
                        return self.fit(v, ty);
                    }
                    return match self.place(e) {
                        Some((p, pty)) => {
                            self.set_loc(sp);
                            self.b.read(p, pty)
                        }
                        None => self.poison(ty),
                    };
                }
                let v = self.expr(base);
                let lsb = self.b.sint(32, f.field_bit_offset() as i64);
                let w = t.bit_width() as u32;
                self.set_loc(sp);
                self.b.extract(v, lsb, w)
            }
            EK::Conversion => self.conversion(e, t, ty),
            // `min:typ:max` (LRM 11.11): the typical value unless +mindelays/+maxdelays says
            // otherwise, which this simulator has no switch for.
            EK::MinTypMax if e.operands().len() == 3 => {
                let typ = e.operands()[1];
                self.expr(typ)
            }
            EK::NullLiteral => self.null_literal(ty),
            EK::RealLiteral if e.real_literal_value().is_some() => self
                .b
                .konst(ty, Const::Real(e.real_literal_value().unwrap_or(0.0))),
            // A literal slang gave no constant value (a gate delay `#3`).
            EK::IntegerLiteral
                if e.integer_literal_value()
                    .and_then(|c| c.as_integer().map(svint_bits))
                    .is_some() =>
            {
                let c = e
                    .integer_literal_value()
                    .and_then(|c| c.as_integer().map(svint_bits))
                    .unwrap_or_else(|| unreachable!());
                self.b.konst(ty, Const::Bits(c))
            }
            // `'0`/`'1`/`'x`/`'z` slang did not fold into a constant (a `default:` of an assignment
            // pattern in a non-constant context): its value is already sized to the context.
            EK::UnbasedUnsizedIntegerLiteral
                if e.unbased_unsized_literal_value()
                    .and_then(|c| c.as_integer().map(svint_bits))
                    .is_some() =>
            {
                let c = e
                    .unbased_unsized_literal_value()
                    .and_then(|c| c.as_integer().map(svint_bits))
                    .unwrap_or_else(|| unreachable!());
                self.b.konst(ty, Const::Bits(c))
            }
            EK::ArbitrarySymbol if t.canonical().is_virtual_interface() => self.vif_handle(e, ty),
            // A variable named where slang binds a symbol instead of a value
            // (`$dumpports(top, fname)`): read it like a name.
            EK::ArbitrarySymbol
                if e.referenced_symbol()
                    .is_some_and(|s| matches!(s.kind(), YK::Variable | YK::Net)) =>
            {
                let sym = e.referenced_symbol().expect("checked");
                match self.sym_place(sym, sp) {
                    Some((p, pty)) => self.b.read(p, pty),
                    None => self.poison(ty),
                }
            }
            EK::NewClass => {
                if e.new_class_is_super_class() == Some(true) {
                    self.super_new(e)
                } else {
                    self.new_object(e, ty)
                }
            }
            EK::CopyClass => {
                let Some(src) = e.copy_class_source() else {
                    return self.poison(ty);
                };
                let h = self.expr(src);
                self.set_loc(sp);
                self.sys_emit(ty, carc_ir::SysFn::ObjCopy, vec![carc_ir::Arg::Val(h)])
            }
            EK::NewCovergroup => self.cov_new(e, ty),
            EK::TaggedUnion => self.tagged_union_expr(e, ty),
            EK::Call => self.call(e, ty),
            k => {
                self.unsup(sp, &format!("{k:?} expression"));
                self.poison(ty)
            }
        }
    }

    /// Is the stream `e` one the static lowering handles (fixed-size integral operands only,
    /// no `with`)?
    fn static_stream(&self, e: Expression<'d>) -> bool {
        if crate::randomize::dyn_stream_disabled() {
            return true;
        }
        e.streaming_is_fixed_size() == Some(true)
            && e.streams().iter().all(|st| {
                st.with_expr().is_none()
                    && st
                        .operand()
                        .expr_type()
                        .is_some_and(|t| t.canonical().is_integral())
            })
    }

    /// The run-time length bit stream of the streaming concatenation `e` (`None`: unsupported).
    pub(crate) fn dyn_stream(&mut self, e: Expression<'d>) -> Option<ValueId> {
        let sp = e.source_range();
        let slice = e.streaming_slice_size().unwrap_or(0) as u32;
        let mut args = Vec::new();
        for st in e.streams() {
            let v = match st.with_expr() {
                Some(w) => self.stream_with_slice(st.operand(), w, sp)?,
                None => self.expr(st.operand()),
            };
            args.push(carc_ir::Arg::Val(v));
        }
        self.set_loc(sp);
        let stt = self.b.types().string();
        Some(self.sys_emit(stt, carc_ir::SysFn::StreamPack { slice }, args))
    }

    /// The elements `array with [range]` selects, for packing (LRM 11.4.14.4: "it behaves the
    /// same as an array slice"): `[a : b]`, `[a +: n]`, `[a -: n]` or a single index. A queue or
    /// dynamic array gives the clamped queue slice (run-time bounds); a fixed-size array a slice
    /// of constant (or `i +: n`) bounds. `None` after reporting what is unsupported.
    fn stream_with_slice(
        &mut self,
        operand: Expression<'d>,
        w: Expression<'d>,
        sp: SourceSpan,
    ) -> Option<ValueId> {
        let (bp, bty) = self.place(operand)?;
        let int = self.b.types().bits(32, true, false);
        if matches!(
            self.b.types().get(bty),
            carc_ir::Type::Queue { .. } | carc_ir::Type::Dynamic { .. }
        ) {
            self.queue_stack.push(bp.clone());
            let (lo, hi) = if w.kind() == EK::RangeSelect {
                let (l, r) = (self.expr(w.range_left()?), self.expr(w.range_right()?));
                let (l, r) = (self.convert(l, int), self.convert(r, int));
                match w.range_selection_kind().unwrap_or(0) {
                    1 => {
                        let (one, n) = (self.b.sint(32, 1), self.b.bin(BinOp::Add, l, r));
                        (l, self.b.bin(BinOp::Sub, n, one))
                    }
                    2 => {
                        let (one, n) = (self.b.sint(32, 1), self.b.bin(BinOp::Sub, l, r));
                        (self.b.bin(BinOp::Add, n, one), l)
                    }
                    _ => (l, r),
                }
            } else {
                // `[i]` binds as an element select of the array: the index is its selector
                let i = self.expr(w.selector()?);
                let i = self.convert(i, int);
                (i, i)
            };
            self.queue_stack.pop();
            self.set_loc(sp);
            let sliced = self.b.emit(
                bty,
                Op::Agg {
                    op: carc_ir::AggOp::Slice,
                    target: bp,
                    args: vec![lo, hi],
                    with: None,
                },
            );
            // 11.4.14.4 / Table 7-1: the slice clamps to the array, but the stream carries
            // `hi - lo + 1` elements; the ones past the end are nonexistent-entry values.
            let (carc_ir::Type::Queue { elem, .. } | carc_ir::Type::Dynamic { elem }) =
                self.b.types().get(bty).clone()
            else {
                return Some(sliced);
            };
            let res = self.b.local("$sw", bty);
            self.b.write(Place::Local(res), sliced, WriteKind::Blocking);
            let dflt = self.b.local("$sw_d", elem);
            let one = self.b.sint(32, 1);
            let span = self.b.bin(BinOp::Sub, hi, lo);
            let want = self.b.bin(BinOp::Add, span, one);
            let (cond_blk, body_blk, exit) =
                (self.b.new_block(), self.b.new_block(), self.b.new_block());
            self.b.jump(cond_blk);
            self.b.switch_to(cond_blk);
            let have = self.b.emit(
                int,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: Place::Local(res),
                    args: vec![],
                    with: None,
                },
            );
            let lt = self.b.bin(BinOp::Lt, have, want);
            self.b.branch(lt, body_blk, exit);
            self.b.switch_to(body_blk);
            let d = self.b.read(Place::Local(dflt), elem);
            let void = self.b.types().void();
            self.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(res),
                    args: vec![d],
                    with: None,
                },
            );
            self.b.jump(cond_blk);
            self.b.switch_to(exit);
            return Some(self.b.read(Place::Local(res), bty));
        }
        if w.kind() == EK::RangeSelect
            && let Some(wt) = w.expr_type()
            && let Ok(sty) = self.lty(&wt)
            && let Some(v) = self.unpacked_slice(w, operand, sty)
        {
            return Some(v);
        }
        if w.kind() != EK::RangeSelect
            && let carc_ir::Type::Unpacked { elem, .. } = self.b.types().get(bty).clone()
        {
            // `a with [i]`: the one element
            let i = self.expr(w.selector()?);
            let i = self.convert(i, int);
            self.set_loc(sp);
            return Some(self.b.read(BodyBuilder::index(bp, i), elem));
        }
        self.unsup(sp, "streaming with an array slice of this form");
        None
    }

    /// `(leaf width, dims)` of an array type `ty` of integral leaves: the dimensions outermost
    /// first, 0 for a queue or dynamic array.
    fn stream_shape(&mut self, ty: TypeId) -> Option<(u32, Vec<u32>)> {
        let mut dims = Vec::new();
        let mut cur = ty;
        loop {
            match self.b.types().get(cur).clone() {
                carc_ir::Type::Queue { elem, .. } | carc_ir::Type::Dynamic { elem } => {
                    dims.push(0);
                    cur = elem;
                }
                carc_ir::Type::Unpacked { elem, range } => {
                    dims.push(range.len());
                    cur = elem;
                }
                _ => break,
            }
        }
        if dims.is_empty() {
            return None;
        }
        let i = self.b.types().bits_info(cur)?;
        Some((i.width, dims))
    }

    /// The part of the stream `s` a target of type `ty` takes: an integral target the leftmost
    /// bits (padded with zeros), an array all of it as elements.
    fn stream_to(&mut self, s: ValueId, ty: TypeId) -> ValueId {
        if let Some((w, dims)) = self.stream_shape(ty) {
            return self.sys_emit(
                ty,
                carc_ir::SysFn::StreamArr { off: 0, w, dims },
                vec![carc_ir::Arg::Val(s)],
            );
        }
        if matches!(self.b.types().get(ty), carc_ir::Type::String) {
            return self.sys_emit(ty, carc_ir::SysFn::StreamStr, vec![carc_ir::Arg::Val(s)]);
        }
        match self.b.types().bits_info(ty) {
            Some(i) => {
                let bt = self.b.types().bits(i.width, false, false);
                let v = self.sys_emit(
                    bt,
                    carc_ir::SysFn::StreamTake { off: 0, w: i.width },
                    vec![carc_ir::Arg::Val(s)],
                );
                self.convert(v, ty)
            }
            None => self.poison(ty),
        }
    }

    /// `{<< n {a, b, dyn}} = rhs`: unpack the bits of `rhs` into the targets (LRM 11.4.14.4).
    fn stream_assign(&mut self, lhs: Expression<'d>, rhs: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = lhs.source_range();
        let rv = self.expr(rhs);
        self.set_loc(sp);
        let stt = self.b.types().string();
        let mut s = self.sys_emit(
            stt,
            carc_ir::SysFn::StreamPack { slice: 0 },
            vec![carc_ir::Arg::Val(rv)],
        );
        let slice = lhs.streaming_slice_size().unwrap_or(0) as u32;
        if slice > 0 {
            s = self.sys_emit(
                stt,
                carc_ir::SysFn::StreamReorder { slice },
                vec![carc_ir::Arg::Val(s)],
            );
        }
        let mut off = 0u32;
        for st in lhs.streams() {
            if let Some(w) = st.with_expr() {
                let Some((place, pty)) = self.place(st.operand()) else {
                    return self.poison(ty);
                };
                if !self.stream_with_target(&mut s, &mut off, place, pty, w, sp) {
                    self.unsup(sp, "streaming with an array slice of this form");
                    return self.poison(ty);
                }
                continue;
            }
            let Some((place, pty)) = self.place(st.operand()) else {
                return self.poison(ty);
            };
            if !self.stream_target(&mut s, &mut off, place, pty, sp) {
                self.unsup(sp, "streaming into a target of this type");
                return self.poison(ty);
            }
        }
        self.b.uint(1, 0)
    }

    /// A bit-stream cast (LRM 6.24.3): the source flattened into a bit stream, then unpacked into
    /// a value of the target type. Handles unpacked structs and arrays (fixed, dynamic, queue) on
    /// either side against integral values or each other.
    pub(crate) fn bitstream_cast(
        &mut self,
        v: ValueId,
        ty: TypeId,
        sp: SourceSpan,
    ) -> Option<ValueId> {
        let vt = self.b.ty(v);
        let stream_type = |me: &mut Self, t: TypeId| {
            matches!(
                me.b.types().get(t),
                carc_ir::Type::Struct { .. }
                    | carc_ir::Type::Unpacked { .. }
                    | carc_ir::Type::Queue { .. }
                    | carc_ir::Type::Dynamic { .. }
            )
        };
        let (sagg, tagg) = (stream_type(self, vt), stream_type(self, ty));
        if !(sagg || self.is_bits(vt)) || !(tagg || self.is_bits(ty)) || !(sagg || tagg) {
            return None;
        }
        self.set_loc(sp);
        let stt = self.b.types().string();
        let s = self.sys_emit(
            stt,
            carc_ir::SysFn::StreamPack { slice: 0 },
            vec![carc_ir::Arg::Val(v)],
        );
        if !tagg {
            return Some(self.stream_to(s, ty));
        }
        let tmp = self.b.local("bitstream", ty);
        let (mut s, mut off) = (s, 0u32);
        if !self.stream_target(&mut s, &mut off, Place::Local(tmp), ty, sp) {
            return None;
        }
        Some(self.b.read(Place::Local(tmp), ty))
    }

    /// `{>>{.., q with [lo +: n], ..}} = stream` (11.4.14.4): `n` elements of the queue or dynamic
    /// array `q` are unpacked at `lo` (the array grows to hold them, the rest is untouched) and
    /// the operands after it continue at the next bit, a run-time position: the stream is cut
    /// there (`StreamSkip`) so later offsets stay constants of the shorter stream.
    fn stream_with_target(
        &mut self,
        s: &mut ValueId,
        off: &mut u32,
        place: Place,
        pty: TypeId,
        w: Expression<'d>,
        sp: SourceSpan,
    ) -> bool {
        use carc_ir::{AggOp, Type};
        let (Type::Queue { elem, .. } | Type::Dynamic { elem }) = self.b.types().get(pty).clone()
        else {
            return false;
        };
        let Some((ew, dims)) = self.stream_shape(pty) else {
            return false;
        };
        if dims.len() != 1 {
            return false;
        }
        let int = self.b.types().bits(32, true, false);
        let u64t = self.b.types().bits(64, false, false);
        self.queue_stack.push(place.clone());
        let bounds = if w.kind() == EK::RangeSelect {
            match (w.range_left(), w.range_right()) {
                (Some(l), Some(r)) => {
                    let (l, r) = (self.expr(l), self.expr(r));
                    let (l, r) = (self.convert(l, int), self.convert(r, int));
                    let one = self.b.sint(32, 1);
                    Some(match w.range_selection_kind().unwrap_or(0) {
                        1 => (l, r),
                        2 => {
                            let d = self.b.bin(BinOp::Sub, l, r);
                            (self.b.bin(BinOp::Add, d, one), r)
                        }
                        _ => {
                            let d = self.b.bin(BinOp::Sub, r, l);
                            (l, self.b.bin(BinOp::Add, d, one))
                        }
                    })
                }
                _ => None,
            }
        } else {
            w.selector().map(|i| {
                let i = self.expr(i);
                (self.convert(i, int), self.b.sint(32, 1))
            })
        };
        self.queue_stack.pop();
        let Some((lo, n)) = bounds else {
            return false;
        };
        self.set_loc(sp);
        let n64 = self.convert(n, u64t);
        let arr = self.sys_emit(
            pty,
            carc_ir::SysFn::StreamArrN { off: *off, w: ew },
            vec![carc_ir::Arg::Val(*s), carc_ir::Arg::Val(n64)],
        );
        let tmp = self.b.local("$sw_arr", pty);
        self.b.write(Place::Local(tmp), arr, WriteKind::Blocking);
        // grow the target to `lo + n` elements
        let need = self.b.bin(BinOp::Add, lo, n);
        let dflt = self.b.local("$sw_d", elem);
        let void = self.b.types().void();
        let (cond, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(cond);
        self.b.switch_to(cond);
        let have = self.b.emit(
            int,
            Op::Agg {
                op: AggOp::Size,
                target: place.clone(),
                args: vec![],
                with: None,
            },
        );
        let lt = self.b.bin(BinOp::Lt, have, need);
        self.b.branch(lt, body, exit);
        self.b.switch_to(body);
        let d = self.b.read(Place::Local(dflt), elem);
        self.b.emit(
            void,
            Op::Agg {
                op: AggOp::PushBack,
                target: place.clone(),
                args: vec![d],
                with: None,
            },
        );
        self.b.jump(cond);
        self.b.switch_to(exit);
        // copy the unpacked elements to `lo ..`
        let ctr = self.b.local("$sw_i", int);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(ctr), zero, WriteKind::Blocking);
        let (cond, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(cond);
        self.b.switch_to(cond);
        let i = self.b.read(Place::Local(ctr), int);
        let lt = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(lt, body, exit);
        self.b.switch_to(body);
        let i = self.b.read(Place::Local(ctr), int);
        let v = self.b.read(BodyBuilder::index(Place::Local(tmp), i), elem);
        let at = self.b.bin(BinOp::Add, lo, i);
        let at = self.fit(at, int);
        self.b
            .write(BodyBuilder::index(place, at), v, WriteKind::Blocking);
        let one = self.b.sint(32, 1);
        let next = self.b.bin(BinOp::Add, i, one);
        let next = self.fit(next, int);
        self.b.write(Place::Local(ctr), next, WriteKind::Blocking);
        self.b.jump(cond);
        self.b.switch_to(exit);
        // the operands after this one start `n * ew` bits further on
        let wv = self.b.uint(64, u64::from(ew));
        let bits = self.b.bin(BinOp::Mul, n64, wv);
        let stt = self.b.types().string();
        *s = self.sys_emit(
            stt,
            carc_ir::SysFn::StreamSkip { off: *off },
            vec![carc_ir::Arg::Val(*s), carc_ir::Arg::Val(bits)],
        );
        *off = 0;
        true
    }

    fn stream_target(
        &mut self,
        s: &mut ValueId,
        off: &mut u32,
        place: Place,
        pty: TypeId,
        sp: SourceSpan,
    ) -> bool {
        if let Some((w, dims)) = self.stream_shape(pty) {
            let dynamic = dims.contains(&0);
            if dynamic {
                self.set_loc(sp);
                let v = self.sys_emit(
                    pty,
                    carc_ir::SysFn::StreamArr { off: *off, w, dims },
                    vec![carc_ir::Arg::Val(*s)],
                );
                self.b.write(place, v, WriteKind::Blocking);
                return true;
            }
            // a fixed array takes its elements one by one
            if let carc_ir::Type::Unpacked { elem, range } = self.b.types().get(pty).clone() {
                for k in 0..range.len() {
                    let idx = if range.left >= range.right {
                        range.left - k as i32
                    } else {
                        range.left + k as i32
                    };
                    let iv = self.b.sint(32, i64::from(idx));
                    let p = BodyBuilder::index(place.clone(), iv);
                    if !self.stream_target(s, off, p, elem, sp) {
                        return false;
                    }
                }
                return true;
            }
        }
        if let carc_ir::Type::Struct { fields } = self.b.types().get(pty).clone() {
            for (i, (_, fty)) in fields.iter().enumerate() {
                let p = Place::Field(Box::new(place.clone()), i as u32);
                if !self.stream_target(s, off, p, *fty, sp) {
                    return false;
                }
            }
            return true;
        }
        let Some(i) = self.b.types().bits_info(pty) else {
            return false;
        };
        self.set_loc(sp);
        let bt = self.b.types().bits(i.width, false, false);
        let v = self.sys_emit(
            bt,
            carc_ir::SysFn::StreamTake {
                off: *off,
                w: i.width,
            },
            vec![carc_ir::Arg::Val(*s)],
        );
        *off += i.width;
        let v = self.convert(v, pty);
        self.b.write(place, v, WriteKind::Blocking);
        true
    }

    /// `{>>{a, b}}` / `{<< n {a, b}}` on integral operands. The operands concatenate left to
    /// right; a right-to-left stream then reverses the order of its `n`-bit blocks counted from
    /// the least significant end (the leftover block, if any, is the most significant and
    /// smaller, LRM 11.4.14.4).
    fn streaming(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        if !self.static_stream(e) {
            // a run-time length stream, then the part the target takes
            let Some(s) = self.dyn_stream(e) else {
                return self.poison(ty);
            };
            return self.stream_to(s, ty);
        }
        let (Some(slice), Some(true)) = (e.streaming_slice_size(), e.streaming_is_fixed_size())
        else {
            self.unsup(sp, "streaming of dynamically sized operands");
            return self.poison(ty);
        };
        let mut vs = Vec::new();
        for st in e.streams() {
            if st.with_expr().is_some() {
                self.unsup(sp, "streaming with an array slice");
                return self.poison(ty);
            }
            let v = self.expr(st.operand());
            if self.bi(v).is_none() {
                self.unsup(sp, "streaming of non-integral operands");
                return self.poison(ty);
            }
            vs.push(v);
        }
        if vs.is_empty() {
            return self.poison(ty);
        }
        self.set_loc(sp);
        let all = if vs.len() == 1 {
            vs[0]
        } else {
            self.b.concat(&vs)
        };
        let w = self.bi(all).map_or(0, |i| i.width as u64);
        if slice == 0 || slice >= w {
            return all;
        }
        let mut blocks = Vec::new();
        let mut lsb = 0;
        while lsb < w {
            let bw = slice.min(w - lsb);
            let l = self.b.sint(32, lsb as i64);
            blocks.push(self.b.extract(all, l, bw as u32));
            lsb += bw;
        }
        self.b.concat(&blocks)
    }

    /// `c ? a : b` on a value that is not a bit-vector: each arm writes a temporary.
    fn cond_aggregate(
        &mut self,
        c: ValueId,
        a: Expression<'d>,
        b: Expression<'d>,
        ty: TypeId,
        sp: SourceSpan,
    ) -> ValueId {
        let l = self.b.local("$cond", ty);
        let (tb, eb, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.set_loc(sp);
        // An X or Z condition of a bit-vector `?:` evaluates both arms and merges them bit by bit
        // (LRM 11.4.11): equal bits are kept, the others are X.
        let unknown_cond = self.is_bits(ty) && self.bi(c).is_some_and(|i| i.four_state);
        if unknown_cond {
            let (xb, other) = (self.b.new_block(), self.b.new_block());
            let one = self.b.konst(self.b.ty(c), Const::uint(1, 1));
            let is_one = self.b.bin(BinOp::CaseEq, c, one);
            self.b.branch(is_one, tb, other);
            self.b.switch_to(other);
            let zero = self.b.konst(self.b.ty(c), Const::uint(1, 0));
            let is_zero = self.b.bin(BinOp::CaseEq, c, zero);
            self.b.branch(is_zero, eb, xb);
            self.b.switch_to(xb);
            let va = self.arm_value(a, ty);
            let va = self.fit(va, ty);
            let vb = self.arm_value(b, ty);
            let vb = self.fit(vb, ty);
            self.set_loc(sp);
            let m = self.b.mux(c, va, vb);
            self.b.write(Place::Local(l), m, WriteKind::Blocking);
            self.b.jump(join);
        } else {
            self.b.branch(c, tb, eb);
        }
        for (blk, arm, kind) in [
            (tb, a, crate::codecov::SiteKind::CondThen),
            (eb, b, crate::codecov::SiteKind::CondElse),
        ] {
            self.b.switch_to(blk);
            let v = self.arm_value(arm, ty);
            let v = self.fit(v, ty);
            self.b.write(Place::Local(l), v, WriteKind::Blocking);
            self.cov_site(kind, sp, 0);
            self.b.jump(join);
        }
        self.b.switch_to(join);
        self.set_loc(sp);
        self.b.read(Place::Local(l), ty)
    }

    /// `'{...}` for an unpacked struct, array, queue or dynamic array. `elements()` holds one
    /// converted expression per member or element in storage order, also for the keyed
    /// (`'{a: 1, default: 0}`) and replicated forms.
    fn pattern(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let mut elems = e.pattern_elements();
        if e.kind() == EK::ReplicatedAssignmentPattern {
            let Some(n) = e.replicated_pattern_count().and_then(Self::const_i64) else {
                self.unsup(sp, "non-constant replication count");
                return self.poison(ty);
            };
            let one = elems.clone();
            elems = (0..n.max(0)).flat_map(|_| one.iter().copied()).collect();
        }
        let cty = self.b.types().get(ty).clone();
        let mut writes: Vec<(Place, ValueId)> = Vec::new();
        let l = self.b.local("$pat", ty);
        match cty {
            carc_ir::Type::Struct { fields } | carc_ir::Type::Union { fields } => {
                if elems.len() != fields.len() && elems.len() != 1 {
                    self.unsup(sp, "assignment pattern with this member list");
                    return self.poison(ty);
                }
                for (i, el) in elems.iter().enumerate() {
                    let v = self.expr(*el);
                    let v = self.fit(v, fields[i].1);
                    writes.push((Place::Field(Box::new(Place::Local(l)), i as u32), v));
                }
            }
            carc_ir::Type::Unpacked { range, elem } => {
                let dir = if range.left >= range.right { -1 } else { 1 };
                let scalar = self.b.types().bits_info(elem).is_some();
                // `'{default: v}` / `'{N{v}}`: one constant expression repeated over a large array
                // becomes one loop of N writes instead of N unrolled ones (a 65536-entry RAM
                // cleared by `'{default:'{default:8'h00}}` was 1.3 M lines of generated Rust).
                if elems.len() >= FILL_LOOP_MIN
                    && elems.len() as u64 == u64::from(range.left.abs_diff(range.right)) + 1
                    && elems
                        .iter()
                        .all(|x| x.source_range() == elems[0].source_range())
                    && elems[0].constant_value().is_some()
                {
                    let el = if scalar {
                        Self::recursive_default_leaf(e, elems[0], &elems).unwrap_or(elems[0])
                    } else {
                        elems[0]
                    };
                    let v = self.expr(el);
                    let v = if scalar { self.fit(v, elem) } else { v };
                    self.set_loc(sp);
                    let int = self.b.types().bits(32, true, false);
                    let ctr = self.b.local("$fill", int);
                    let start = self.b.sint(32, range.left as i64);
                    self.b.write(Place::Local(ctr), start, WriteKind::Blocking);
                    let (cond_blk, body_blk, exit) =
                        (self.b.new_block(), self.b.new_block(), self.b.new_block());
                    self.b.jump(cond_blk);
                    self.b.switch_to(cond_blk);
                    let cur = self.b.read(Place::Local(ctr), int);
                    let last = self.b.sint(32, range.right as i64);
                    let op = if dir < 0 { BinOp::Ge } else { BinOp::Le };
                    let c = self.b.bin(op, cur, last);
                    self.b.branch(c, body_blk, exit);
                    self.b.switch_to(body_blk);
                    let cur = self.b.read(Place::Local(ctr), int);
                    self.b.write(
                        BodyBuilder::index(Place::Local(l), cur),
                        v,
                        WriteKind::Blocking,
                    );
                    let step = self.b.sint(32, dir);
                    let next = self.b.bin(BinOp::Add, cur, step);
                    let next = self.fit(next, int);
                    self.b.write(Place::Local(ctr), next, WriteKind::Blocking);
                    self.b.jump(cond_blk);
                    self.b.switch_to(exit);
                    return self.b.read(Place::Local(l), ty);
                }
                for (i, el) in elems.iter().enumerate() {
                    let el = if scalar {
                        Self::recursive_default_leaf(e, *el, &elems).unwrap_or(*el)
                    } else {
                        *el
                    };
                    let v = self.expr(el);
                    let v = if scalar { self.fit(v, elem) } else { v };
                    let idx = self.b.sint(32, range.left as i64 + dir * i as i64);
                    writes.push((BodyBuilder::index(Place::Local(l), idx), v));
                }
            }
            carc_ir::Type::Queue { elem, .. } | carc_ir::Type::Dynamic { elem } => {
                let items: Vec<(ValueId, bool)> = elems
                    .iter()
                    .map(|el| {
                        let v = self.expr(*el);
                        (self.fit(v, elem), false)
                    })
                    .collect();
                self.set_loc(sp);
                return self.b.emit(ty, Op::Build(items));
            }
            carc_ir::Type::Bits { .. } => {
                // A packed struct or array: the elements, most significant first, side by side.
                let vs: Vec<ValueId> = elems.iter().map(|el| self.expr(*el)).collect();
                if vs.is_empty() || vs.iter().any(|v| self.bi(*v).is_none()) {
                    self.unsup(sp, "assignment pattern with these elements");
                    return self.poison(ty);
                }
                self.set_loc(sp);
                let v = self.b.concat(&vs);
                return self.fit(v, ty);
            }
            // `'{"a": 1, "b": 2}`: the keyed elements (7.9.11). A `default:` value is a property of
            // the array (read of a missing key) that the container model does not have.
            carc_ir::Type::Assoc { elem, key } => {
                if let Some(d) = e.structured_pattern_default_setter() {
                    let v = self.expr(d);
                    let v = self.fit(v, elem);
                    let void = self.b.types().void();
                    self.set_loc(sp);
                    self.b.emit(
                        void,
                        Op::Agg {
                            op: AggOp::SetDefault,
                            target: Place::Local(l),
                            args: vec![v],
                            with: None,
                        },
                    );
                }
                for st in e.structured_pattern_index_setters() {
                    let k = self.expr(st.index());
                    let k = match key {
                        Some(kt) => self.fit(k, kt),
                        None => k,
                    };
                    let v = self.expr(st.expr());
                    let v = self.fit(v, elem);
                    writes.push((BodyBuilder::index(Place::Local(l), k), v));
                }
            }
            _ => {
                self.unsup(sp, "assignment pattern for this type");
                return self.poison(ty);
            }
        }
        self.set_loc(sp);
        for (p, v) in writes {
            self.b.write(p, v, WriteKind::Blocking);
        }
        self.b.read(Place::Local(l), ty)
    }

    /// `'{default: '{default: 7}}` over a multi-dimensional array: slang applies the nested
    /// default again at the leaves, so each scalar element is a bit-level `'{default: 7}` (all
    /// ones) of the synthesised row pattern `row`. Verilator applies the inner default to the
    /// scalar (`t_array_pattern_default_recursive`); that is the value under the conversion.
    /// The leaves of a synthesised row are one expression repeated, so they share a source range;
    /// written elements do not.
    fn recursive_default_leaf(
        row: Expression<'d>,
        el: Expression<'d>,
        all: &[Expression<'d>],
    ) -> Option<Expression<'d>> {
        if el.kind() != EK::StructuredAssignmentPattern
            || row.kind() != EK::SimpleAssignmentPattern
            || all.len() < 2
            || all.iter().any(|o| o.source_range() != el.source_range())
        {
            return None;
        }
        let first = el.pattern_elements().into_iter().next()?;
        (first.kind() == EK::Conversion)
            .then(|| first.conversion_operand())
            .flatten()
    }

    /// `{a, b, c}` building a queue or dynamic array; an operand that is itself an array is
    /// spread into its elements.
    fn array_concat(&mut self, ops: &[Expression<'d>], ty: TypeId) -> ValueId {
        let elem = match self.b.types().get(ty).clone() {
            carc_ir::Type::Queue { elem, .. } | carc_ir::Type::Dynamic { elem } => Some(elem),
            _ => None,
        };
        let Some(elem) = elem else {
            if let carc_ir::Type::Unpacked { elem, range } = self.b.types().get(ty).clone() {
                return self.fixed_array_concat(ops, ty, elem, range);
            }
            self.unsup(
                ops.first()
                    .map_or_else(Default::default, |o| o.source_range()),
                "concatenation building a fixed-size array",
            );
            return self.poison(ty);
        };
        let items: Vec<(ValueId, bool)> = ops
            .iter()
            .map(|o| {
                let v = self.expr(*o);
                if self.b.ty(v) == elem || self.bi(v).is_some() {
                    (self.fit(v, elem), false)
                } else {
                    (v, true)
                }
            })
            .collect();
        self.b.emit(ty, Op::Build(items))
    }

    /// `{a, 5, b}` building a fixed-size unpacked array (LRM 10.10, 7.4): each operand is an
    /// element or an unpacked array whose elements are spliced in, in order.
    fn fixed_array_concat(
        &mut self,
        ops: &[Expression<'d>],
        ty: TypeId,
        elem: TypeId,
        range: carc_ir::Range,
    ) -> ValueId {
        let dst = self.b.local("$acat", ty);
        let step: i64 = if range.left >= range.right { -1 } else { 1 };
        let total = i64::from(range.len());
        let mut k: i64 = 0;
        for o in ops {
            let v = self.expr(*o);
            let vt = self.b.ty(v);
            let src = match self.b.types().get(vt).clone() {
                carc_ir::Type::Unpacked {
                    elem: se,
                    range: sr,
                } if vt != elem => Some((se, sr)),
                _ => None,
            };
            match src {
                None => {
                    if k < total {
                        let x = self.fit(v, elem);
                        let i = self.b.sint(32, i64::from(range.left) + k * step);
                        self.b.write(
                            BodyBuilder::index(Place::Local(dst), i),
                            x,
                            WriteKind::Blocking,
                        );
                    }
                    k += 1;
                }
                Some((se, sr)) => {
                    let tmp = self.b.local("$acat_src", vt);
                    self.b.write(Place::Local(tmp), v, WriteKind::Blocking);
                    let sstep: i64 = if sr.left >= sr.right { -1 } else { 1 };
                    for j in 0..i64::from(sr.len()) {
                        if k >= total {
                            break;
                        }
                        let si = self.b.sint(32, i64::from(sr.left) + j * sstep);
                        let x = self.b.read(BodyBuilder::index(Place::Local(tmp), si), se);
                        let x = self.fit(x, elem);
                        let di = self.b.sint(32, i64::from(range.left) + k * step);
                        self.b.write(
                            BodyBuilder::index(Place::Local(dst), di),
                            x,
                            WriteKind::Blocking,
                        );
                        k += 1;
                    }
                }
            }
        }
        self.b.read(Place::Local(dst), ty)
    }

    fn packed_select(
        &mut self,
        e: Expression<'d>,
        base: Expression<'d>,
        bt: &Type<'d>,
        ty: TypeId,
    ) -> ValueId {
        let wild = self.cur_wild;
        let mut v = self.expr(base);
        let Some((lsb, w)) = self.select_geometry(e, bt) else {
            return self.poison(ty);
        };
        self.set_loc(e.source_range());
        if wild
            && !self.cx.mode.four_state
            && let Some(i) = self.bi(v)
            && !i.four_state
        {
            // A case item reads an out-of-range select as X, not as the `--x-assign` value
            // (V3Unknown.cpp:417-435 builds the X after the item is exempt from conversion).
            v = self.b.cast(v, i.signed, true);
        }
        self.b.extract(v, lsb, w)
    }

    fn conversion(&mut self, e: Expression<'d>, t: &Type<'d>, ty: TypeId) -> ValueId {
        // `const'(x)` in a procedural concurrent assertion keeps the value x has when the statement
        // is reached, not the sampled one (16.14.6.1).
        if self.sampled && !self.live_sampled && e.conversion_is_const_cast() == Some(true) {
            self.sampled = false;
            let v = self.conversion(e, t, ty);
            self.sampled = true;
            return v;
        }
        let sp = e.source_range();
        let Some(op) = e.conversion_operand() else {
            return self.poison(ty);
        };
        let Some(st) = op.expr_type() else {
            return self.poison(ty);
        };
        let (st, tc) = (st.canonical(), t.canonical());
        if op.kind() == EK::UnboundedLiteral {
            let v = self.queue_last_index(op);
            return self.convert(v, ty);
        }
        if tc.is_string() && op.kind() == EK::StringLiteral {
            let s = op.string_literal_value().unwrap_or_default();
            return self.b.konst(ty, Const::Str(s));
        }
        if op.kind() == EK::Streaming
            && !crate::randomize::dyn_stream_disabled()
            && (!self.static_stream(op) || !tc.is_integral())
        {
            let Some(sv) = self.dyn_stream(op) else {
                return self.poison(ty);
            };
            return self.stream_to(sv, ty);
        }
        if op.kind() == EK::Streaming && tc.is_integral() {
            // The stream is left-aligned in a wider target (LRM 11.4.14.3).
            let v = self.streaming(op, ty);
            let (sw, tw) = (self.bi(v).map_or(0, |i| i.width), tc.bit_width() as u32);
            self.set_loc(sp);
            let v = if sw < tw {
                let zt = self.b.types().bits(tw - sw, false, false);
                let z = self.b.konst(zt, Const::uint(tw - sw, 0));
                self.b.concat(&[v, z])
            } else {
                v
            };
            return self.convert(v, ty);
        }
        if st.is_null() && tc.is_class() {
            return self.b.konst(ty, Const::Null);
        }
        if st.is_null() && tc.is_event() {
            // the null event: object 0
            let ht = self.b.types().bits(32, false, false);
            return self.b.konst(ht, Const::uint(32, 0));
        }
        if st.is_null() && tc.is_chandle() {
            self.set_loc(sp);
            return self.b.konst(ty, Const::uint(64, 0));
        }
        if tc.is_virtual_interface() {
            self.set_loc(sp);
            return if st.is_null() {
                self.b.konst(ty, Const::uint(32, 0))
            } else if st.is_virtual_interface() {
                self.expr(op)
            } else {
                self.vif_handle(op, ty)
            };
        }
        let v = self.expr(op);
        self.set_loc(sp);
        if st.is_class() && tc.is_class() {
            // Upcast (slang only inserts conversions that always succeed).
            return match self.cx.classes.class_of(&tc) {
                Some(c) if self.b.ty(v) != ty => self.b.emit(ty, Op::DownCast(v, c)),
                _ => v,
            };
        }
        if st.is_integral() && tc.is_integral() {
            // A signed operand of an unsigned expression is zero-extended (LRM 11.8.2). Only a
            // propagated conversion (kind 1) is such an operand; a cast or an assignment
            // extends by the operand's own signedness (LRM 6.24.1, 10.7).
            let widens = e.conversion_kind() == Some(1)
                && self
                    .b
                    .types()
                    .bits_info(ty)
                    .zip(self.bi(v))
                    .is_some_and(|(t, s)| t.width > s.width && s.signed && !t.signed);
            let v = if widens {
                let i = self.b.info(v);
                self.b.cast(v, false, i.four_state)
            } else {
                v
            };
            self.convert(v, ty)
        } else if st.is_floating() && tc.is_floating() {
            self.round_short(v, ty, tc.bit_width() == 32)
        } else if st.is_integral() && tc.is_floating() {
            let r = self.b.emit(ty, Op::IntToReal(v));
            self.round_short(r, ty, tc.bit_width() == 32)
        } else if st.is_floating() && tc.is_integral() {
            let w = tc.bit_width() as u32;
            let it = self.b.types().bits(w, tc.is_signed(), false);
            let r = self.b.emit(it, Op::RealToInt(v));
            self.convert(r, ty)
        } else if st.is_string() && tc.is_string() {
            v
        } else if st.is_integral() && tc.is_string() {
            self.as_string_value(v)
        } else if st.is_string() && tc.is_integral() {
            self.b.emit(ty, Op::Str(StrOp::ToBits, vec![v]))
        } else if st.is_null() && tc.is_covergroup() {
            // A covergroup handle: 0 is null.
            self.poison(ty)
        } else if st.is_unpacked_array() && tc.is_unpacked_array() {
            if self.b.ty(v) == ty {
                return v;
            }
            let dynamic = matches!(
                self.b.types().get(ty),
                carc_ir::Type::Queue { .. } | carc_ir::Type::Dynamic { .. }
            );
            let vty = self.b.ty(v);
            let from_dyn = matches!(
                self.b.types().get(vty),
                carc_ir::Type::Queue { .. } | carc_ir::Type::Dynamic { .. }
            );
            if dynamic
                || (from_dyn && matches!(self.b.types().get(ty), carc_ir::Type::Unpacked { .. }))
            {
                self.b.emit(ty, Op::Build(vec![(v, true)]))
            } else {
                self.unsup(sp, "conversion between unpacked array types");
                self.poison(ty)
            }
        } else if let Some(r) = self.bitstream_cast(v, ty, sp) {
            r
        } else {
            self.unsup(
                sp,
                &format!(
                    "conversion from '{}' to '{}'",
                    st.to_sv_string(),
                    tc.to_sv_string()
                ),
            );
            self.poison(ty)
        }
    }

    fn unary(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(op) = e.unary_op() else {
            return self.poison(ty);
        };
        let Some(a) = e.operand() else {
            return self.poison(ty);
        };
        if matches!(
            op,
            UnaryOp::Preincrement
                | UnaryOp::Predecrement
                | UnaryOp::Postincrement
                | UnaryOp::Postdecrement
        ) {
            return self.incdec(e, op, a, ty);
        }
        let v = self.expr(a);
        self.set_loc(sp);
        let vt = self.b.ty(v);
        if let carc_ir::Type::Real(_) = self.b.types().get(vt).clone() {
            let rop = match op {
                UnaryOp::Plus => return v,
                UnaryOp::Minus => RealUnOp::Neg,
                UnaryOp::LogicalNot => RealUnOp::LogNot,
                _ => {
                    self.unsup(sp, "this operator on a real operand");
                    return self.poison(ty);
                }
            };
            return self.b.emit(ty, Op::RealUn(rop, v));
        }
        if !self.is_bits(vt) {
            self.unsup(sp, "unary operator on a non-integral operand");
            return self.poison(ty);
        }
        let uop = match op {
            UnaryOp::Plus => return v,
            UnaryOp::Minus => UnOp::Neg,
            UnaryOp::BitwiseNot => UnOp::Not,
            UnaryOp::BitwiseAnd => UnOp::RedAnd,
            UnaryOp::BitwiseOr => UnOp::RedOr,
            UnaryOp::BitwiseXor => UnOp::RedXor,
            UnaryOp::BitwiseNand => UnOp::RedNand,
            UnaryOp::BitwiseNor => UnOp::RedNor,
            UnaryOp::BitwiseXnor => UnOp::RedXnor,
            UnaryOp::LogicalNot => UnOp::LogNot,
            _ => unreachable!("handled above"),
        };
        self.b.un(uop, v)
    }

    fn incdec(&mut self, e: Expression<'d>, op: UnaryOp, a: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some((p, pty)) = self.place(a) else {
            return self.poison(ty);
        };
        if matches!(self.b.types().get(pty), carc_ir::Type::Real(_)) {
            // `++`/`--` on a real or shortreal change it by 1.0 (LRM 11.4.2).
            self.set_loc(sp);
            let short = a
                .expr_type()
                .is_some_and(|t| t.canonical().is_floating() && t.canonical().bit_width() == 32);
            let old = self.b.read(p.clone(), pty);
            let one = self.b.konst(pty, Const::Real(1.0));
            let rop = if matches!(op, UnaryOp::Preincrement | UnaryOp::Postincrement) {
                RealBinOp::Add
            } else {
                RealBinOp::Sub
            };
            let new = self.b.emit(pty, Op::RealBin(rop, old, one));
            let new = self.round_short(new, pty, short);
            self.b.assign(p, new);
            return if matches!(op, UnaryOp::Preincrement | UnaryOp::Predecrement) {
                new
            } else {
                old
            };
        }
        let Some(info) = self.b.types().bits_info(pty) else {
            self.unsup(sp, "increment of a non-integral variable");
            return self.poison(ty);
        };
        self.set_loc(sp);
        let old = self.b.read(p.clone(), pty);
        let one = self.b.konst(pty, Const::uint(info.width, 1));
        let bop = if matches!(op, UnaryOp::Preincrement | UnaryOp::Postincrement) {
            BinOp::Add
        } else {
            BinOp::Sub
        };
        let new = self.b.bin(bop, old, one);
        let new = self.fit(new, pty);
        self.b.assign(p, new);
        if matches!(op, UnaryOp::Preincrement | UnaryOp::Predecrement) {
            new
        } else {
            old
        }
    }

    /// `l && r`, `l || r`, `l -> r` where `r` calls a subroutine: `r` is evaluated only when `l`
    /// does not already decide the result (LRM 11.4.7).
    fn short_circuit(
        &mut self,
        op: BinaryOp,
        l: Expression<'d>,
        r: Expression<'d>,
        sp: SourceSpan,
    ) -> ValueId {
        let a = self.expr(l);
        let a = self.cond_bit(a);
        let t = self.b.ty(a);
        let res = self.b.local("$sc", t);
        let (eval, skip, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.set_loc(sp);
        // `r` is skipped only when `l` is a known value that decides the result: 1 for `||`, 0
        // for `&&` and `->`. An X or Z `l` decides nothing (`x && 0` is 0, `x && 1` is x), so `r`
        // runs and its side effects happen (LRM 11.4.7).
        let decides = self
            .b
            .konst(t, Const::uint(1, u64::from(op == BinaryOp::LogicalOr)));
        let skip_if = self.b.bin(BinOp::CaseEq, a, decides);
        self.b.branch(skip_if, skip, eval);
        self.b.switch_to(eval);
        let bv = self.expr(r);
        let bv = self.cond_bit(bv);
        let bop = match op {
            BinaryOp::LogicalAnd => BinOp::LogAnd,
            BinaryOp::LogicalOr => BinOp::LogOr,
            _ => BinOp::LogImpl,
        };
        let v = self.b.bin(bop, a, bv);
        let v = self.fit(v, t);
        self.b.write(Place::Local(res), v, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(skip);
        // The deciding constant: `&&` skipped is 0, `||` skipped is 1, `->` skipped is 1.
        let k = self
            .b
            .konst(t, Const::uint(1, u64::from(op != BinaryOp::LogicalAnd)));
        self.b.write(Place::Local(res), k, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        self.set_loc(sp);
        self.b.read(Place::Local(res), t)
    }

    fn binary(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let (Some(op), Some(l), Some(r)) = (e.binary_op(), e.left(), e.right()) else {
            return self.poison(ty);
        };
        let wild = matches!(
            op,
            BinaryOp::CaseEquality
                | BinaryOp::CaseInequality
                | BinaryOp::WildcardEquality
                | BinaryOp::WildcardInequality
        );
        let is_vif = |x: Expression<'d>| {
            x.expr_type()
                .is_some_and(|t| t.canonical().is_virtual_interface() || t.canonical().is_chandle())
        };
        let is_chandle =
            |x: Expression<'d>| x.expr_type().is_some_and(|t| t.canonical().is_chandle());
        if matches!(
            op,
            BinaryOp::LogicalAnd | BinaryOp::LogicalOr | BinaryOp::LogicalImplication
        ) && crate::stmt::needs_lazy(r)
            && !l.expr_type().is_some_and(|t| t.canonical().is_floating())
            && !r.expr_type().is_some_and(|t| t.canonical().is_floating())
        {
            return self.short_circuit(op, l, r, sp);
        }
        let is_ev = |x: Expression<'d>| x.expr_type().is_some_and(|t| t.canonical().is_event());
        let (a, b) = if is_ev(l) || is_ev(r) {
            // events compare as objects: the object numbers, `null` being 0
            let h = |me: &mut Self, x: Expression<'d>| match me.ev_value(x) {
                Some(v) => v,
                None => me.expr(x),
            };
            (h(self, l), h(self, r))
        } else if is_vif(l) || is_vif(r) {
            // `vif == null`: the null side is the zero handle.
            let h = |me: &mut Self, x: Expression<'d>| {
                if x.expr_type().is_some_and(|t| t.canonical().is_null()) {
                    let w = if is_chandle(l) || is_chandle(r) {
                        64
                    } else {
                        32
                    };
                    let t = me.b.types().bits(w, false, false);
                    me.b.konst(t, Const::uint(w, 0))
                } else {
                    me.expr(x)
                }
            };
            (h(self, l), h(self, r))
        } else if wild {
            (self.expr_wild(l), self.expr_wild(r))
        } else {
            (self.expr(l), self.expr(r))
        };
        self.set_loc(sp);
        if !is_ev(l)
            && !is_ev(r)
            && l.expr_type()
                .is_some_and(|t| t.canonical().is_class() || t.canonical().is_null())
        {
            let ne = matches!(op, BinaryOp::Inequality | BinaryOp::CaseInequality);
            return self.handle_compare(a, b, ne, ty);
        }
        let (at, bt) = (self.b.ty(a), self.b.ty(b));
        let is_real =
            |me: &mut Self, t: TypeId| matches!(me.b.types().get(t), carc_ir::Type::Real(_));
        if is_real(self, at) || is_real(self, bt) {
            use BinaryOp as B;
            // `&& || -> <->` take one real and one integral operand too (LRM 11.3.1, Table 11-1):
            // each side is reduced to its truth value first (nonzero is true).
            let lop = match op {
                B::LogicalAnd => Some(BinOp::LogAnd),
                B::LogicalOr => Some(BinOp::LogOr),
                B::LogicalImplication => Some(BinOp::LogImpl),
                B::LogicalEquivalence => Some(BinOp::LogEquiv),
                _ => None,
            };
            if let Some(lop) = lop {
                let (ta, tb) = (self.cond_bit(a), self.cond_bit(b));
                let v = self.b.bin(lop, ta, tb);
                return self.fit(v, ty);
            }
            // Table 11-1: `===`, `!==`, `==?` and `!=?` do not take a real operand.
            if self.cx.mode.lrm_strict
                && matches!(
                    op,
                    B::CaseEquality
                        | B::CaseInequality
                        | B::WildcardEquality
                        | B::WildcardInequality
                )
            {
                self.lrm_error(
                    sp,
                    "LRM-11.3.1",
                    "case and wildcard equality are not defined for real operands",
                );
                return self.poison(ty);
            }
            let rop = match op {
                B::Add => RealBinOp::Add,
                B::Subtract => RealBinOp::Sub,
                B::Multiply => RealBinOp::Mul,
                B::Divide => RealBinOp::Div,
                B::Power => RealBinOp::Pow,
                B::Equality | B::CaseEquality => RealBinOp::Eq,
                B::Inequality | B::CaseInequality => RealBinOp::Ne,
                B::LessThan => RealBinOp::Lt,
                B::LessThanEqual => RealBinOp::Le,
                B::GreaterThan => RealBinOp::Gt,
                B::GreaterThanEqual => RealBinOp::Ge,
                B::LogicalAnd => RealBinOp::LogAnd,
                B::LogicalOr => RealBinOp::LogOr,
                _ => {
                    self.unsup(sp, "this operator on real operands");
                    return self.poison(ty);
                }
            };
            let r = self.b.emit(ty, Op::RealBin(rop, a, b));
            // 11.8.1: the type of the expression does not depend on where it is assigned, so
            // `real z = sx * sy` of two shortreals is a single-precision product although slang
            // converts the operands to the real of the target. Look through those conversions.
            let orig = |mut x: Expression<'d>| -> Option<Type<'d>> {
                // implicit (0) and propagated (1) conversions only: an explicit cast is a type
                while matches!(x.conversion_kind(), Some(0 | 1))
                    && let Some(o) = x.conversion_operand()
                {
                    x = o;
                }
                x.expr_type()
            };
            let (lt, rt) = (orig(l), e.right().and_then(orig));
            let f32t = |t: &Option<Type<'d>>| {
                t.as_ref()
                    .is_some_and(|t| t.canonical().is_floating() && t.canonical().bit_width() == 32)
            };
            let f64t = |t: &Option<Type<'d>>| {
                t.as_ref()
                    .is_some_and(|t| t.canonical().is_floating() && t.canonical().bit_width() != 32)
            };
            let short = (f32t(&lt) || f32t(&rt)) && !f64t(&lt) && !f64t(&rt);
            return self.round_short(r, ty, short);
        }
        if let Some(v) = self.string_binary(op, a, b, ty) {
            return v;
        }
        if matches!(
            op,
            BinaryOp::Equality
                | BinaryOp::Inequality
                | BinaryOp::CaseEquality
                | BinaryOp::CaseInequality
        ) && let Some(v) = self.unpacked_compare(
            a,
            b,
            matches!(op, BinaryOp::Inequality | BinaryOp::CaseInequality),
            ty,
        ) {
            return v;
        }
        if !self.is_bits(at) || !self.is_bits(bt) {
            let (lt, rt) = (
                l.expr_type().map(|t| t.to_sv_string()).unwrap_or_default(),
                r.expr_type().map(|t| t.to_sv_string()).unwrap_or_default(),
            );
            self.unsup(
                sp,
                &format!(
                    "binary operator {op:?} on non-integral operands (strings, aggregates): {lt} and {rt}"
                ),
            );
            return self.poison(ty);
        }
        use BinaryOp as B;
        let bop = match op {
            B::Add => BinOp::Add,
            B::Subtract => BinOp::Sub,
            B::Multiply => BinOp::Mul,
            B::Divide => BinOp::Div,
            B::Mod => BinOp::Mod,
            B::BinaryAnd => BinOp::And,
            B::BinaryOr => BinOp::Or,
            B::BinaryXor => BinOp::Xor,
            B::BinaryXnor => BinOp::Xnor,
            B::Equality => BinOp::Eq,
            B::Inequality => BinOp::Ne,
            B::CaseEquality => BinOp::CaseEq,
            B::CaseInequality => BinOp::CaseNe,
            B::GreaterThanEqual => BinOp::Ge,
            B::GreaterThan => BinOp::Gt,
            B::LessThanEqual => BinOp::Le,
            B::LessThan => BinOp::Lt,
            B::WildcardEquality => BinOp::WildEq,
            B::WildcardInequality => BinOp::WildNe,
            B::LogicalAnd => BinOp::LogAnd,
            B::LogicalOr => BinOp::LogOr,
            B::LogicalImplication => BinOp::LogImpl,
            B::LogicalEquivalence => BinOp::LogEquiv,
            B::LogicalShiftLeft | B::ArithmeticShiftLeft => BinOp::Shl,
            B::LogicalShiftRight => BinOp::Shr,
            B::ArithmeticShiftRight => BinOp::AShr,
            B::Power => BinOp::Pow,
        };
        let (a, b) = if matches!(
            bop,
            BinOp::LogAnd | BinOp::LogOr | BinOp::LogImpl | BinOp::LogEquiv
        ) {
            (self.cond_bit(a), self.cond_bit(b))
        } else if !matches!(bop, BinOp::Shl | BinOp::Shr | BinOp::AShr | BinOp::Pow) {
            // slang converted both sides to the common type; keep the widths equal regardless.
            let ai = self.b.info(a);
            let bi = self.b.info(b);
            if ai.width == bi.width {
                (a, b)
            } else {
                let w = ai.width.max(bi.width);
                let t =
                    self.b
                        .types()
                        .bits(w, ai.signed && bi.signed, ai.four_state || bi.four_state);
                (self.convert(a, t), self.convert(b, t))
            }
        } else {
            (a, b)
        };
        if matches!(bop, BinOp::CaseEq | BinOp::CaseNe)
            && let Some(v) = self.xor_x_compare(bop == BinOp::CaseNe, a, b)
        {
            return v;
        }
        self.b.bin(bop, a, b)
    }

    /// `(^x) === 1'bx` is `$isunknown(x)` and `(^x) !== 1'bx` its negation: a reduction XOR (XNOR) is `x` exactly
    /// when an operand bit is `x` or `z` (IEEE 1800-2023 11.4.9), and the result is never `z`. The unknown-bit test
    /// holds no X constant, so a unit with the check keeps a fast body (lane v9-sva2: the `sirv_gnrl_xchecker` of
    /// E203). `CARC_NO_ISUNKNOWN_FOLD=1` keeps the comparison.
    fn xor_x_compare(&mut self, ne: bool, a: ValueId, b: ValueId) -> Option<ValueId> {
        if std::env::var_os("CARC_NO_ISUNKNOWN_FOLD").is_some() {
            return None;
        }
        let (ai, bi) = (self.b.info(a), self.b.info(b));
        if ai.width != 1 || bi.width != 1 {
            return None;
        }
        let body = self.b.body();
        let is_x = matches!(
            &body.values[b].op,
            carc_ir::Op::Const(Const::Bits(c))
                if c.width == 1 && c.unknown.first() == Some(&1) && c.value.first() == Some(&0)
        );
        if !is_x {
            return None;
        }
        let mut r = a;
        while let carc_ir::Op::Cast(x) | carc_ir::Op::ZExt(x) = body.values[r].op {
            if self.b.info(x).width != 1 {
                return None;
            }
            r = x;
        }
        let carc_ir::Op::Un(carc_ir::UnOp::RedXor | carc_ir::UnOp::RedXnor, x) = body.values[r].op
        else {
            return None;
        };
        if !self.b.info(x).four_state {
            return None;
        }
        let bt = self.b.types().bits(1, false, false);
        let u = self.sys_emit(bt, carc_ir::SysFn::IsUnknown, vec![carc_ir::Arg::Val(x)]);
        Some(if ne {
            self.b.un(carc_ir::UnOp::LogNot, u)
        } else {
            u
        })
    }

    /// How the value range `it` (`ops` its two bounds) is written: 0 `[a:b]`, 1 `[a +/- b]`,
    /// 2 `[a +%- b]`. The binding does not expose slang's range kind, so it is read from the
    /// source text between the two bounds.
    fn value_range_kind(&self, it: Expression<'d>, ops: &[Expression<'d>]) -> u8 {
        let text = |e: Expression<'d>| {
            self.cx
                .design
                .syntax_trees()
                .iter()
                .find_map(|t| e.syntax(t).map(|n| strip_comments(&n.text())))
        };
        let (Some(whole), Some(l), Some(r)) = (text(it), text(ops[0]), text(ops[1])) else {
            return 0;
        };
        let Some(lp) = whole.find(l.as_str()) else {
            return 0;
        };
        let after = &whole[lp + l.len()..];
        let Some(rp) = after.rfind(r.as_str()) else {
            return 0;
        };
        let mid = &after[..rp];
        if mid.contains("+/-") {
            1
        } else if mid.contains("+%-") {
            2
        } else {
            0
        }
    }

    /// The bounds `[low:high]` of the tolerance range `[a +/- b]` (`rel` false) or
    /// `[a +%- b]` (`rel` true), IEEE 1800-2023 11.4.13: the offset is `type(a)'(b)` or
    /// `type(a)'(a*b/100.0)`, converted to an integral `a` by truncation, and the two bounds
    /// are swapped when needed so that `low <= high`.
    fn tolerance_bounds(
        &mut self,
        a: ValueId,
        b: ValueId,
        rel: bool,
        sp: SourceSpan,
    ) -> (ValueId, ValueId) {
        self.set_loc(sp);
        let (at, bt) = (self.b.ty(a), self.b.ty(b));
        let is_real =
            |me: &mut Self, t: TypeId| matches!(me.b.types().get(t), carc_ir::Type::Real(_));
        let a_real = is_real(self, at);
        let rt = self.b.types().real();
        let tol = if rel {
            let ar = if a_real {
                a
            } else {
                self.b.emit(rt, Op::IntToReal(a))
            };
            let br = if is_real(self, bt) {
                b
            } else {
                self.b.emit(rt, Op::IntToReal(b))
            };
            let prod = self.b.emit(rt, Op::RealBin(RealBinOp::Mul, ar, br));
            let h = self.b.konst(rt, Const::Real(100.0));
            let q = self.b.emit(rt, Op::RealBin(RealBinOp::Div, prod, h));
            if a_real {
                q
            } else {
                // truncation toward zero, not the rounding of a real-to-integral cast
                self.real_trunc_to_int(q, at)
            }
        } else if a_real {
            if is_real(self, bt) {
                b
            } else {
                self.b.emit(rt, Op::IntToReal(b))
            }
        } else if is_real(self, bt) {
            // the offset of an integral `a` is truncated, not rounded (11.4.13)
            self.real_trunc_to_int(b, at)
        } else {
            self.convert(b, at)
        };
        let (lo, hi) = if a_real {
            (
                self.b.emit(at, Op::RealBin(RealBinOp::Sub, a, tol)),
                self.b.emit(at, Op::RealBin(RealBinOp::Add, a, tol)),
            )
        } else {
            (
                self.b.bin(BinOp::Sub, a, tol),
                self.b.bin(BinOp::Add, a, tol),
            )
        };
        if a_real {
            // (a mux of reals does not exist: the caller tests both orders)
            return (lo, hi);
        }
        let in_order = self.b.bin(BinOp::Le, lo, hi);
        (self.b.mux(in_order, lo, hi), self.b.mux(in_order, hi, lo))
    }

    /// `x inside {...}` where the left operand or an item is real or shortreal: equality for
    /// value items and `<=` / `>=` for ranges, all on reals (IEEE 1800-2023 11.4.13). `$` is an
    /// infinite bound.
    fn inside_real(
        &mut self,
        sp: SourceSpan,
        set: &[Expression<'d>],
        lv: ValueId,
        ty: TypeId,
    ) -> ValueId {
        let bit = self.b.types().bits(1, false, false);
        let rt = self.b.types().real();
        let is_float =
            |x: Expression<'d>| x.expr_type().is_some_and(|t| t.canonical().is_floating());
        let to_real = |me: &mut Self, v: ValueId| {
            let t = me.b.ty(v);
            if matches!(me.b.types().get(t), carc_ir::Type::Real(_)) {
                v
            } else {
                me.real_int_convert(v, rt)
            }
        };
        let lv = to_real(self, lv);
        let mut acc = self.b.uint(1, 0);
        for it in set.iter().copied() {
            if it.kind() != EK::ValueRange
                && it.expr_type().is_some_and(|t| {
                    let t = t.canonical();
                    t.is_unpacked_array() || t.is_queue() || t.is_associative_array()
                })
            {
                self.unsup(it.source_range(), "an array item in a real `inside`");
                return self.poison(ty);
            }
            let hit = if it.kind() == EK::ValueRange {
                let ops = it.operands();
                if ops.len() != 2 {
                    self.unsup(it.source_range(), "inside range form");
                    return self.poison(ty);
                }
                let (lo_open, hi_open) = (is_unbounded(ops[0]), is_unbounded(ops[1]));
                let (lo, hi) = if lo_open || hi_open {
                    let lo = if lo_open {
                        self.b.konst(rt, Const::Real(f64::NEG_INFINITY))
                    } else {
                        let v = self.expr(ops[0]);
                        to_real(self, v)
                    };
                    let hi = if hi_open {
                        self.b.konst(rt, Const::Real(f64::INFINITY))
                    } else {
                        let v = self.expr(ops[1]);
                        to_real(self, v)
                    };
                    (lo, hi)
                } else {
                    let (a, b) = (self.expr(ops[0]), self.expr(ops[1]));
                    match self.value_range_kind(it, &ops) {
                        0 => (to_real(self, a), to_real(self, b)),
                        k => {
                            // the range has the type of `a`: an integral `a` truncates the offset
                            let (lo, hi) = self.tolerance_bounds(a, b, k == 2, it.source_range());
                            (to_real(self, lo), to_real(self, hi))
                        }
                    }
                };
                self.set_loc(sp);
                let ge = self.b.emit(bit, Op::RealBin(RealBinOp::Ge, lv, lo));
                let le = self.b.emit(bit, Op::RealBin(RealBinOp::Le, lv, hi));
                let fwd = self.b.bin(BinOp::LogAnd, ge, le);
                if self.value_range_kind(it, &ops) != 0 && is_float(ops[0]) {
                    // the bounds of a real tolerance range come unordered
                    let ge = self.b.emit(bit, Op::RealBin(RealBinOp::Ge, lv, hi));
                    let le = self.b.emit(bit, Op::RealBin(RealBinOp::Le, lv, lo));
                    let rev = self.b.bin(BinOp::LogAnd, ge, le);
                    self.b.bin(BinOp::LogOr, fwd, rev)
                } else {
                    fwd
                }
            } else {
                let v = self.expr(it);
                let v = to_real(self, v);
                self.set_loc(sp);
                self.b.emit(bit, Op::RealBin(RealBinOp::Eq, lv, v))
            };
            acc = self.b.bin(BinOp::LogOr, acc, hit);
        }
        self.fit(acc, ty)
    }

    /// `s inside {"a", "b"}` on a string: true when `s` equals one of the items (IEEE 1800-2023
    /// 11.4.13; a string has no ranges, so only value items are accepted).
    fn inside_string(
        &mut self,
        sp: SourceSpan,
        set: &[Expression<'d>],
        lv: ValueId,
        ty: TypeId,
    ) -> ValueId {
        let bit = self.b.types().bits(1, false, false);
        let mut acc = self.b.uint(1, 0);
        for it in set.iter().copied() {
            if it.kind() == EK::ValueRange {
                let ops = it.operands();
                if ops.len() != 2 || self.value_range_kind(it, &ops) != 0 {
                    self.unsup(it.source_range(), "range item in a string `inside`");
                    return self.poison(ty);
                }
                // `["lo":"hi"]` holds the strings between the bounds, inclusive (11.4.13).
                let (lo, hi) = (self.expr(ops[0]), self.expr(ops[1]));
                let (lo, hi) = (self.as_string_value(lo), self.as_string_value(hi));
                self.set_loc(sp);
                let ge = self.b.emit(bit, Op::Str(StrOp::Ge, vec![lv, lo]));
                let le = self.b.emit(bit, Op::Str(StrOp::Le, vec![lv, hi]));
                let both = self.b.bin(BinOp::LogAnd, ge, le);
                acc = self.b.bin(BinOp::LogOr, acc, both);
                continue;
            }
            if it.expr_type().is_some_and(|t| {
                let t = t.canonical();
                t.is_unpacked_array() || t.is_queue() || t.is_associative_array()
            }) {
                let av = self.expr(it);
                acc = self.inside_arrays(lv, &[av], acc, sp);
                continue;
            }
            let v = self.expr(it);
            let v = self.as_string_value(v);
            self.set_loc(sp);
            let eq = self.b.emit(bit, Op::Str(StrOp::Eq, vec![lv, v]));
            acc = self.b.bin(BinOp::LogOr, acc, eq);
        }
        self.fit(acc, ty)
    }

    fn inside(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(l) = inside_left_of(e) else {
            return self.poison(ty);
        };
        let lv = self.expr(l);
        self.inside_set(sp, lv, Some(l), &inside_items(e), ty)
    }

    /// `lv inside {items}`: `left` is the source expression of `lv` (its type decides real
    /// comparisons), `items` the set; also used by `case ... inside`.
    pub(crate) fn inside_set(
        &mut self,
        sp: SourceSpan,
        lv: ValueId,
        left: Option<Expression<'d>>,
        set: &[Expression<'d>],
        ty: TypeId,
    ) -> ValueId {
        let is_float =
            |x: Expression<'d>| x.expr_type().is_some_and(|t| t.canonical().is_floating());
        // `==` / `<=` / `>=` apply when any operand is real or shortreal (11.4.13): the
        // integral operands convert to real.
        if left.is_some_and(is_float)
            || set.iter().any(|it| {
                if it.kind() == EK::ValueRange {
                    it.operands().iter().any(|o| is_float(*o))
                } else {
                    is_float(*it)
                }
            })
        {
            return self.inside_real(sp, set, lv, ty);
        }
        let li = self.bi(lv);
        let Some(li) = li else {
            let lt = self.b.ty(lv);
            if matches!(self.b.types().get(lt), carc_ir::Type::String) {
                return self.inside_string(sp, set, lv, ty);
            }
            self.unsup(sp, "inside on a non-integral value");
            return self.poison(ty);
        };
        let mut items = Vec::new();
        let mut w = li.width;
        let mut signed = li.signed;
        let mut fs = li.four_state;
        enum Raw {
            V(ValueId),
            R(ValueId, ValueId),
            /// A bound written `$`: open on that side (`[$:hi]` is `<= hi`).
            Open(Option<ValueId>, Option<ValueId>),
        }
        let mut raw = Vec::new();
        let mut arrays: Vec<ValueId> = Vec::new();
        for it in set.iter().copied() {
            // An unpacked array (queue, dynamic, associative) in the set stands for its
            // elements (LRM 11.4.13).
            if it.kind() != EK::ValueRange
                && it.expr_type().is_some_and(|t| {
                    let t = t.canonical();
                    t.is_unpacked_array() || t.is_queue() || t.is_associative_array()
                })
            {
                arrays.push(self.expr(it));
                continue;
            }
            if it.kind() == EK::ValueRange {
                let ops = it.operands();
                if ops.len() != 2 {
                    self.unsup(it.source_range(), "inside range form");
                    return self.poison(ty);
                }
                let (lo_open, hi_open) = (is_unbounded(ops[0]), is_unbounded(ops[1]));
                if lo_open || hi_open {
                    let lo = (!lo_open).then(|| self.expr(ops[0]));
                    let hi = (!hi_open).then(|| self.expr(ops[1]));
                    raw.push(Raw::Open(lo, hi));
                    continue;
                }
                let (a, b) = (self.expr(ops[0]), self.expr(ops[1]));
                match self.value_range_kind(it, &ops) {
                    0 => raw.push(Raw::R(a, b)),
                    k => {
                        let (lo, hi) = self.tolerance_bounds(a, b, k == 2, it.source_range());
                        raw.push(Raw::R(lo, hi));
                    }
                }
            } else {
                raw.push(Raw::V(self.expr_wild(it)));
            }
        }
        for r in &raw {
            let vs: Vec<ValueId> = match r {
                Raw::V(v) => vec![*v],
                Raw::R(a, b) => vec![*a, *b],
                Raw::Open(a, b) => a.iter().chain(b.iter()).copied().collect(),
            };
            for v in vs {
                let Some(i) = self.bi(v) else {
                    self.unsup(sp, "inside item of this type");
                    return self.poison(ty);
                };
                w = w.max(i.width);
                signed &= i.signed;
                fs |= i.four_state;
            }
        }
        let ct = self.b.types().bits(w, signed, fs);
        let lv2 = self.convert(lv, ct);
        for r in raw {
            match r {
                Raw::V(v) => items.push(InsideItem::Value(self.convert(v, ct))),
                Raw::R(a, b) => {
                    let (a, b) = (self.convert(a, ct), self.convert(b, ct));
                    items.push(InsideItem::Range(a, b));
                }
                Raw::Open(a, b) => {
                    // The open side is the smallest / largest value of the common type.
                    let (lo, hi) = bounds_of(w, signed);
                    let mk = |this: &mut Self, v: Option<ValueId>, open: (i128, bool)| match v {
                        Some(v) => this.convert(v, ct),
                        None if open.1 => this.b.sint(w, open.0 as i64),
                        None => this.b.uint(w, open.0 as u64),
                    };
                    let a = mk(self, a, (lo, signed));
                    let b = mk(self, b, (hi, signed));
                    items.push(InsideItem::Range(a, b));
                }
            }
        }
        self.set_loc(sp);
        let bt = self.b.types().bits(1, false, self.cx.mode.four_state);
        let v = if items.is_empty() && !arrays.is_empty() {
            self.b.uint(1, 0)
        } else {
            self.b.emit(bt, Op::Inside(lv2, items))
        };
        let v = if arrays.is_empty() {
            v
        } else {
            self.inside_arrays(lv, &arrays, v, sp)
        };
        self.fit(v, ty)
    }

    /// `lv inside {arrays...}` with `acc` already holding the result for the other items: a
    /// run-time loop over each array's elements, `acc || (lv ==? element)`.
    fn inside_arrays(
        &mut self,
        lv: ValueId,
        arrays: &[ValueId],
        acc: ValueId,
        sp: SourceSpan,
    ) -> ValueId {
        use carc_ir::{AggOp, Type};
        let bt = self.b.types().bits(1, false, self.cx.mode.four_state);
        let int = self.b.types().bits(32, true, false);
        let res = self.b.local("$in", bt);
        let acc = self.fit(acc, bt);
        self.b.write(Place::Local(res), acc, WriteKind::Blocking);
        for &av in arrays {
            let aty = self.b.ty(av);
            let la = self.b.local("$in_arr", aty);
            self.b.write(Place::Local(la), av, WriteKind::Blocking);
            let base = Place::Local(la);
            let (elem, key) = match self.b.types().get(aty).clone() {
                Type::Unpacked { elem, .. } | Type::Dynamic { elem } | Type::Queue { elem, .. } => {
                    (elem, None)
                }
                Type::Assoc { elem, key: Some(k) } => (elem, Some(k)),
                _ => {
                    self.unsup(sp, "inside over this array type");
                    continue;
                }
            };
            let vty = key.unwrap_or(int);
            let var_l = self.b.local("$in_i", vty);
            let var = Place::Local(var_l);
            let (cond_blk, body_blk, step_blk, exit) = (
                self.b.new_block(),
                self.b.new_block(),
                self.b.new_block(),
                self.b.new_block(),
            );
            let range = match self.b.types().get(aty) {
                Type::Unpacked { range, .. } => Some(*range),
                _ => None,
            };
            self.set_loc(sp);
            let init = match (key, range) {
                (Some(_), _) => {
                    let cur = self.b.read(var.clone(), vty);
                    self.b.emit(
                        vty,
                        Op::Agg {
                            op: AggOp::FirstKey,
                            target: base.clone(),
                            args: vec![cur],
                            with: None,
                        },
                    )
                }
                (None, Some(r)) => self.b.sint(32, i64::from(r.left)),
                (None, None) => self.b.sint(32, 0),
            };
            self.b.write(var.clone(), init, WriteKind::Blocking);
            self.b.jump(cond_blk);
            self.b.switch_to(cond_blk);
            let cur = self.b.read(var.clone(), vty);
            let c = match (key, range) {
                (Some(_), _) => self.b.emit(
                    bt,
                    Op::Agg {
                        op: AggOp::Exists,
                        target: base.clone(),
                        args: vec![cur],
                        with: None,
                    },
                ),
                (None, Some(r)) => {
                    let rr = self.b.sint(32, i64::from(r.right));
                    let op = if r.left >= r.right {
                        BinOp::Ge
                    } else {
                        BinOp::Le
                    };
                    self.b.bin(op, cur, rr)
                }
                (None, None) => {
                    let size = self.b.emit(
                        int,
                        Op::Agg {
                            op: AggOp::Size,
                            target: base.clone(),
                            args: vec![],
                            with: None,
                        },
                    );
                    self.b.bin(BinOp::Lt, cur, size)
                }
            };
            self.b.branch(c, body_blk, exit);
            self.b.switch_to(body_blk);
            let idx = self.b.read(var.clone(), vty);
            let x = self.b.read(BodyBuilder::index(base.clone(), idx), elem);
            let m = self.inside_elem_match(lv, x, sp);
            let prev = self.b.read(Place::Local(res), bt);
            let m = self.fit(m, bt);
            let n = self.b.bin(BinOp::LogOr, prev, m);
            self.b.write(Place::Local(res), n, WriteKind::Blocking);
            self.b.jump(step_blk);
            self.b.switch_to(step_blk);
            let cur = self.b.read(var.clone(), vty);
            if key.is_some() {
                let next = self.b.emit(
                    vty,
                    Op::Agg {
                        op: AggOp::NextKey,
                        target: base,
                        args: vec![cur],
                        with: None,
                    },
                );
                let moved = if self.is_bits(vty) {
                    self.b.bin(BinOp::Ne, next, cur)
                } else if matches!(self.b.types().get(vty), Type::Class(_)) {
                    self.handle_compare(next, cur, true, bt)
                } else {
                    self.b.emit(bt, Op::Str(StrOp::Ne, vec![next, cur]))
                };
                self.b.write(var, next, WriteKind::Blocking);
                self.b.branch(moved, cond_blk, exit);
            } else {
                let d = match range {
                    Some(r) if r.left < r.right => 1,
                    Some(_) => -1,
                    None => 1,
                };
                let one = self.b.sint(32, d);
                let n = self.b.bin(BinOp::Add, cur, one);
                self.b.write(var, n, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            self.b.switch_to(exit);
        }
        self.b.read(Place::Local(res), bt)
    }

    /// `lv ==? x` for one element of an array in an `inside` set.
    fn inside_elem_match(&mut self, lv: ValueId, x: ValueId, sp: SourceSpan) -> ValueId {
        let bt = self.b.types().bits(1, false, self.cx.mode.four_state);
        let (lt, xt) = (self.b.ty(lv), self.b.ty(x));
        if matches!(self.b.types().get(lt), carc_ir::Type::String)
            && matches!(self.b.types().get(xt), carc_ir::Type::String)
        {
            self.set_loc(sp);
            return self.b.emit(bt, Op::Str(StrOp::Eq, vec![lv, x]));
        }
        let (Some(li), Some(xi)) = (self.bi(lv), self.bi(x)) else {
            self.unsup(sp, "inside over an array of this element type");
            return self.b.uint(1, 0);
        };
        let ct = self.b.types().bits(
            li.width.max(xi.width),
            li.signed && xi.signed,
            li.four_state || xi.four_state,
        );
        let a = self.convert(lv, ct);
        let b = self.convert(x, ct);
        self.set_loc(sp);
        self.b.emit(bt, Op::Inside(a, vec![InsideItem::Value(b)]))
    }

    /// `a = b` used as an expression (and the statement form, with the value dropped).
    /// Note the variables a Z-driving procedural assignment writes (`Cx::ptv`).
    fn record_ptv(&mut self, p: &Place) {
        match p {
            Place::Var(v) => {
                let k = (None, *v);
                if !self.cx.ptv.contains(&k) {
                    self.cx.ptv.push(k);
                }
            }
            Place::Hier(h, v) => {
                let k = (Some(h.clone()), *v);
                if !self.cx.ptv.contains(&k) {
                    self.cx.ptv.push(k);
                }
            }
            Place::Index(b, _) | Place::Slice(b, _, _, _) | Place::Field(b, _) => {
                self.record_ptv(b)
            }
            Place::Concat(ps) => ps.iter().for_each(|q| self.record_ptv(q)),
            _ => {}
        }
    }

    /// `fixed = dyn_or_queue;` (7.6): the number of elements of the source is known only at run
    /// time, and a source whose size differs from the target's is a run-time error that performs
    /// no assignment. `None` when this is not such an assignment (the caller lowers it as usual).
    fn fixed_from_dynamic_assign(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
    ) -> Option<ValueId> {
        let lt = lhs.expr_type()?.canonical();
        if !lt.is_unpacked_array()
            || lt.is_queue()
            || lt.is_dynamically_sized_array()
            || lt.is_associative_array()
        {
            return None;
        }
        let mut src = rhs;
        while src.kind() == EK::Conversion {
            src = src.conversion_operand()?;
        }
        let st = src.expr_type()?.canonical();
        if !(st.is_queue() || st.is_dynamically_sized_array()) {
            return None;
        }
        // the source is read twice (its size, then its elements): only a plain variable, member
        // or select of one qualifies, never a call
        if !matches!(
            src.kind(),
            EK::NamedValue | EK::MemberAccess | EK::ElementSelect
        ) {
            return None;
        }
        let sp = rhs.source_range();
        let (p, pty) = self.place(lhs)?;
        let carc_ir::Type::Unpacked { range, .. } = self.b.types().get(pty).clone() else {
            return None;
        };
        let (sp_place, _) = self.place(src)?;
        let int = self.b.types().bits(32, true, false);
        self.set_loc(sp);
        let size = self.b.emit(
            int,
            Op::Agg {
                op: carc_ir::AggOp::Size,
                target: sp_place,
                args: vec![],
                with: None,
            },
        );
        let want = self.b.sint(32, i64::from(range.len()));
        let bad = self.b.bin(BinOp::Ne, size, want);
        let (err, ok, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.branch(bad, err, ok);
        self.b.switch_to(err);
        let void = self.b.types().void();
        self.sys_emit(
            void,
            carc_ir::SysFn::Severity {
                sev: carc_ir::Severity::Error,
                fmt: format!(
                    "dynamic array or queue assigned to a fixed-size array of {} elements: the sizes differ, no assignment is made",
                    range.len()
                ),
            },
            vec![],
        );
        self.b.jump(join);
        self.b.switch_to(ok);
        let rv = self.expr(rhs);
        let v = self.fit(rv, pty);
        self.b.write(p, v, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        let (lp, _) = self.place(lhs)?;
        Some(self.b.read(lp, pty))
    }

    pub(crate) fn assign_expr(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let ops = e.operands();
        let (Some(&lhs), Some(&rhs)) = (ops.first(), ops.get(1)) else {
            return self.poison(ty);
        };
        if e.assignment_op().is_none()
            && let Some(v) = self.clockvar_drive(lhs, e.assignment_timing(), |s, t| {
                let v = s.expr(rhs);
                s.fit(v, t)
            })
        {
            return v;
        }
        if let Some(v) = self.cov_option_assign(lhs, rhs, ty) {
            return v;
        }
        if e.assignment_op().is_none()
            && e.is_nonblocking() != Some(true)
            && let Some(v) = self.string_elem_assign(lhs, rhs)
        {
            return v;
        }
        if e.assignment_op().is_none()
            && e.assignment_timing().is_none()
            && let Some(v) = self.unpacked_slice_assign(lhs, rhs, e.is_nonblocking() == Some(true))
        {
            return v;
        }
        if lhs.kind() == EK::Streaming
            && e.assignment_op().is_none()
            && !crate::randomize::dyn_stream_disabled()
        {
            return self.stream_assign(lhs, rhs, ty);
        }
        if e.assignment_op().is_none()
            && let Some(v) = self.payload_member_assign(lhs, rhs, ty)
        {
            return v;
        }
        if e.assignment_op().is_none()
            && e.assignment_timing().is_none()
            && e.is_nonblocking() != Some(true)
            && let Some(v) = self.fixed_from_dynamic_assign(lhs, rhs)
        {
            return v;
        }
        if self.lvalue_in_tagged_payload(lhs) {
            self.unsup(
                lhs.source_range(),
                "assignment into a tagged union member that is not a vector",
            );
            return self.poison(ty);
        }
        let multi = self.vif_multi(lhs);
        // The target of an assignment is the variable itself, also where reads are sampled.
        let was_sampled = std::mem::replace(&mut self.sampled, false);
        let target = match &multi {
            Some(m) => Some(m.places[0].clone()),
            None => self.place(lhs),
        };
        self.sampled = was_sampled;
        let Some((p, pty)) = target else {
            return self.poison(ty);
        };
        let compound = e.assignment_op().is_some();
        if compound {
            self.set_loc(sp);
            let cur = if matches!(p, Place::Concat(_)) {
                // No single location to read: evaluate the concatenation as a value.
                let v = self.expr(lhs);
                self.fit(v, pty)
            } else {
                self.b.read(p.clone(), pty)
            };
            self.lv_stack.push((p.clone(), pty, cur));
        }
        let mut val = self.expr(rhs);
        if compound {
            self.lv_stack.pop();
        }
        // `e1 = e2` of dynamic events: the variable becomes a reference to the object `e2`
        // names now (`events.rs`: stored as the object number plus one)
        if !compound
            && lhs.expr_type().is_some_and(|t| t.canonical().is_event())
            && !matches!(self.b.types().get(pty), carc_ir::Type::Event)
        {
            let one = self.b.uint(32, 1);
            val = self.b.bin(BinOp::Add, val, one);
        }
        // A procedural assignment of a Z literal makes its target a tri-state driver
        // (V3Tristate): the variable becomes a net the processes drive (`zset`).
        if self.cx.proc_item
            && !compound
            && !self.cx.mode.four_state
            && !self.cx.mode.nets4
            && rhs_drives_z(rhs)
        {
            self.record_ptv(&p);
        }
        val = self.fit(val, pty);
        if !self.cx.proc_item
            && let Some(ds) = self.cx.drive
        {
            val = self.mask_highz(val, ds);
        }
        self.set_loc(sp);
        let nb = e.is_nonblocking() == Some(true);
        let timing = e.assignment_timing().filter(|_| !self.cx.mode.no_timing);
        let ev_tc = timing.and_then(|n| n.as_timing_control()).filter(|t| {
            matches!(
                t.kind(),
                TK::SignalEvent | TK::EventList | TK::RepeatedEvent
            )
        });
        if nb && let Some(tc) = ev_tc {
            // `a <= @(ev) b;` (also `repeat (n) @(ev)`): the value is taken now (kept in a local
            // the child reads) and written in the NBA region of the time step the event occurs
            // in (LRM 9.4.5); this process goes on at once, so a child thread waits for the event.
            let pty_v = self.b.ty(val);
            let tmp = self.b.local("$nbev", pty_v);
            self.b.write(Place::Local(tmp), val, WriteKind::Blocking);
            let (resume, branch) = (self.b.new_block(), self.b.new_block());
            self.b.terminate(carc_ir::Terminator::Fork {
                branches: vec![branch],
                join: carc_ir::JoinKind::JoinNone,
                resume,
            });
            self.b.switch_to(branch);
            if self.intra_event_wait(tc, sp) {
                let v = self.b.read(Place::Local(tmp), pty_v);
                if let Some(m) = multi {
                    self.vif_multi_write(&m, v, WriteKind::NonBlocking { delay: None });
                } else {
                    self.b.write(p, v, WriteKind::NonBlocking { delay: None });
                }
            }
            self.b.jump(resume);
            self.b.switch_to(resume);
            return val;
        }
        let kind = if nb {
            let delay = match timing {
                None => None,
                Some(n) => match self.delay_amount_of(n, sp) {
                    Some(d) => Some(d),
                    None => return val,
                },
            };
            WriteKind::NonBlocking { delay }
        } else {
            if let Some(n) = timing {
                // `a = @(ev) b;`: evaluate, wait for the event, then write.
                if let Some(tc) = ev_tc {
                    if !self.intra_event_wait(tc, sp) {
                        return val;
                    }
                } else if let Some(d) = self.delay_amount_of(n, sp) {
                    let resume = self.b.new_block();
                    self.b.delay(d, resume);
                    self.b.switch_to(resume);
                }
            }
            let cd = self.cont_delay.take().or(self.net_delay);
            let list = self.cont_delays.take().or_else(|| self.net_delays.clone());
            let cd = match list {
                Some(list) if !self.cx.mode.no_timing => {
                    Some(self.select_delay(&list, &p, pty, val))
                }
                _ => cd,
            };
            match cd.filter(|_| !self.cx.mode.no_timing) {
                Some(d) => WriteKind::NonBlocking { delay: Some(d) },
                None => WriteKind::Blocking,
            }
        };
        if let Some(m) = multi {
            self.vif_multi_write(&m, val, kind);
        } else {
            self.b.write(p, val, kind);
        }
        val
    }

    // ---- calls ---------------------------------------------------------------------------------

    /// A subroutine of another instance, named through a hierarchical path (`u.f(x)`), or of
    /// the one instance a virtual interface handle can designate.
    fn hier_callee(&mut self, sub: Symbol<'d>) -> Option<Callee> {
        let body = Self::sub_body(sub)?;
        let via_inst = body
            .instance_body_parent_instance()
            .and_then(|i| self.cx.tree.by_sym.get(&i.id()).copied());
        // A task of an interface called through a virtual interface handle: the only
        // instance of the definition (see `vif_member`).
        let t = match via_inst {
            Some(t) => t,
            None => match self.vif_candidates(sub)[..] {
                [t] => t,
                _ => return None,
            },
        };
        let tree = self.cx.tree;
        if self.cx.in_class
            && via_inst.is_some()
            && tree.def.iter().filter(|&&d| d == tree.def[t]).count() != 1
        {
            return None;
        }
        self.callee_in(sub, t)
    }

    /// `vif.f(x)` through a handle that can designate several instances (and that `vif_target`
    /// cannot narrow): the handle and the subroutine in every candidate; handle `k + 1`
    /// designates candidate `k` (see `vif_multi`).
    fn vif_multi_callees(
        &mut self,
        call: Expression<'d>,
        sub: Symbol<'d>,
        base: Expression<'d>,
    ) -> Option<(ValueId, Vec<Callee>)> {
        if !base.expr_type()?.canonical().is_virtual_interface() {
            return None;
        }
        if let Some(o) = self.vif_target(base) {
            let t = self.vif_narrow(call, base, sub, o)?;
            let c = self.callee_in(sub, t)?;
            let h = self.expr(base);
            return Some((h, vec![c]));
        }
        let cands = self.vif_targets(call, base, sub).ok()?;
        let cs: Option<Vec<Callee>> = cands.iter().map(|&t| self.callee_in(sub, t)).collect();
        let cs = cs?;
        let h = self.expr(base);
        Some((h, cs))
    }

    /// The call of `callees[k]` where handle `h` is `k + 1`; its result (`ty`) is the call's.
    fn vif_dispatch(
        &mut self,
        h: ValueId,
        callees: Vec<Callee>,
        args: Vec<Arg>,
        ty: TypeId,
    ) -> ValueId {
        let void = matches!(self.b.types().get(ty), carc_ir::Type::Void);
        let out = (!void).then(|| self.b.local("$vif_call", ty));
        let join = self.b.new_block();
        let n = callees.len();
        for (k, callee) in callees.into_iter().enumerate() {
            let (go, next) = (self.b.new_block(), self.b.new_block());
            if n == 1 {
                self.b.jump(go);
            } else {
                let id = self.b.uint(32, k as u64 + 1);
                let eq = self.b.bin(BinOp::Eq, h, id);
                self.b.branch(eq, go, next);
            }
            self.b.switch_to(go);
            let r = self.b.emit(
                ty,
                Op::Call {
                    callee,
                    args: args.clone(),
                },
            );
            if let Some(l) = out {
                self.b.write(Place::Local(l), r, WriteKind::Blocking);
            }
            self.b.jump(join);
            self.b.switch_to(next);
        }
        // A null or stale handle: Verilator dereferences a null pointer; here nothing is called.
        self.b.jump(join);
        self.b.switch_to(join);
        match out {
            Some(l) => self.b.read(Place::Local(l), ty),
            None => self.b.uint(1, 0),
        }
    }

    /// The instance body that declares subroutine `sub`.
    fn sub_body(sub: Symbol<'d>) -> Option<Symbol<'d>> {
        if sub.kind() != YK::Subroutine {
            return None;
        }
        let mut cur = sub.parent();
        loop {
            match cur {
                Some(s) if s.kind() == YK::InstanceBody => return Some(s),
                Some(s) => cur = s.parent(),
                None => return None,
            }
        }
    }

    /// Subroutine `sub` of instance `t` (an instance of the definition declaring `sub`).
    fn callee_in(&mut self, sub: Symbol<'d>, t: usize) -> Option<Callee> {
        let body = Self::sub_body(sub)?;
        // Subroutines are numbered in flattened member order (`defs::collect_def`).
        let mut ms = Vec::new();
        crate::defs::flatten(body, "", &mut ms);
        let fid = ms
            .iter()
            .filter(|(m, _)| m.kind() == YK::Subroutine)
            .position(|(m, _)| m.id() == sub.id())?;
        let fid: carc_ir::FuncId = carc_ir::id(fid);
        if self.cx.in_class {
            // A class method runs in no instance of its own (see `class_module_var`): only a
            // module with one instance names the callee, or a virtual interface handle.
            return Some(Callee::Hier(self.cx.tree.abs_path(t)?, fid));
        }
        let from = self.cx.info().rep_inst;
        if t == from {
            return Some(Callee::Func(fid));
        }
        Some(Callee::Hier(self.cx.tree.rel_path(from, t)?, fid))
    }

    /// The sampling function of covergroup `cg` when `sample()` is called outside the instance
    /// that declares it (see `covergroup::lower_inst_sample`), else `None`: sampled in place.
    pub(crate) fn cov_sampler_callee(&mut self, cg: Symbol<'d>) -> Option<Callee> {
        if !crate::covergroup::inst_sampler(cg) {
            return None;
        }
        let body = Self::sub_body_of(cg)?;
        let t = body
            .instance_body_parent_instance()
            .and_then(|i| self.cx.tree.by_sym.get(&i.id()).copied())?;
        if !self.cx.in_class && t == self.cx.info().rep_inst {
            return None;
        }
        let mut ms = Vec::new();
        crate::defs::flatten(body, "", &mut ms);
        let nsubs = ms
            .iter()
            .filter(|(m, _)| m.kind() == YK::Subroutine)
            .count();
        let k = ms
            .iter()
            .filter(|(m, _)| crate::covergroup::inst_sampler(*m))
            .position(|(m, _)| m.id() == cg.id())?;
        let fid: carc_ir::FuncId = carc_ir::id(nsubs + k);
        if self.cx.in_class {
            return Some(Callee::Hier(self.cx.tree.abs_path(t)?, fid));
        }
        let from = self.cx.info().rep_inst;
        Some(Callee::Hier(self.cx.tree.rel_path(from, t)?, fid))
    }

    /// The instance body that declares `sym`.
    fn sub_body_of(sym: Symbol<'d>) -> Option<Symbol<'d>> {
        let mut cur = sym.parent();
        while let Some(s) = cur {
            if s.kind() == YK::InstanceBody {
                return Some(s);
            }
            cur = s.parent();
        }
        None
    }

    fn call(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        if e.is_system_call() == Some(true) {
            return self.system_call(e, ty);
        }
        let Some(sub) = e.call_subroutine() else {
            self.unsup(sp, "call");
            return self.poison(ty);
        };
        if sub
            .subroutine_flags()
            .contains(sv_lang::MethodFlags::BUILT_IN)
            && crate::randomize::enabled()
            && matches!(
                sub.name(),
                "randomize" | "rand_mode" | "constraint_mode" | "pre_randomize" | "post_randomize"
            )
        {
            return self.rand_builtin(e, sub.name(), ty);
        }
        if sub
            .subroutine_flags()
            .contains(sv_lang::MethodFlags::BUILT_IN)
            && let Some(v) = self.cov_method(e, sub, ty)
        {
            return v;
        }
        if sub
            .subroutine_flags()
            .contains(sv_lang::MethodFlags::BUILT_IN)
            && let Some(v) = self.std_call(e, sub, ty)
        {
            return v;
        }
        if sub
            .subroutine_flags()
            .contains(sv_lang::MethodFlags::BUILT_IN)
            && let Some(v) = self.rng_method(e, sub, ty)
        {
            return v;
        }
        if sub
            .subroutine_flags()
            .contains(sv_lang::MethodFlags::DPI_IMPORT)
        {
            return self.dpi_call(e, sub, ty);
        }
        let formals: Vec<Symbol<'d>> = sub.subroutine_arguments().collect();
        let mut actuals = e.operands();
        let mut recv = None;
        // `vif.f(x)` dispatched on the handle at run time (`vif_dispatch`).
        let mut multi = None;
        let own = match self.cx.in_class {
            true => None,
            false => self.cx.info().funcs.get(&sub.id()).copied(),
        };
        let callee = if let Some(fid) = own {
            Callee::Func(fid)
        } else if let Some(&(p, f)) = self.cx.pkgs.funcs.get(&sub.id()) {
            self.cx.pkg_calls.push((p, f));
            Callee::Pkg(p, f)
        } else if let Some(&m) = self.cx.classes.method.get(&sub.id()) {
            if m.is_static {
                // `obj.static_method(x)`: the object expression is no argument
                if actuals.len() > formals.len()
                    && e.call_this_class().is_some()
                    && std::env::var_os("CARC_NO_STATIC_VIA_HANDLE").is_none()
                {
                    actuals.remove(0);
                }
                Callee::Static(m.class, m.func)
            } else {
                let explicit = e.call_this_class();
                let h = match explicit {
                    Some(te) => {
                        // The receiver is the first operand when the call names one.
                        if actuals.len() > formals.len() {
                            actuals.remove(0);
                        }
                        self.expr(te)
                    }
                    None => match self.this_value(sp) {
                        Some(h) => h,
                        None => return self.poison(ty),
                    },
                };
                recv = Some(h);
                // `super.f()`: the name resolved to a base method while this class overrides it.
                let is_super = explicit.is_none()
                    && self.cur_class.is_some_and(|c| {
                        c != m.class
                            && self
                                .cx
                                .classes
                                .own
                                .contains_key(&(c, sub.name().to_string()))
                    });
                match m.slot {
                    Some(slot) if !is_super => Callee::Virtual(h, slot),
                    _ => Callee::Method(h, m.class, m.func),
                }
            }
        } else if let Some((h, cs)) = actuals
            .first()
            .filter(|_| actuals.len() > formals.len())
            .copied()
            .and_then(|b| self.vif_multi_callees(e, sub, b))
        {
            actuals.remove(0);
            multi = Some((h, cs.clone()));
            cs[0].clone()
        } else if let Some(c) = self.hier_callee(sub) {
            // `vif.f(x)` lists the handle as an extra leading operand.
            if actuals.len() > formals.len() {
                actuals.remove(0);
            }
            c
        } else {
            self.unsup(
                sp,
                &format!(
                    "call of '{}' [{:?}] (package, class or hierarchical subroutine)",
                    sub.name(),
                    sub.kind()
                ),
            );
            return self.poison(ty);
        };
        let _ = recv;
        let mut args = Vec::new();
        let mut copy_back = Vec::new();
        let n_explicit = self.explicit_arg_count(e);
        // `ref` (and event) actuals bound by reference: see `Cx::allow_clones`.
        // A class method that is not called through the virtual table (`c.t(v)` with `t` not
        // virtual, or `super.t(v)`) is cloned into the calling definition like a package function,
        // with the receiver as its leading argument.
        let method_clones = std::env::var_os("CARC_NO_REF_METHOD_CLONES").is_none();
        // A virtual call is a chain of tests on the receiver's class, each leading to the clone of the
        // method that class runs (`virtual_chain`).
        let chain = match callee {
            Callee::Virtual(_, slot)
                if self.cx.allow_clones
                    && method_clones
                    && formals.iter().any(|f| {
                        f.formal_argument_direction() == sv_lang::ArgumentDirection::Ref
                    }) =>
            {
                self.virtual_chain(sub, slot)
            }
            _ => None,
        };
        let by_ref_ok = self.cx.allow_clones
            && (own.is_some()
                || matches!(callee, Callee::Pkg(..))
                || (method_clones
                    && (matches!(callee, Callee::Method(..) | Callee::Static(..))
                        || chain.is_some())))
            && std::env::var_os("CARC_NO_REF_CLONES").is_none();
        let mut binds: Vec<(SymbolId, Place)> = Vec::new();
        // the position of each bound formal (an overriding method has formals of its own)
        let mut bind_pos: Vec<usize> = Vec::new();
        let mut hole_vals: Vec<ValueId> = Vec::new();
        let mut unboxes: Vec<(Place, ValueId)> = Vec::new();
        for (i, a) in actuals.iter().enumerate() {
            let dir = formals.get(i).map_or(sv_lang::ArgumentDirection::In, |f| {
                f.formal_argument_direction()
            });
            // an element of a queue, dynamic array or associative array: the callee holds a box that
            // stands in for the element while the call lasts (`AggOp::BoxElem`, LRM 13.5.2)
            if by_ref_ok
                && dir == sv_lang::ArgumentDirection::Ref
                && let Some(f) = formals.get(i)
                && is_dynamic_element(*a)
                && std::env::var_os("CARC_NO_ELEM_BOXES").is_none()
                && let Some(ety) = a.expr_type().and_then(|t| self.lty(&t).ok())
                && let Some(&bcls) = self.cx.classes.elem_boxes.get(&ety)
                && self.real_mismatch(Some(*f), ety).is_none()
                && let Some((p @ Place::Index(..), _)) = self.place(*a)
                && matches!(
                    p.root(),
                    Some(
                        Place::Var(_)
                            | Place::Hier(..)
                            | Place::Pkg(..)
                            | Place::ClassField(..)
                            | Place::ClassStatic(..)
                    )
                )
            {
                self.set_loc(sp);
                let bx = self.b.emit(
                    bcls,
                    Op::Agg {
                        op: AggOp::BoxElem,
                        target: p.clone(),
                        args: vec![],
                        with: None,
                    },
                );
                if let Place::Index(base, _) = p {
                    unboxes.push((*base, bx));
                }
                let mut tmpl = Place::ClassField(bx, carc_ir::id::<carc_ir::FieldId>(0));
                tmpl.values_mut(&mut |v| {
                    let k = hole_vals.len();
                    hole_vals.push(*v);
                    *v = carc_ir::id::<ValueId>(k);
                });
                binds.push((f.id(), tmpl));
                bind_pos.push(i);
                continue;
            }
            if by_ref_ok
                && let Some(f) = formals.get(i)
                && (dir == sv_lang::ArgumentDirection::Ref
                    || (dir == sv_lang::ArgumentDirection::In
                        && f.declared_type()
                            .or_else(|| f.value_type())
                            .is_some_and(|t| t.canonical().is_event())))
                && !names_dynamic_element(*a)
                && let Some((p, cty)) = self.place(*a)
                && matches!(
                    p.root(),
                    Some(
                        Place::Var(_)
                            | Place::Hier(..)
                            | Place::Pkg(..)
                            | Place::ClassField(..)
                            | Place::ClassStatic(..)
                    )
                )
                && self.real_mismatch(Some(*f), cty).is_none()
            {
                let mut tmpl = p;
                tmpl.values_mut(&mut |v| {
                    let k = hole_vals.len();
                    hole_vals.push(*v);
                    *v = carc_ir::id::<ValueId>(k);
                });
                binds.push((f.id(), tmpl));
                bind_pos.push(i);
                continue;
            }
            if dir == sv_lang::ArgumentDirection::In {
                // A default argument is written in the callee's class scope: `this` there is
                // the receiver, not the caller's `this`.
                let is_default = recv.is_some()
                    && std::env::var_os("CARC_NO_DEFAULT_ARG_THIS").is_none()
                    && n_explicit.as_ref().is_some_and(|(n, names)| {
                        i >= *n
                            && !formals
                                .get(i)
                                .is_some_and(|f| names.iter().any(|x| x == f.name()))
                    });
                let saved = self.this_override;
                if is_default {
                    self.this_override = recv;
                }
                let v = self.expr(*a);
                self.this_override = saved;
                args.push(Arg::Val(v));
            } else {
                match self.place(*a) {
                    // A concatenation has no single location: pass a temporary, split back after.
                    Some((p @ Place::Concat(_), cty)) => {
                        let tmp = self.b.local("$cat", cty);
                        if dir != sv_lang::ArgumentDirection::Out {
                            let v = self.expr(*a);
                            let v = self.fit(v, cty);
                            self.b.write(Place::Local(tmp), v, WriteKind::Blocking);
                        }
                        args.push(Arg::Place(Place::Local(tmp)));
                        copy_back.push((p, tmp, cty, cty));
                    }
                    // A real actual for an integral formal (or the reverse): the formal gets a
                    // temporary of its own type, converted on the way in and out (LRM 13.5).
                    Some((p, cty))
                        if self.real_mismatch(formals.get(i).copied(), cty).is_some() =>
                    {
                        let fty = self
                            .real_mismatch(formals.get(i).copied(), cty)
                            .unwrap_or(cty);
                        let tmp = self.b.local("$conv", fty);
                        if dir != sv_lang::ArgumentDirection::Out {
                            let cur = self.b.read(p.clone(), cty);
                            let v = self.real_int_convert(cur, fty);
                            self.b.write(Place::Local(tmp), v, WriteKind::Blocking);
                        }
                        args.push(Arg::Place(Place::Local(tmp)));
                        copy_back.push((p, tmp, fty, cty));
                    }
                    Some((p, _)) => args.push(Arg::Place(p)),
                    None => return self.poison(ty),
                }
            }
        }
        self.set_loc(sp);
        let mut callee = callee;
        // `(class tested, clone)` per implementation of a virtual call, most derived first
        let mut targets: Vec<(Option<carc_ir::ClassId>, carc_ir::FuncId)> = Vec::new();
        if !binds.is_empty() {
            let hole_tys: Vec<TypeId> = hole_vals.iter().map(|v| self.b.ty(*v)).collect();
            let clone_of = |this: &mut Self, msym: Symbol<'d>| -> carc_ir::FuncId {
                // the bound formals of `msym`, by position
                let mine: Vec<Symbol<'d>> = msym.subroutine_arguments().collect();
                let binds_m: Vec<(SymbolId, Place)> = binds
                    .iter()
                    .zip(&bind_pos)
                    .filter_map(|((_, p), k)| Some((mine.get(*k)?.id(), p.clone())))
                    .collect();
                let key = (msym.id(), binds_m.clone(), hole_tys.clone());
                match this.cx.clone_ids.get(&key) {
                    Some(f) => *f,
                    None => {
                        let base = this.cx.info().func_syms.len();
                        let f = carc_ir::id::<carc_ir::FuncId>(base + this.cx.clone_reqs.len());
                        this.cx.clone_reqs.push(CloneReq {
                            id: f,
                            sym: msym,
                            binds: binds_m,
                            hole_tys: hole_tys.clone(),
                        });
                        this.cx.clone_ids.insert(key, f);
                        f
                    }
                }
            };
            if let (Some(chain), Callee::Virtual(..)) = (&chain, &callee) {
                for (cls, msym) in chain {
                    let f = clone_of(self, *msym);
                    targets.push((Some(*cls), f));
                }
            }
            let f = clone_of(self, sub);
            targets.push((None, f));
            // the receiver of a method clone is its leading argument (`this`)
            let recv_arg = match &callee {
                Callee::Method(h, ..) | Callee::Virtual(h, _) => Some(*h),
                _ => None,
            };
            callee = Callee::Func(f);
            let mut a2: Vec<Arg> = recv_arg.into_iter().map(Arg::Val).collect();
            a2.extend(hole_vals.iter().map(|v| Arg::Val(*v)));
            a2.extend(args);
            args = a2;
        }
        let call = match multi {
            Some((h, cs)) => self.vif_dispatch(h, cs, args, ty),
            None if targets.len() > 1 => {
                // virtual: the first test that holds picks the clone
                let recv = match args.first() {
                    Some(Arg::Val(h)) => *h,
                    _ => return self.poison(ty),
                };
                let void = self.b.types().void();
                let res = (ty != void).then(|| self.b.local("$vcall", ty));
                let join = self.b.new_block();
                let bit = self.b.types().bits(1, false, false);
                for (cls, f) in &targets {
                    let skip = match cls {
                        Some(c) => {
                            let hit = self.b.emit(bit, Op::InstanceOf(recv, *c));
                            let (then_blk, else_blk) = (self.b.new_block(), self.b.new_block());
                            self.b.branch(hit, then_blk, else_blk);
                            self.b.switch_to(then_blk);
                            Some(else_blk)
                        }
                        None => None,
                    };
                    let v = self.b.emit(
                        ty,
                        Op::Call {
                            callee: Callee::Func(*f),
                            args: args.clone(),
                        },
                    );
                    if let Some(r) = res {
                        self.b.write(Place::Local(r), v, WriteKind::Blocking);
                    }
                    self.b.jump(join);
                    if let Some(e) = skip {
                        self.b.switch_to(e);
                    }
                }
                self.b.switch_to(join);
                match res {
                    Some(r) => self.b.read(Place::Local(r), ty),
                    // a void call: nothing reads the value
                    None => recv,
                }
            }
            None => self.b.emit(ty, Op::Call { callee, args }),
        };
        // the references to queue / array elements end with the call
        for (cont, bx) in unboxes {
            let void = self.b.types().void();
            self.b.emit(
                void,
                Op::Agg {
                    op: AggOp::UnboxElem,
                    target: cont,
                    args: vec![bx],
                    with: None,
                },
            );
        }
        for (p, tmp, tty, cty) in copy_back {
            let v = self.b.read(Place::Local(tmp), tty);
            let v = if tty == cty {
                v
            } else {
                self.real_int_convert(v, cty)
            };
            self.b.write(p, v, WriteKind::Blocking);
        }
        call
    }

    /// The overriders of the virtual method `sub` (virtual-table slot `slot`) as `(class, method)`, the
    /// most derived class first: a receiver of the first class in the list it is an instance of runs
    /// that method, any other receiver runs `sub`. `None` when a candidate is only a prototype.
    fn virtual_chain(
        &self,
        sub: Symbol<'d>,
        slot: u32,
    ) -> Option<Vec<(carc_ir::ClassId, Symbol<'d>)>> {
        let table = self.cx.classes;
        let base = table.method.get(&sub.id())?.class;
        let derives = |mut c: carc_ir::ClassId, anc: carc_ir::ClassId| {
            let mut depth = 0usize;
            loop {
                if c == anc {
                    return Some(depth);
                }
                c = table.base.get(c.index()).copied().flatten()?;
                depth += 1;
            }
        };
        let mut out: Vec<(usize, carc_ir::ClassId, Symbol<'d>)> = Vec::new();
        for ci in self.cx.class_infos {
            let Some(depth) = derives(ci.id, base).filter(|d| *d > 0) else {
                continue;
            };
            for m in ci.methods.iter().flatten() {
                let own = table
                    .method
                    .get(&m.id())
                    .is_some_and(|x| x.slot == Some(slot) && x.class == ci.id);
                if !own {
                    continue;
                }
                if m.kind() != YK::Subroutine {
                    return None;
                }
                out.push((depth, ci.id, *m));
            }
        }
        out.sort_by_key(|b| std::cmp::Reverse(b.0));
        Some(out.into_iter().map(|(_, c, m)| (c, m)).collect())
    }

    /// The CIR type of formal `f` when it is real and the actual's type `actual` is integral or
    /// the reverse (`None`: the types agree on that, or the formal's type is not known).
    /// The number of arguments written in the call `e` (the rest were filled in from the
    /// formals' defaults), counted in its source text; `None` when the text is not available.
    fn explicit_arg_count(&self, e: Expression<'d>) -> Option<(usize, Vec<String>)> {
        let text = self
            .cx
            .design
            .syntax_trees()
            .iter()
            .find_map(|t| e.syntax(t).map(|n| strip_comments(&n.text())))?;
        // blank out string literals (they may hold brackets and commas)
        let mut blanked = String::with_capacity(text.len());
        let mut in_str = false;
        let mut esc = false;
        for c in text.chars() {
            if in_str {
                if esc {
                    esc = false;
                    blanked.push('_');
                } else if c == '\\' {
                    esc = true;
                    blanked.push('_');
                } else if c == '"' {
                    in_str = false;
                    blanked.push('"');
                } else {
                    blanked.push('_');
                }
            } else {
                if c == '"' {
                    in_str = true;
                }
                blanked.push(c);
            }
        }
        let t = blanked.trim_end();
        if !t.ends_with(')') {
            return Some((0, Vec::new()));
        }
        // the argument list is the parenthesis group that ends the text
        let bytes: Vec<char> = t.chars().collect();
        let mut depth = 0i32;
        let mut start = None;
        for i in (0..bytes.len()).rev() {
            match bytes[i] {
                ')' | ']' | '}' => depth += 1,
                '(' | '[' | '{' => {
                    depth -= 1;
                    if depth == 0 {
                        start = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner: String = bytes[start? + 1..bytes.len() - 1].iter().collect();
        if inner.trim().is_empty() {
            return Some((0, Vec::new()));
        }
        // split at the commas of depth zero; `.name(expr)` is a named argument
        let mut parts: Vec<String> = vec![String::new()];
        let mut d = 0i32;
        let mut in_str = false;
        for c in inner.chars() {
            match c {
                '"' => in_str = !in_str,
                '(' | '[' | '{' if !in_str => d += 1,
                ')' | ']' | '}' if !in_str => d -= 1,
                ',' if !in_str && d == 0 => {
                    parts.push(String::new());
                    continue;
                }
                _ => {}
            }
            if let Some(last) = parts.last_mut() {
                last.push(c);
            }
        }
        let mut npos = 0;
        let mut names = Vec::new();
        for p in &parts {
            let p = p.trim();
            if let Some(r) = p.strip_prefix('.') {
                let n: String = r
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                    .collect();
                names.push(n);
            } else {
                npos += 1;
            }
        }
        Some((npos, names))
    }

    fn real_mismatch(&mut self, f: Option<Symbol<'d>>, actual: TypeId) -> Option<TypeId> {
        let ft = f?.declared_type()?;
        let fty = self.lty(&ft).ok()?;
        let is_real =
            |s: &mut Self, t: TypeId| matches!(s.b.types().get(t), carc_ir::Type::Real(_));
        (is_real(self, fty) != is_real(self, actual)
            && (self.is_bits(fty) || is_real(self, fty))
            && (self.is_bits(actual) || is_real(self, actual)))
        .then_some(fty)
    }

    /// The real `v` truncated toward zero to the integral type `to` (`$rtoi`, the tolerance of a
    /// range, 11.4.13, 20.5): the floor of a nonnegative value, the ceiling of a negative one.
    pub(crate) fn real_trunc_to_int(&mut self, v: ValueId, to: TypeId) -> ValueId {
        let rt = self.b.ty(v);
        let (w, sg) = self
            .b
            .types()
            .bits_info(to)
            .map_or((32, true), |i| (i.width, i.signed));
        let it = self.b.types().bits(w, sg, false);
        let z = self.b.konst(rt, Const::Real(0.0));
        let bit = self.b.types().bits(1, false, false);
        let pos = self.b.emit(bit, Op::RealBin(RealBinOp::Ge, v, z));
        let fl = self.b.emit(rt, Op::RealUn(carc_ir::RealUnOp::Floor, v));
        let ce = self.b.emit(rt, Op::RealUn(carc_ir::RealUnOp::Ceil, v));
        let fi = self.b.emit(it, Op::RealToInt(fl));
        let ci = self.b.emit(it, Op::RealToInt(ce));
        let t = self.b.mux(pos, fi, ci);
        self.convert(t, to)
    }

    /// `v` converted between a real and an integral type (`IntToReal` / rounding `RealToInt`).
    fn real_int_convert(&mut self, v: ValueId, to: TypeId) -> ValueId {
        let from = self.b.ty(v);
        if matches!(self.b.types().get(to), carc_ir::Type::Real(_)) {
            self.b.emit(to, Op::IntToReal(v))
        } else if matches!(self.b.types().get(from), carc_ir::Type::Real(_)) {
            let (w, sg) = self
                .b
                .types()
                .bits_info(to)
                .map_or((32, true), |i| (i.width, i.signed));
            let it = self.b.types().bits(w, sg, false);
            let r = self.b.emit(it, Op::RealToInt(v));
            self.convert(r, to)
        } else {
            v
        }
    }

    /// A call of a DPI-C import (`defs/dpi_import.rs` created the `DpiImport`).
    fn dpi_call(&mut self, e: Expression<'d>, sub: Symbol<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(&import) = self.cx.pkgs.dpi.get(&sub.id()) else {
            let why = self
                .cx
                .pkgs
                .dpi_bad
                .get(&sub.id())
                .cloned()
                .unwrap_or_else(|| "declaration not found".into());
            self.unsup(sp, &format!("DPI import '{}': {why}", sub.name()));
            return self.poison(ty);
        };
        let formals: Vec<Symbol<'d>> = sub.subroutine_arguments().collect();
        let mut args = Vec::new();
        for (i, a) in e.operands().iter().enumerate() {
            let dir = formals.get(i).map_or(sv_lang::ArgumentDirection::In, |f| {
                f.formal_argument_direction()
            });
            if dir == sv_lang::ArgumentDirection::In {
                let v = self.expr(*a);
                args.push(Arg::Val(v));
            } else {
                match self.place(*a) {
                    Some((p, _)) => args.push(Arg::Place(p)),
                    None => return self.poison(ty),
                }
            }
        }
        self.set_loc(sp);
        self.b.emit(ty, Op::DpiCall { import, args })
    }
}

/// True if evaluating `e` calls a user subroutine with a static local variable. slang folds such
/// a call to the value of one evaluation from the initial state, but each run-time call sees the
/// state the previous one left (LRM 6.21, 13.4.2: `static int i = 0; return ++i;` counts up).
fn calls_stateful(e: Expression<'_>) -> bool {
    fn has_static(scope: Symbol<'_>) -> bool {
        scope.members().any(|m| match m.kind() {
            YK::Variable => m.variable_lifetime() == sv_lang::VariableLifetime::Static,
            YK::StatementBlock => has_static(m),
            _ => false,
        })
    }
    if e.kind() == EK::Call
        && e.is_system_call() != Some(true)
        && e.call_subroutine().is_some_and(has_static)
    {
        return true;
    }
    // slang folds a call of constant arguments even when the body prints (`$display` in a
    // constant function is legal): the output of every run-time call must still appear.
    if e.kind() == EK::Call
        && e.is_system_call() != Some(true)
        && e.call_subroutine()
            .is_some_and(|s| body_has_effects(s, &mut HashSet::new()))
    {
        return true;
    }
    // A string-valued user function may format `%m`: slang folds it to the declaration path,
    // while the run-time name also has the model's instance name in front (`top.t.f`).
    if e.kind() == EK::Call
        && e.is_system_call() != Some(true)
        && e.expr_type().is_some_and(|t| t.canonical().is_string())
    {
        return true;
    }
    e.operands().iter().any(|o| calls_stateful(*o))
}

/// Does the body of subroutine `sub`, or of a function it calls, run a system task (output,
/// `$finish`, file I/O, ...)? Such a call has an effect that constant folding would lose.
/// A system function counts only when it returns `void`.
fn body_has_effects<'d>(sub: Symbol<'d>, seen: &mut HashSet<SymbolId>) -> bool {
    if !seen.insert(sub.id()) {
        return false;
    }
    let Some(body) = sub.body() else {
        return false;
    };
    let mut stack = vec![body.as_sem_node()];
    while let Some(n) = stack.pop() {
        if let Some(e) = n.as_expression()
            && e.kind() == EK::Call
        {
            if e.is_system_call() == Some(true) {
                if e.expr_type().is_none_or(|t| t.canonical().is_void()) {
                    return true;
                }
            } else if let Some(callee) = e.call_subroutine()
                && body_has_effects(callee, seen)
            {
                return true;
            }
        }
        stack.extend(n.children());
    }
    false
}

/// `$typename` of a class or covergroup somewhere in `e`: slang folds it with its own spelling,
/// Verilator's is computed here (`covergroup.rs`), so the folded value cannot be used.
fn names_class_type(e: Expression<'_>) -> bool {
    (e.kind() == EK::Call
        && e.is_system_call() == Some(true)
        && e.call_subroutine_name().as_deref() == Some("$typename")
        && e.operands()
            .first()
            .and_then(|a| a.expr_type())
            .is_some_and(|t| t.canonical().is_class() || t.canonical().is_covergroup()))
        || e.operands().iter().any(|o| names_class_type(*o))
}

/// A `$sformatf`-like call with an enum argument: slang's constant evaluation prints the value
/// where Verilator prints the member name (`$sformatf("%s", E03)`), so it is lowered instead.
fn formats_enum(e: Expression<'_>) -> bool {
    e.kind() == EK::Call
        && e.call_subroutine_name()
            .is_some_and(|n| matches!(n.as_str(), "$sformatf" | "$psprintf" | "$sformat"))
        && (formats_hier_name(e)
            || e.operands().iter().any(|a| {
                let mut a = *a;
                while a.kind() == EK::Conversion
                    && let Some(op) = a.conversion_operand()
                {
                    a = op;
                }
                a.expr_type().is_some_and(|t| t.canonical().is_enum())
            }))
}

/// A `$sformatf` whose literal format has `%m`: the name depends on the model's instance name
/// (`top.t.f` in the regression driver), which slang cannot know when it folds the call.
fn formats_hier_name(e: Expression<'_>) -> bool {
    e.operands().iter().any(|a| {
        a.kind() == EK::StringLiteral
            && a.string_literal_value()
                .is_some_and(|s| s.replace("%%", "").contains("%m"))
    })
}

/// The interface definition a virtual interface type names, from the text slang prints for it
/// (`I`, or `I.mp` with a modport; sv-lang has no accessor for it).
fn vif_type_def(t: &Type<'_>) -> Option<String> {
    let s = t.to_sv_string();
    let rest = s.strip_prefix("virtual ").unwrap_or(&s).trim_start();
    let rest = rest.strip_prefix("interface ").unwrap_or(rest).trim_start();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// `src` without `//` and `/* */` comments (a syntax node's text carries its leading trivia).
pub(crate) fn strip_comments(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("//") {
            rest = r.find('\n').map_or("", |i| &r[i..]);
        } else if let Some(r) = rest.strip_prefix("/*") {
            rest = r.find("*/").map_or("", |i| &r[i + 2..]);
        } else {
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// The unsized based literal (`'hx`, `'dZ`) under `e`'s conversions, when its most significant
/// bit is X or Z. LRM 5.7.1 extends such a literal with that bit to the width of its context;
/// slang zero-extends it, which no comparison of constants may see.
fn unsized_unknown_literal<'d>(e: Expression<'d>) -> Option<(Expression<'d>, u32, (bool, bool))> {
    let mut x = e;
    while x.kind() == EK::Conversion {
        x = x.conversion_operand()?;
    }
    if x.kind() != EK::IntegerLiteral || x.is_declared_unsized() != Some(true) {
        return None;
    }
    let c = svint_bits(x.integer_literal_value()?.as_integer()?);
    let top = c.width.checked_sub(1)?;
    let (v, u) = (
        (c.value[(top / 64) as usize] >> (top % 64)) & 1 != 0,
        (c.unknown[(top / 64) as usize] >> (top % 64)) & 1 != 0,
    );
    u.then_some((x, c.width, (v, u)))
}

/// Apply `unsized_unknown_literal` to the already converted constant `b` of `e`.
fn extend_unsized_unknown(e: Expression<'_>, b: &mut ConstBits) {
    let Some((_, lw, (v, _))) = unsized_unknown_literal(e) else {
        return;
    };
    if e.kind() != EK::Conversion {
        return;
    }
    for i in lw..b.width {
        let (w, m) = ((i / 64) as usize, 1u64 << (i % 64));
        b.unknown[w] |= m;
        if v {
            b.value[w] |= m;
        } else {
            b.value[w] &= !m;
        }
    }
}

/// A comparison of constants with such a literal operand: slang folded it with the zero
/// extension, so lower it instead.
fn folds_unsized_unknown(e: Expression<'_>) -> bool {
    e.kind() == EK::BinaryOp
        && matches!(
            e.binary_op(),
            Some(BinaryOp::CaseEquality | BinaryOp::CaseInequality)
        )
        && [e.left(), e.right()]
            .into_iter()
            .flatten()
            .any(|o| unsized_unknown_literal(o).is_some())
}

/// A structured pattern over a multi-dimensional unpacked array: slang folds a nested
/// `default:` into all-ones leaves (see `recursive_default_leaf`), so lower it instead.
fn nested_default_pattern(e: Expression<'_>, t: &Type<'_>) -> bool {
    if e.kind() == EK::SimpleAssignmentPattern {
        let els = e.pattern_elements();
        return els
            .first()
            .is_some_and(|f| Lower::recursive_default_leaf(e, *f, &els).is_some());
    }
    e.kind() == EK::StructuredAssignmentPattern
        && t.canonical().is_unpacked_array()
        && t.canonical()
            .element_type()
            .is_some_and(|x| x.canonical().is_unpacked_array())
}

/// `$` (possibly under a conversion): an unbounded `inside` range bound.
pub(crate) fn is_unbounded(e: Expression<'_>) -> bool {
    let mut x = e;
    while x.kind() == EK::Conversion {
        match x.conversion_operand() {
            Some(o) => x = o,
            None => break,
        }
    }
    x.kind() == EK::UnboundedLiteral
}

/// Smallest and largest value of a `w`-bit integer (`w <= 64`; wider saturates at 64 bits).
fn bounds_of(w: u32, signed: bool) -> (i128, i128) {
    let w = w.clamp(1, 64);
    if signed {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, (1i128 << w) - 1)
    }
}

/// Does the actual `e` select an element of a dynamically sized array, queue or associative
/// array? Such a `ref` argument may be outdated while the callee runs (LRM 13.5.2: the element
/// goes on existing for the callee), so it stays a copy, not a place.
/// Is `e` itself an element select of a queue, dynamic array or associative array (`q[i]`, not a
/// member or part of one)?
pub(crate) fn is_dynamic_element(e: Expression<'_>) -> bool {
    e.kind() == EK::ElementSelect
        && e.operands().first().is_some_and(|base| {
            base.expr_type().is_some_and(|t| {
                let t = t.canonical();
                t.is_queue() || t.is_associative_array() || t.is_dynamically_sized_array()
            })
        })
}

fn names_dynamic_element(e: Expression<'_>) -> bool {
    let mut cur = e;
    loop {
        match cur.kind() {
            EK::ElementSelect | EK::RangeSelect => {
                let ops = cur.operands();
                let Some(&base) = ops.first() else {
                    return false;
                };
                if base.expr_type().is_some_and(|t| {
                    let t = t.canonical();
                    t.is_queue() || t.is_associative_array() || t.is_dynamically_sized_array()
                }) {
                    return true;
                }
                cur = base;
            }
            EK::MemberAccess => match cur.operands().first() {
                Some(&b) => cur = b,
                None => return false,
            },
            _ => return false,
        }
    }
}

/// The left operand of an `inside` or (outside a constraint) `dist` expression.
fn inside_left_of<'d>(e: Expression<'d>) -> Option<Expression<'d>> {
    if e.kind() == EK::Dist {
        e.dist_left()
    } else {
        e.inside_left()
    }
}

/// The set of an `inside` expression, or the values of a `dist` list with their weights dropped
/// (IEEE 1800-2023 16.14.2: `dist` in an assertion is equivalent to `inside`).
fn inside_items<'d>(e: Expression<'d>) -> Vec<Expression<'d>> {
    if e.kind() == EK::Dist {
        e.dist_items().iter().map(|i| i.value()).collect()
    } else {
        e.inside_range_list()
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// The declaration of `name` in the scopes enclosing the subroutine being lowered (its formals
    /// and top-level locals, then the class or instance and what encloses it).
    pub(crate) fn caller_scope_lookup(&self, name: &str) -> Option<Symbol<'d>> {
        let mut cur = self.func_symbol;
        while let Some(s) = cur {
            if let Some(f) = s.find(name)
                && matches!(
                    f.kind(),
                    YK::FormalArgument | YK::Variable | YK::Parameter | YK::ClassProperty
                )
            {
                return Some(f);
            }
            cur = s.parent();
        }
        None
    }

    /// Is the `with` list of the randomize call at `span` the empty `with ()` (18.7)?
    pub(crate) fn with_list_is_empty(&self, span: SourceSpan) -> bool {
        let Some(l) = self.cx.design.session().resolve_location(span.start) else {
            return false;
        };
        let Ok(src) = std::fs::read_to_string(&l.file) else {
            return false;
        };
        // the call's span may stop before its `with` clause: look on from the start of the call
        let s = span.start.offset as usize;
        let Some(t) = src.get(s..) else {
            return false;
        };
        let Some(brace) = t.find('{') else {
            return false;
        };
        t[..brace]
            .trim_end()
            .strip_suffix(')')
            .map(str::trim_end)
            .and_then(|b| b.strip_suffix('('))
            .map(str::trim_end)
            .is_some_and(|b| b.ends_with("with"))
    }

    /// Does the source text at `span` begin with the qualifier `local::` (18.7.1)?
    pub(crate) fn span_is_local_qualified(&self, span: SourceSpan) -> bool {
        let Some(l) = self.cx.design.session().resolve_location(span.start) else {
            return false;
        };
        let Ok(src) = std::fs::read_to_string(&l.file) else {
            return false;
        };
        let Some(line) = src.lines().nth(l.line.saturating_sub(1)) else {
            return false;
        };
        let Some(rest) = line.get(l.column.saturating_sub(1)..) else {
            return false;
        };
        rest.strip_prefix("local")
            .is_some_and(|r| r.trim_start().starts_with("::"))
    }
}
