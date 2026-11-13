// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR optimiser.
//!
//! A pass manager that runs a fixed pipeline over every body of a [`Design`] to a fixpoint, one
//! body per rayon task. Passes (each module documents the Verilator code it was modelled on and
//! where it deliberately differs):
//!
//! * [`simplify_cfg`]: constant branch/switch folding, jump threading, block merging, unreachable
//!   block removal (`V3Const` branch folding, `V3Life`/`V3Dead` clean-up).
//! * [`mem2reg`]: store-to-load forwarding and dead local-store elimination over the CFG
//!   (`V3Life`, `V3Gate`).
//! * [`fold`]: constant propagation + bit-level simplification with a known-bits lattice
//!   (`V3Const`, `V3DfgPeephole`; X/Z-exact unlike those, see its docs).
//! * [`gvn`]: dominator-scoped value numbering (`V3DfgCse`-style, `V3Combine`).
//! * [`deadstore`] + [`dce`]: dead storage and dead code (`V3Dead`).
//!
//! # Verilator code read (`/root/verilator-og-reference/src`) and deliberate departures
//!
//! * `V3Const.cpp` (identity table `TREEOP` lines ~4354-4401 and ~4515-4540, `AstCond` with equal
//!   arms at ~4423, `ifAdjacentSel`/`replaceConcatSel` at ~4585): the shape of our fold rules.
//!   **Departure:** `V3Const` is 2-state (comment at ~4520: "We let X==X -> 1, although in a true
//!   4-state sim it's X"), because `V3Unknown.cpp` (`visit(AstConst)`, ~329) has already
//!   replaced every X/Z constant by a concrete value according to `--x-assign`. CIR is 4-state
//!   and the oracle is the 4-state interpreter, so each identity is guarded by known-bits
//!   ("operand is binary") where it does not hold for X/Z (see [`fold`]).
//! * `V3DfgPeephole.cpp` (Sel-from-Concat ~1337, Extend converted to Concat with zeros ~1525,
//!   Sel-from-ShiftL ~1748): bit-level canonicalisation. We implement Extract-of-Concat/Extend/
//!   Extract and Concat-of-adjacent-Extracts; **not done:** Sel-from-Shift and pushing selects
//!   through bitwise ops.
//! * `V3DfgCse.cpp`, `V3Combine.cpp`: hash-consing / combining duplicate pure logic ->
//!   [`gvn`], using dominator scopes instead of a graph-wide table because CIR is a CFG.
//! * `V3Life.cpp` (`LifeVarEntry::simpleAssign` ~92 / `complexAssign` ~104, `lifeToAbove` ~220):
//!   a tree-structured "variable still holds assignment X" walk with conservative joins ->
//!   [`mem2reg`], solved as a CFG data-flow so it also survives joins and loops.
//! * `V3Gate.cpp` (`GateVarVertex` single-driver/single-user temporaries): replaced by SSA use
//!   forwarding + [`dce`]; no separate inlining pass is needed.
//! * `V3Dead.cpp` (`isSigPublic` / `isTrace` guards ~697-699, `deadCheckVar` ~748): [`deadstore`].
//!   **Departure:** declarations are kept (VarIds are positional across hierarchical references),
//!   only the writes are removed.
//! * `V3Table`, `V3Subst`: not ported (table lookup / aggregate scalarisation are code-generator
//!   concerns, no CIR need yet).
//!
//! # Not done
//! if-conversion of diamonds into `Mux`; phi-based promotion of locals written on several paths
//! with *different* values (needs block parameters CIR does not have); reading through aggregate
//! (`Agg`) targets; optimisation of class bodies and of bodies containing `Fork` (mem2reg skips
//! them); known-bits through arithmetic carries beyond low-zero tracking; shift peepholes.
//!
//! # Soundness contract
//! The oracle is `carc-interp`: for every design, `interp(optimise(d)) == interp(d)` (exit status
//! and every captured output byte) under both `XInitial::X` and `XInitial::Zero`. Constant
//! folding calls the interpreter's own op evaluator (`carc_interp::pure::eval_pure_op`).
//! Only already-interned types are used, so bodies never touch the shared `TypeTable` and are
//! optimised independently and deterministically (parallel and serial runs give identical IR).
//!
//! # Who can observe a read
//! `Sensitivity::Implicit` processes, port connection bodies, `wait` condition bodies, `iff`
//! bodies and functions derive sensitivity from the reads they contain, so a read of non-local
//! storage in such a *anchored* body is never deleted ([`BodyInfo::anchors_reads`]).

pub mod cargs;
pub mod cfg;
pub mod dce;
pub mod deadstore;
pub mod declsw;
pub mod fold;
pub mod follower;
pub mod gate;
pub mod guardq;
pub mod gvn;
pub mod ifconv;
pub mod kb;
pub mod mem2reg;
pub mod seqconst;
pub mod simplify_cfg;
pub mod util;

use carc_ir::*;
use rayon::prelude::*;
use std::sync::Arc;

/// Counters of what the passes did.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Ops replaced by constants.
    pub folded: u64,
    /// Ops simplified or replaced by an equal existing value.
    pub simplified: u64,
    /// Constant branches/switches folded.
    pub branches_folded: u64,
    /// Blocks merged or threaded.
    pub blocks_merged: u64,
    /// Unreachable blocks removed.
    pub blocks_removed: u64,
    /// Common subexpressions removed.
    pub cse: u64,
    /// Local reads replaced by the stored value.
    pub forwarded: u64,
    /// Dead ops deleted.
    pub dead_ops: u64,
    /// Branches turned into selects (`ifconv`).
    pub if_converted: u64,
    /// Dead local stores deleted.
    pub dead_stores: u64,
    /// Writes to dead variables deleted.
    pub dead_var_writes: u64,
    /// Pipeline iterations (sum over bodies).
    pub iterations: u64,
    /// Bodies processed.
    pub bodies: u64,
}

impl Stats {
    /// Add `o` into `self`.
    pub fn merge(&mut self, o: &Stats) {
        self.folded += o.folded;
        self.simplified += o.simplified;
        self.branches_folded += o.branches_folded;
        self.blocks_merged += o.blocks_merged;
        self.blocks_removed += o.blocks_removed;
        self.cse += o.cse;
        self.forwarded += o.forwarded;
        self.dead_ops += o.dead_ops;
        self.if_converted += o.if_converted;
        self.dead_stores += o.dead_stores;
        self.dead_var_writes += o.dead_var_writes;
        self.iterations += o.iterations;
        self.bodies += o.bodies;
    }
}

/// Optimiser options.
#[derive(Clone, Debug)]
pub struct Options {
    /// Run bodies on the rayon pool.
    pub parallel: bool,
    /// Serial only: run `carc_ir::verify` on the whole design after every pass on every body and
    /// panic naming the pass. Slow; for tests.
    pub verify_each: bool,
    /// Maximum pipeline iterations per body.
    pub max_iters: u32,
    /// Waveform tracing is on: variables are observable unless `no_trace`.
    pub trace: bool,
    /// Enable each pass.
    pub simplify_cfg: bool,
    pub mem2reg: bool,
    pub fold: bool,
    pub gvn: bool,
    pub dce: bool,
    pub dead_storage: bool,
    /// If-conversion of blocking-store diamonds and constant switches (`ifconv`). Off unless
    /// `CARC_IFCONV=1`: on VeeR-EL2 it costs 0.7 % instructions for no fewer cycles.
    pub ifconv: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            parallel: true,
            verify_each: false,
            max_iters: 8,
            trace: false,
            simplify_cfg: true,
            mem2reg: true,
            fold: true,
            gvn: true,
            dce: true,
            dead_storage: true,
            ifconv: std::env::var_os("CARC_IFCONV").is_some(),
        }
    }
}

/// What the optimiser knows about how a body is used.
#[derive(Clone, Debug)]
pub struct BodyInfo {
    /// Reads of non-local storage define sensitivity and must be kept.
    pub anchors_reads: bool,
    /// Local values survive past the end of the body (re-run of an `always`, static function).
    pub locals_persist: bool,
    /// Static-lifetime function: locals are shared by all activations.
    pub static_fn: bool,
    /// Dead variables of the owning definition (indexed by `VarId`); empty for packages.
    pub dead_vars: Arc<[bool]>,
}

/// Context handed to passes.
pub struct Cx<'a> {
    /// Types (read only: passes never intern).
    pub types: &'a TypeTable,
    /// Body facts.
    pub info: &'a BodyInfo,
    /// Options.
    pub opts: &'a Options,
}

/// A body-local transformation.
pub trait Pass: Sync {
    /// Short name.
    fn name(&self) -> &'static str;
    /// Run; returns true if the body changed.
    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool;
}

fn pipeline(opts: &Options) -> Vec<Box<dyn Pass>> {
    let mut v: Vec<Box<dyn Pass>> = Vec::new();
    if opts.simplify_cfg {
        v.push(Box::new(simplify_cfg::SimplifyCfg));
    }
    if opts.mem2reg {
        v.push(Box::new(mem2reg::Forward));
    }
    if opts.fold {
        v.push(Box::new(fold::Fold));
    }
    if opts.gvn {
        v.push(Box::new(gvn::Gvn));
    }
    if opts.simplify_cfg {
        v.push(Box::new(declsw::DecSw));
    }
    if opts.simplify_cfg && opts.ifconv {
        v.push(Box::new(ifconv::IfConv));
    }
    if opts.mem2reg {
        v.push(Box::new(mem2reg::DeadStores));
    }
    if opts.dead_storage {
        v.push(Box::new(deadstore::DeadVarWrites));
    }
    if opts.dce {
        v.push(Box::new(dce::Dce));
    }
    v
}

/// Run one pass; when it changed the body, drop orphaned values so the body stays verifiable.
fn run_pass(p: &dyn Pass, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
    let changed = p.run(body, cx, stats);
    if changed {
        util::compact_values(body);
    }
    changed
}

/// Run the pipeline on one body to a fixpoint.
pub fn optimize_body(
    body: &mut Body,
    types: &TypeTable,
    info: &BodyInfo,
    opts: &Options,
    passes: &[Box<dyn Pass>],
) -> Stats {
    let mut stats = Stats {
        bodies: 1,
        ..Stats::default()
    };
    let cx = Cx { types, info, opts };
    for _ in 0..opts.max_iters {
        stats.iterations += 1;
        let mut changed = false;
        for p in passes {
            changed |= run_pass(p.as_ref(), body, &cx, &mut stats);
        }
        if !changed {
            break;
        }
    }
    simplify_cfg::remove_unreachable(body);
    util::compact_values(body);
    stats
}

/// Bodies whose process has an explicit event list that indexes with body values
/// (`@(a[i], b[2])`). The list lives outside the body, so DCE and renumbering would leave its
/// `ValueId`s dangling; such bodies are left as lowered.
fn sens_pinned(def: &Definition) -> Vec<bool> {
    let mut pinned = vec![false; def.bodies.len()];
    for p in def.procs.iter() {
        if let Sensitivity::Explicit(e) = &p.sens {
            let mut any = false;
            for t in &e.terms {
                t.place.values(&mut |_| any = true);
            }
            if any {
                pinned[p.body.index()] = true;
            }
        }
    }
    pinned
}

fn body_infos(def: &Definition, dead: Arc<[bool]>, dead_storage: bool) -> Vec<BodyInfo> {
    let dead: Arc<[bool]> = if dead_storage {
        dead
    } else {
        Arc::from(Vec::new())
    };
    // None = unreferenced: conservative defaults.
    let mut seen = vec![false; def.bodies.len()];
    let mut anchors = vec![false; def.bodies.len()];
    let mut persist = vec![false; def.bodies.len()];
    let mut stat = vec![false; def.bodies.len()];
    let mut set = |b: BodyId, a: bool, p: bool, s: bool| {
        let i = b.index();
        seen[i] = true;
        anchors[i] |= a;
        persist[i] |= p;
        stat[i] |= s;
    };
    for p in def.procs.iter() {
        let a = matches!(p.sens, Sensitivity::Implicit);
        let pers = !matches!(p.kind, ProcKind::Initial | ProcKind::Final);
        set(p.body, a, pers, false);
    }
    for f in def.funcs.iter() {
        let st = f.lifetime == Lifetime::Static;
        set(f.body, true, st, st);
    }
    for v in def.vars.iter() {
        if let Some(b) = v.init {
            set(b, false, false, false);
        }
    }
    for body in def.bodies.iter() {
        for blk in body.blocks.iter() {
            if let Terminator::WaitCond { cond_body, .. } = &blk.term {
                set(*cond_body, true, true, false);
            }
            if let Terminator::Wait { event, .. } = &blk.term {
                for t in &event.terms {
                    if let Some(b) = t.iff {
                        set(b, true, true, false);
                    }
                }
            }
        }
    }
    for p in def.procs.iter() {
        if let Sensitivity::Explicit(e) = &p.sens {
            for t in &e.terms {
                if let Some(b) = t.iff {
                    set(b, true, true, false);
                }
            }
        }
    }
    (0..def.bodies.len())
        .map(|i| BodyInfo {
            anchors_reads: anchors[i] || !seen[i],
            locals_persist: persist[i] || !seen[i],
            static_fn: stat[i],
            dead_vars: dead.clone(),
        })
        .collect()
}

/// Optimise every body of `d` in place. Deterministic: the result does not depend on
/// `opts.parallel` or the thread count.
pub fn optimize(d: &mut Design, opts: &Options) -> Stats {
    let mut total = Stats::default();
    cargs::specialise_wide_const_args(d);
    follower::drop_inert(d);
    let rounds = if opts.dead_storage { 2 } else { 1 };
    for _ in 0..rounds {
        let s = optimize_once(d, opts);
        let again = s.dead_var_writes > 0;
        total.merge(&s);
        if !again {
            break;
        }
    }
    total
}

fn optimize_once(d: &mut Design, opts: &Options) -> Stats {
    let passes = pipeline(opts);
    // Serial analysis: dead variables and body roles.
    let ext = if opts.dead_storage {
        deadstore::externally_referenced(d)
    } else {
        Default::default()
    };
    let def_infos: Vec<Vec<BodyInfo>> = d
        .defs
        .iter_enumerated()
        .map(|(di, def)| {
            let dead: Arc<[bool]> = if opts.dead_storage {
                Arc::from(deadstore::dead_vars(d, di, &ext, opts.trace))
            } else {
                Arc::from(Vec::new())
            };
            body_infos(def, dead, opts.dead_storage)
        })
        .collect();
    let pkg_info = BodyInfo {
        anchors_reads: true,
        locals_persist: true,
        static_fn: false,
        dead_vars: Arc::from(Vec::new()),
    };
    if opts.verify_each {
        let mut total = Stats::default();
        for (di, infos) in def_infos.iter().enumerate() {
            let pinned = sens_pinned(&d.defs[DefId::new(di)]);
            for (bi, info) in infos.iter().enumerate() {
                if pinned[bi] {
                    continue;
                }
                let (di_id, bi_id) = (DefId::new(di), BodyId::new(bi));
                total.merge(&run_verified(d, di_id, bi_id, info, opts, &passes));
            }
        }
        return total;
    }
    let Design {
        types,
        defs,
        packages,
        ..
    } = d;
    let types: &TypeTable = types;
    let mut items: Vec<(&mut Body, &BodyInfo)> = Vec::new();
    for (def, infos) in defs.iter_mut().zip(&def_infos) {
        let pinned = sens_pinned(def);
        for ((b, info), pin) in def.bodies.iter_mut().zip(infos).zip(pinned) {
            if !pin {
                items.push((b, info));
            }
        }
    }
    for pkg in packages.iter_mut() {
        for b in pkg.bodies.iter_mut() {
            items.push((b, &pkg_info));
        }
    }
    let one = |(b, info): &mut (&mut Body, &BodyInfo)| optimize_body(b, types, info, opts, &passes);
    let mut total = Stats::default();
    if opts.parallel {
        let parts: Vec<Stats> = items.par_iter_mut().map(one).collect();
        parts.iter().for_each(|s| total.merge(s));
    } else {
        for it in items.iter_mut() {
            total.merge(&one(it));
        }
    }
    total
}

fn run_verified(
    d: &mut Design,
    di: DefId,
    bi: BodyId,
    info: &BodyInfo,
    opts: &Options,
    passes: &[Box<dyn Pass>],
) -> Stats {
    let mut stats = Stats {
        bodies: 1,
        ..Stats::default()
    };
    for _ in 0..opts.max_iters {
        stats.iterations += 1;
        let mut changed = false;
        for p in passes {
            let mut body = d.defs[di].bodies[bi].clone();
            let cx = Cx {
                types: &d.types,
                info,
                opts,
            };
            changed |= run_pass(p.as_ref(), &mut body, &cx, &mut stats);
            d.defs[di].bodies[bi] = body;
            if let Err(e) = verify(d) {
                panic!(
                    "pass {} broke {di}/{bi}: {}",
                    p.name(),
                    e.into_iter().take(5).collect::<Vec<_>>().join("; ")
                );
            }
        }
        if !changed {
            break;
        }
    }
    simplify_cfg::remove_unreachable(&mut d.defs[di].bodies[bi]);
    util::compact_values(&mut d.defs[di].bodies[bi]);
    stats
}
