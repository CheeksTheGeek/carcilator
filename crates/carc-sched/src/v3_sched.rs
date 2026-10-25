// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Sched.cpp (Verilator 5.053 rev 1838b6ed0): the scheduling driver.
//!
//! Ported: the whole driver (`schedule`, V3Sched.cpp:787-1049), `createEvalRegion`
//! (:113-201), `gatherLogicClasses` (:206-246), `orderSequentially` (:251-318), the
//! static/initial/postponed/final functions (:323-372), `createSettle` (:388-429),
//! `createIcoRegion` (:434-565) and `createEval` (:582-766), and the data structures of
//! V3Sched.h (see [`crate::sched_h`]).
//!
//! Not ported, each reached through an explicit panic so nothing is silently skipped:
//! * V3Order, V3SchedAcyclic, V3SchedPartition, V3SchedReplicate: need V3Graph (lane
//!   p3-graph); [`crate::v3_order::order`] etc. are stubs that panic.
//! * V3SchedTiming (`prepareTiming`, `TimingKit` methods, `beforeTrigVisitor`): designs with
//!   timing constructs panic in [`prepare_timing`]; without them the timing kit is empty.
//! * V3SchedVirtIface / V3SchedCovergroup: designs with virtual interfaces or covergroups
//!   panic; without them the kits are empty.
//! * `V3Stats::statsStage` has no counterpart in the Rust statistics collector; the
//!   `sched-*` stage markers are skipped (the size statistics are still recorded).

use std::collections::{BTreeSet, HashMap, HashSet};

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VDirection, VEdgeType};
use carc_passes::Ctx;
use carc_util::FileLineId;

use crate::astutil::{self as au};
use crate::netlist_ext::{self as nl, VEval};
use crate::sched_h::{
    self as sh, CovergroupRefBindings, LogicByScope, LogicClasses, LogicRegions, LogicReplicas,
    TimingKit, VirtIfaceTriggers,
};
use crate::v3_order::{self, ExternalTriggersProvider};
use crate::v3_sched_acyclic::break_cycles;
use crate::v3_sched_partition::partition;
use crate::v3_sched_replicate::replicate_logic;
use crate::v3_sched_trigger::{ExtraTriggers, TriggerKit};
use crate::v3_sched_util::{self as util, SplitState};
use crate::v3_sen_expr_builder::SenExprBuilder;

// ---------------------------------------------------------------------------------------
// Utility functions

/// V3Sched.cpp:61 `getSenTreesUsedBy`. `user1SetOnce` is replaced by a set.
fn get_sen_trees_used_by(ast: &Ast, lbsps: &[&LogicByScope]) -> Vec<NodeId> {
    let mut seen: HashSet<NodeId> = HashSet::new();
    let mut result = Vec::new();
    for lbsp in lbsps {
        for entry in lbsp.iter() {
            let sen_treep = ast
                .active_data(entry.activep)
                .sentreep
                .expect("Active without sentree");
            if !seen.insert(sen_treep) {
                continue;
            }
            if sh::has_clocked(ast, sen_treep) || sh::has_hybrid(ast, sen_treep) {
                result.push(sen_treep);
            }
        }
    }
    result
}

/// V3Sched.cpp:75 `addTriggerIndices`.
fn add_trigger_indices(ast: &Ast, lbs: &mut LogicByScope, trig_kit: &TriggerKit, pre: bool) {
    for entry in lbs.iter_mut() {
        let sen_treep = ast
            .active_data(entry.activep)
            .sentreep
            .expect("Active without sentree");
        if sh::has_combo(ast, sen_treep) {
            continue;
        }
        entry.triggers = trig_kit.trigger_indices(ast, sen_treep, pre);
    }
}

/// V3Sched.cpp:86 `addTriggeredIface`. Without virtual interfaces (the only supported case,
/// see [`make_virt_iface_triggers`]) no variable has `sensIfacep` or is a virtual interface,
/// so this is never needed and has nothing to add.
fn add_triggered_iface(_triggers: &mut BTreeSet<u32>) {}

// ---------------------------------------------------------------------------------------
// Eval region builder

/// Arguments of `createEvalRegion` that vary per region.
struct EvalRegion<'a> {
    /// The entry point of the current region
    eval: VEval,
    /// Index of the region's 'first iteration' extra trigger, if it has one, otherwise ignored
    first_iter_trigger: u32,
    /// The trigger vector - may be none if no triggers or using `condp`
    trigp: Option<NodeId>,
    /// Explicit condition that must be true to run `phase_workp`
    condp: Option<NodeId>,
    /// Prep statements run before checking triggers
    phase_prepp: Option<NodeId>,
    /// The work to do if anything triggered
    phase_workp: Option<NodeId>,
    /// Extra statements to run after the work, even if no triggers fired. Passed the execute
    /// flag, which must be set to true if we must continue and loop again.
    phase_extra: Option<Box<dyn FnOnce(&mut Ast, NodeId) -> Option<NodeId> + 'a>>,
}

/// V3Sched.cpp:113 `createEvalRegion`: create the evaluation function of a scheduling region.
fn create_eval_region(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    trig_kit: &mut TriggerKit,
    region: EvalRegion<'_>,
) {
    let EvalRegion {
        eval,
        first_iter_trigger,
        trigp,
        condp,
        phase_prepp,
        phase_workp,
        phase_extra,
    } = region;
    assert!(
        trigp.is_none() || condp.is_none(),
        "Cannot use both 'trigp' and 'condp' in 'createEvalRegion'"
    );
    assert!(
        !eval.first_iteration() || trigp.is_some(),
        "Region without triggers cannot need a first iteration flag"
    );

    let tag = eval.tag();
    let flp = ast.fileline(netlist);

    // Populate the trigger dump entry point function
    if trigp.is_some() {
        let dump_funcp = nl::dump_triggers_funcp(ast, netlist, ctx, eval);
        let dumpp = trig_kit.new_dump_call(ast, netlist, ctx, trigp, &tag, false);
        if let Some(d) = dumpp {
            au::cfunc_add_stmtsp(ast, dump_funcp, d);
        }
    }

    let funcp = nl::eval_funcp(ast, netlist, ctx, eval);

    // A flag is passed from the run-time eval loop if this is the first iteration of the
    // current loop
    if eval.first_iteration() {
        let bit = au::find_basic_dtype(ast, netlist, flp, carc_ast::VBasicDTypeKwd::BIT);
        let first_iter_argp =
            util::new_argument(ast, funcp, bit, "firstIteration", VDirection::INPUT);

        // Set the region's 'first iteration' trigger straight from the argument
        let stmt = trig_kit.new_extra_trigger_assignment(
            ast,
            netlist,
            first_iter_argp,
            first_iter_trigger,
        );
        au::cfunc_add_stmtsp(ast, funcp, stmt);

        // Only 'stl' also needs a module level flag, for design logic that reads it directly
        // (see V3Timing). (V3Sched.cpp:159)
        if eval == VEval::STL {
            let first_iterp = nl::stl_first_iterationp(ast, netlist);
            let varp = ast.var_scope_data(first_iterp).varp.expect("varp");
            ast.var_data_mut(varp).no_reset = true;
            ast.var_data_mut(varp).is_internal = true;
            let lhs = au::new_var_ref(ast, flp, first_iterp, VAccess::WRITE);
            let rhs = au::new_var_ref(ast, flp, first_iter_argp, VAccess::READ);
            let assign = au::new_assign(ast, flp, lhs, rhs);
            au::cfunc_add_stmtsp(ast, funcp, assign);
        }
    }

    // Add the preparatory statements
    if let Some(p) = phase_prepp {
        au::cfunc_add_stmtsp(ast, funcp, p);
    }

    // The execute flag
    let execute_flagp = nl::create_temp_width(ast, netlist, &format!("__V{tag}Execute"), 1);
    let evarp = ast.var_scope_data(execute_flagp).varp.expect("varp");
    ast.var_data_mut(evarp).no_reset = true;

    // If there is work in this region, execute it if any triggers fired
    if let Some(workp) = phase_workp {
        let lhsp = au::new_var_ref(ast, flp, execute_flagp, VAccess::WRITE);
        // If using explicit condition, that directly determines whether to execute,
        // otherwise check if any triggers are fired
        let rhsp = match condp {
            Some(c) => c,
            None => trig_kit.new_any_set_call(ast, netlist, ctx, trigp),
        };
        let assign = au::new_assign(ast, flp, lhsp, rhsp);
        au::cfunc_add_stmtsp(ast, funcp, assign);

        // Add the work
        let condref = au::new_var_ref(ast, flp, execute_flagp, VAccess::READ);
        let ifp = au::new_if(ast, flp, condref, Some(workp), None);
        au::cfunc_add_stmtsp(ast, funcp, ifp);
    }

    // Construct the extra statements
    let extra_workp = match phase_extra {
        Some(f) => f(ast, execute_flagp),
        None => None,
    };
    if let Some(e) = extra_workp {
        au::cfunc_add_stmtsp(ast, funcp, e);
    }

    // The function returns true iff it did run work
    let retp = if phase_workp.is_some() || extra_workp.is_some() {
        au::new_var_ref(ast, flp, execute_flagp, VAccess::READ)
    } else {
        au::new_const_bit_false(ast, netlist, flp)
    };
    let ret = au::new_creturn(ast, flp, retp);
    au::cfunc_add_stmtsp(ast, funcp, ret);
}

// ---------------------------------------------------------------------------------------
// Collect and classify all logic in the design

/// V3Sched.cpp:206 `gatherLogicClasses`.
fn gather_logic_classes(ast: &mut Ast, netlist: NodeId) -> LogicClasses {
    let mut result = LogicClasses::default();

    let mut scopes = Vec::new();
    au::foreach(ast, netlist, &mut |n| {
        if ast.kind(n) == NodeKind::Scope {
            scopes.push(n);
        }
    });
    for scopep in scopes {
        let mut actives = Vec::new();
        au::foreach(ast, scopep, &mut |n| {
            if ast.kind(n) == NodeKind::Active {
                actives.push(n);
            }
        });
        for activep in actives {
            let sen_treep = ast
                .active_data(activep)
                .sentreep
                .expect("Active without sentree");
            let single = |ast: &Ast, what: &str| {
                assert!(
                    ast.next(ast.op(sen_treep, 1).expect("items")).is_none(),
                    "{what} with additional sensitivities"
                );
            };
            let first_stmt_kind = sh::active_stmtsp(ast, activep).map(|s| ast.kind(s));
            if sh::has_static(ast, sen_treep) {
                single(ast, "static initializer");
                result.static_.add_active(scopep, activep);
            } else if sh::has_initial(ast, sen_treep) {
                single(ast, "'initial' logic");
                result.initial.add_active(scopep, activep);
            } else if sh::has_final(ast, sen_treep) {
                single(ast, "'final' logic");
                result.final_.add_active(scopep, activep);
            } else if sh::has_combo(ast, sen_treep) {
                single(ast, "combinational logic");
                if first_stmt_kind == Some(NodeKind::AlwaysPostponed) {
                    result.postponed.add_active(scopep, activep);
                } else {
                    result.comb.add_active(scopep, activep);
                }
            } else {
                assert!(sh::has_clocked(ast, sen_treep), "What else could it be?");
                match first_stmt_kind {
                    Some(NodeKind::AlwaysObserved) => result.observed.add_active(scopep, activep),
                    Some(NodeKind::AlwaysReactive) => result.reactive.add_active(scopep, activep),
                    _ => result.clocked.add_active(scopep, activep),
                }
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------------------
// Simple ordering in source order

/// `AstNodeProcedure::isSuspendable()`.
fn proc_suspendable(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::Always => ast.always_data(id).suspendable,
        NodeKind::AlwaysPost => ast.always_post_data(id).suspendable,
        NodeKind::AlwaysPre => ast.always_pre_data(id).suspendable,
        NodeKind::AlwaysObserved => ast.always_observed_data(id).suspendable,
        NodeKind::AlwaysReactive => ast.always_reactive_data(id).suspendable,
        NodeKind::AlwaysPostponed => ast.always_postponed_data(id).suspendable,
        NodeKind::Initial => ast.initial_data(id).suspendable,
        NodeKind::InitialStatic => ast.initial_static_data(id).suspendable,
        NodeKind::InitialAutomatic => ast.initial_automatic_data(id).suspendable,
        NodeKind::Final => ast.final_data(id).suspendable,
        k => unreachable!("not a procedure: {k:?}"),
    }
}

/// `AstNodeProcedure::needProcess()`.
fn proc_need_process(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::Always => ast.always_data(id).need_process,
        NodeKind::AlwaysPost => ast.always_post_data(id).need_process,
        NodeKind::AlwaysPre => ast.always_pre_data(id).need_process,
        NodeKind::AlwaysObserved => ast.always_observed_data(id).need_process,
        NodeKind::AlwaysReactive => ast.always_reactive_data(id).need_process,
        NodeKind::AlwaysPostponed => ast.always_postponed_data(id).need_process,
        NodeKind::Initial => ast.initial_data(id).need_process,
        NodeKind::InitialStatic => ast.initial_static_data(id).need_process,
        NodeKind::InitialAutomatic => ast.initial_automatic_data(id).need_process,
        NodeKind::Final => ast.final_data(id).need_process,
        k => unreachable!("not a procedure: {k:?}"),
    }
}

/// V3Sched.cpp:251 `orderSequentially`.
fn order_sequentially(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    split: &mut SplitState,
    funcp: NodeId,
    lbs: &LogicByScope,
) {
    // Create new subfunc for scope
    fn create_new_sub_funcp(
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        funcp: NodeId,
        scopep: NodeId,
    ) -> NodeId {
        let sub_name = format!(
            "{}__{}",
            ast.c_func_data(funcp).name,
            au::scope_name_dotless(ast, scopep)
        );
        let fl = ast.fileline(scopep);
        let sub_funcp = au::new_cfunc(ast, &ctx.opts, fl, &sub_name, scopep, "");
        let slow = ast.c_func_data(funcp).slow;
        let d = ast.c_func_data_mut(sub_funcp);
        d.is_loose = true;
        d.is_const = carc_ast::VBoolOrUnknown::FALSE;
        d.decl_private = true;
        d.slow = slow;
        au::scope_add_blocksp(ast, scopep, sub_funcp);
        // Call it from the top function
        let call = util::call_void_func(ast, netlist, Some(sub_funcp)).unwrap();
        au::cfunc_add_stmtsp(ast, funcp, call);
        sub_funcp
    }

    // AstScope -> AstCFunc: the sub-function for the scope (user1)
    let mut sub_funcs: HashMap<NodeId, NodeId> = HashMap::new();
    for entry in lbs.iter() {
        let scopep = entry.scopep;
        let activep = entry.activep;
        // Create a sub-function per scope so we can V3Combine them later
        if !sub_funcs.contains_key(&scopep) {
            let f = create_new_sub_funcp(ast, netlist, ctx, funcp, scopep);
            sub_funcs.insert(scopep, f);
        }
        // Add statements to sub-function
        for logicp in ast.op_list(activep, 2) {
            let sub_funcp = sub_funcs[&scopep];
            if ast.kind(logicp).is_node_procedure() {
                if let Some(bodyp) = ast.op(logicp, 2) {
                    let bodyp = ast.unlink_fr_back_with_next(bodyp);
                    // If the process is suspendable, we need a separate function (a coroutine)
                    if proc_suspendable(ast, logicp) {
                        panic!(
                            "suspendable process in scheduler: needs V3SchedTiming (not ported)"
                        );
                    }
                    au::cfunc_add_stmtsp(ast, sub_funcp, bodyp);
                    if proc_need_process(ast, logicp) {
                        ast.c_func_data_mut(sub_funcp).need_process = true;
                    }
                }
            } else {
                let (logicp, relinker) = ast.unlink_fr_back(logicp);
                relinker.discard();
                au::cfunc_add_stmtsp(ast, sub_funcp, logicp);
            }
        }
        if ast.back(activep).is_some() {
            ast.unlink_fr_back(activep).1.discard();
        }
        ast.delete_tree(activep);
    }
    // Split sub-functions once complete
    for entry in lbs.iter() {
        if let Some(sub_funcp) = sub_funcs.remove(&entry.scopep) {
            util::split_check(ast, netlist, ctx, split, Some(sub_funcp));
        }
    }
}

// ---------------------------------------------------------------------------------------
// Create simply ordered functions

/// `FileLine::operatorCompare` (V3FileLine.h:463), without the msgEn / tokenNum tie-breaks.
fn fileline_compare(ctx: &Ctx, a: FileLineId, b: FileLineId) -> std::cmp::Ordering {
    let f = &ctx.diag.files;
    let key = |x: FileLineId| {
        (
            f.file_number(x),
            f.first_lineno(x),
            f.first_column(x),
            f.last_lineno(x).wrapping_sub(f.first_lineno(x)),
            f.last_column(x),
        )
    };
    key(a).cmp(&key(b))
}

/// V3Sched.cpp:323 `createStatic`.
fn create_static(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    split: &mut SplitState,
    logic_classes: &LogicClasses,
) -> NodeId {
    let funcp = nl::eval_funcp(ast, netlist, ctx, VEval::STATIC);

    let orig = &logic_classes.static_;
    if orig.len() <= 1 {
        order_sequentially(ast, netlist, ctx, split, funcp, orig);
        return funcp;
    }

    // Level-based module sorting can reorder packages so that an importing package runs before
    // the imported one. Re-sort package entries by source file position to restore compilation
    // order (IEEE 1800-2023 26.3). (V3Sched.cpp:332)
    let mut indices: Vec<usize> = (0..orig.len()).collect();
    let is_pkg = |ast: &Ast, i: usize| {
        ast.scope_data(orig.get(i).scopep)
            .modp
            .is_some_and(|m| ast.kind(m) == NodeKind::Package)
    };
    let mod_fl =
        |ast: &Ast, i: usize| ast.fileline(ast.scope_data(orig.get(i).scopep).modp.unwrap());
    // std::stable_sort with a strict-weak "less" comparator
    let ast_ref: &Ast = ast;
    indices.sort_by(|&a, &b| {
        let (pa, pb) = (is_pkg(ast_ref, a), is_pkg(ast_ref, b));
        if pa != pb {
            // Packages before non-packages
            return if pa {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        if pa && pb {
            // Sort packages by source file position (compilation order)
            return fileline_compare(ctx, mod_fl(ast_ref, a), mod_fl(ast_ref, b));
        }
        std::cmp::Ordering::Equal // Both non-package: preserve original order
    });
    let mut sorted = LogicByScope::new();
    for i in indices {
        sorted.add_active(orig.get(i).scopep, orig.get(i).activep);
    }

    order_sequentially(ast, netlist, ctx, split, funcp, &sorted);
    funcp // Not splitting yet as it is not final
}

/// V3Sched.cpp:356 `createInitial`.
fn create_initial(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    split: &mut SplitState,
    lc: &LogicClasses,
) {
    let funcp = nl::eval_funcp(ast, netlist, ctx, VEval::INITIAL);
    order_sequentially(ast, netlist, ctx, split, funcp, &lc.initial);
    util::split_check(ast, netlist, ctx, split, Some(funcp));
}

/// V3Sched.cpp:362 `createPostponed`.
fn create_postponed(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    split: &mut SplitState,
    lc: &LogicClasses,
) {
    let funcp = nl::eval_funcp(ast, netlist, ctx, VEval::POSTPONED);
    order_sequentially(ast, netlist, ctx, split, funcp, &lc.postponed);
    util::split_check(ast, netlist, ctx, split, Some(funcp));
}

/// V3Sched.cpp:368 `createFinal`.
fn create_final(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    split: &mut SplitState,
    lc: &LogicClasses,
) {
    let funcp = nl::eval_funcp(ast, netlist, ctx, VEval::FINAL);
    order_sequentially(ast, netlist, ctx, split, funcp, &lc.final_);
    util::split_check(ast, netlist, ctx, split, Some(funcp));
}

/// Prep statements shared by the 'stl' and 'ico' regions: compute the current triggers.
fn comp_and_dump(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    trig_kit: &mut TriggerKit,
) -> Option<NodeId> {
    let stmtp = trig_kit.new_comp_base_call(ast, netlist);
    if let Some(s) = stmtp {
        let name = trig_kit.name().to_string();
        let vscp = trig_kit.vscp();
        let dump = trig_kit.new_dump_call(ast, netlist, ctx, vscp, &name, true);
        ast.add_next_null(Some(s), dump);
    }
    stmtp
}

/// V3Sched.cpp:388 `createSettle`: order the combinational logic to create the 'stl' region.
fn create_settle(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    split: &mut SplitState,
    init_funcp: NodeId,
    sen_expr_builder: &mut SenExprBuilder,
    logic_classes: &LogicClasses,
    cg_ref_bindings: &CovergroupRefBindings,
) {
    // Clone, because ordering is destructive, but we still need them for the other regions
    let mut comb = logic_classes.comb.clone_lbs(ast);
    let mut hybrid = logic_classes.hybrid.clone_lbs(ast);

    // We have an extra trigger denoting this is the first iteration of the settle loop
    let mut extra_triggers = ExtraTriggers::new();
    let first_iteration_trigger = extra_triggers.allocate("first iteration");

    // Gather the relevant sensitivity expressions and create the trigger kit
    let sen_treeps = get_sen_trees_used_by(ast, &[&comb, &hybrid]);
    let mut trig_kit = TriggerKit::create(
        ast,
        netlist,
        ctx,
        split,
        init_funcp,
        sen_expr_builder,
        &[],
        &sen_treeps,
        "stl",
        &extra_triggers,
        true,
        false,
    );

    // Add trigger indices (comb has none, so only do the hybrid)
    add_trigger_indices(ast, &mut hybrid, &trig_kit, false);

    // First trigger is for pure combinational triggers (first iteration)
    let input_changed = trig_kit.extra_trigger_index(first_iteration_trigger);

    // Create and the body function
    let trig_vscp = trig_kit.vscp();
    let provider = move |_: &Ast, _: NodeId, triggers: &mut BTreeSet<u32>| {
        triggers.insert(input_changed);
    };
    let stl_funcp = v3_order::order(
        ast,
        netlist,
        ctx,
        &mut [&mut comb, &mut hybrid],
        &trig_kit,
        trig_vscp,
        cg_ref_bindings,
        "stl",
        false,
        true,
        &provider,
    );
    util::split_check(ast, netlist, ctx, split, Some(stl_funcp));

    // Create the region evaluation function
    let prep = comp_and_dump(ast, netlist, ctx, &mut trig_kit);
    let work = util::call_void_func(ast, netlist, Some(stl_funcp));
    create_eval_region(
        ast,
        netlist,
        ctx,
        &mut trig_kit,
        EvalRegion {
            eval: VEval::STL,
            first_iter_trigger: first_iteration_trigger,
            trigp: trig_vscp,
            condp: None,
            phase_prepp: prep,
            phase_workp: work,
            phase_extra: None,
        },
    );
}

// ---------------------------------------------------------------------------------------
// Order the replicated combinational logic to create the 'ico' region

/// V3Sched.cpp:434 `createIcoRegion`.
#[allow(clippy::too_many_arguments)]
fn create_ico_region(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    split: &mut SplitState,
    init_funcp: NodeId,
    sen_expr_builder: &mut SenExprBuilder,
    logic: &mut LogicByScope,
    cg_ref_bindings: &CovergroupRefBindings,
) {
    // SystemC only: Any top level inputs feeding a combinational logic must be marked, so we
    // can make them sc_sensitive (V3Sched.cpp:440)
    if ctx.opts.sc {
        let mut vars = Vec::new();
        logic.foreach_logic(ast, &mut |logicp| {
            au::foreach(ast, logicp, &mut |n| {
                if ast.kind(n) != NodeKind::VarRef {
                    return;
                }
                let d = ast.var_ref_data(n);
                if d.access == VAccess::WRITE {
                    return;
                }
                let Some(vscp) = d.var_scopep else { return };
                let scopep = ast.var_scope_data(vscp).scopep.expect("scopep");
                let varp = ast.var_scope_data(vscp).varp.expect("varp");
                if ast.scope_data(scopep).above_scopep.is_none() && is_non_output(ast, varp) {
                    vars.push(varp);
                }
            });
        });
        for varp in vars {
            ast.var_data_mut(varp).sc_sensitive = true;
        }
    }

    // We have some extra trigger denoting external conditions
    let dpi_export_trigger_vscp = ast.netlist_data(netlist).dpi_export_triggerp;

    let mut extra_triggers = ExtraTriggers::new();
    let first_iteration_trigger = extra_triggers.allocate("first iteration");
    let dpi_export_trigger_index = if dpi_export_trigger_vscp.is_some() {
        extra_triggers.allocate("DPI export trigger")
    } else {
        u32::MAX
    };

    // Create the input change detect SenTrees. (V3Sched.cpp:466)
    let mut inp2changedp: HashMap<NodeId, NodeId> = HashMap::new();
    let mut ico_change_sen_treeps: Vec<NodeId> = Vec::new();
    if ctx.opts.fico_change_detect.unwrap_or(true) {
        let flp = ast.fileline(netlist);
        let scopep = nl::top_scope_scopep(ast, netlist);
        for vscp in ast.op_list(scopep, 1) {
            let varp = ast.var_scope_data(vscp).varp.expect("varp");
            // Only for top level ports, assume outputs don't change externally
            if !is_primary_inish(ast, varp) {
                continue;
            }
            // Don't do if written by the design - wouldn't update the change detect 'prev' value
            if ast.var_data(varp).ico_maybe_written {
                continue;
            }
            // Don't do if forceable, as we can't see the actual value - belt and braces
            if ast.var_data(varp).is_forceable || ast.var_data(varp).is_forced_by_code {
                continue;
            }
            // Can't handle unpacked arrays (they have special types when primary input)
            let dt = ast.dtype(vscp).expect("dtype");
            if ast.kind(au::skip_refp(ast, dt)) == NodeKind::UnpackArrayDType {
                continue;
            }
            // Similarly to arrays, can't handle SystemC types
            if ast.var_data(varp).sc {
                continue;
            }
            // Create a sen tree triggered when this input changes
            assert!(
                !inp2changedp.contains_key(&vscp),
                "Duplicate input change detect trigger"
            );
            let refp = au::new_var_ref(ast, flp, vscp, VAccess::READ);
            let sen_itemp = new_sen_item(ast, flp, VEdgeType::CHANGED, refp);
            let sen_treep = new_sen_tree(ast, flp, sen_itemp);
            inp2changedp.insert(vscp, sen_treep);
            ico_change_sen_treeps.push(sen_treep);
        }
    }
    ctx.diag.stats.add(
        "Scheduling, 'ico' change detect triggers",
        ico_change_sen_treeps.len() as f64,
    );

    // Gather the relevant sensitivity expressions and create the trigger kit
    let mut sen_treeps = get_sen_trees_used_by(ast, &[logic]);
    sen_treeps.extend(ico_change_sen_treeps.iter().copied());
    let mut trig_kit = TriggerKit::create(
        ast,
        netlist,
        ctx,
        split,
        init_funcp,
        sen_expr_builder,
        &[],
        &sen_treeps,
        "ico",
        &extra_triggers,
        false,
        false,
    );
    let _ = sen_expr_builder.get_and_clear_results();

    if let Some(v) = dpi_export_trigger_vscp {
        trig_kit.add_extra_trigger_assignment(ast, netlist, v, dpi_export_trigger_index);
    }

    // Add trigger indices
    add_trigger_indices(ast, logic, &trig_kit, false);

    // The 'first iteration' trigger for top level inputs
    let first_iter_trigger = trig_kit.extra_trigger_index(first_iteration_trigger);

    // Create and Order the body function
    let trig_vscp = trig_kit.vscp();
    let dpi_trigger = if dpi_export_trigger_vscp.is_some() {
        Some(trig_kit.extra_trigger_index(dpi_export_trigger_index))
    } else {
        None
    };
    let ico_funcp = {
        let kit = &trig_kit;
        let inp2 = &inp2changedp;
        let provider = |ast: &Ast, vscp: NodeId, triggers: &mut BTreeSet<u32>| {
            let varp = ast.var_scope_data(vscp).varp.expect("varp");
            // If it has an explicit change detect trigger, use that, otherwise fall back to
            // using the 'first iteration' trigger
            if let Some(&sen_treep) = inp2.get(&vscp) {
                let item = ast.op(sen_treep, 1).expect("sensesp");
                triggers.insert(kit.sen_item2_trig_idx(ast, item) as u32);
            } else if is_primary_inish(ast, varp)
                || is_sig_user_rw_public(ast, varp)
                || ast.var_data(varp).sampled
            {
                triggers.insert(first_iter_trigger);
            }
            // Add other triggers
            if ast.var_data(varp).is_written_by_dpi {
                triggers.insert(dpi_trigger.expect("DPI export trigger"));
            }
            if ast.var_data(varp).sens_ifacep.is_some() {
                add_triggered_iface(triggers);
            }
        };
        v3_order::order(
            ast,
            netlist,
            ctx,
            &mut [logic],
            kit,
            trig_vscp,
            cg_ref_bindings,
            "ico",
            false,
            false,
            &provider,
        )
    };
    util::split_check(ast, netlist, ctx, split, Some(ico_funcp));

    // Create the region evaluation function
    let prep = comp_and_dump(ast, netlist, ctx, &mut trig_kit);
    let work = util::call_void_func(ast, netlist, Some(ico_funcp));
    create_eval_region(
        ast,
        netlist,
        ctx,
        &mut trig_kit,
        EvalRegion {
            eval: VEval::ICO,
            first_iter_trigger: first_iteration_trigger,
            trigp: trig_vscp,
            condp: None,
            phase_prepp: prep,
            phase_workp: work,
            phase_extra: None,
        },
    );

    // Release temporary input change detect SenTrees
    for sen_treep in ico_change_sen_treeps {
        ast.delete_tree(sen_treep);
    }
}

fn is_non_output(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp).direction;
    d == VDirection::INPUT
        || d == VDirection::INOUT
        || d == VDirection::REF
        || d == VDirection::CONSTREF
}

/// `AstVar::isPrimaryInish`.
fn is_primary_inish(ast: &Ast, varp: NodeId) -> bool {
    ast.var_data(varp).primary_io && is_non_output(ast, varp)
}

/// `AstVar::isSigUserRWPublic`.
fn is_sig_user_rw_public(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    d.sig_user_rw_public && d.var_type != carc_ast::VVarType::IFACEREF
}

fn new_sen_item(ast: &mut Ast, fl: FileLineId, edge: VEdgeType, sensp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::SenItem, fl);
    ast.sen_item_data_mut(id).edge_type = edge;
    ast.set_op(id, 1, sensp);
    id
}

fn new_sen_tree(ast: &mut Ast, fl: FileLineId, sensesp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::SenTree, fl);
    ast.set_op(id, 1, sensesp);
    id
}

// ---------------------------------------------------------------------------------------
// EvalKit groups items that have to be passed to createEval() for a given eval region

/// V3Sched.cpp:570 `EvalKit`.
#[derive(Clone, Copy, Default)]
struct EvalKit {
    /// The AstVarScope representing the region's trigger vector
    vscp: Option<NodeId>,
    /// The AstCFunc that evaluates the region's logic
    funcp: Option<NodeId>,
}

impl EvalKit {
    /// Is this kit used/required? (inverted)
    fn empty(&self) -> bool {
        self.funcp.is_none()
    }
}

// ---------------------------------------------------------------------------------------
// Create the evaluation function of each region of a time step

/// V3Sched.cpp:582 `createEval`.
fn create_eval(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    trig_kit: &mut TriggerKit,
    act_kit: EvalKit,
    nba_kit: EvalKit,
    obs_kit: EvalKit,
    react_kit: EvalKit,
    _timing_kit: &mut TimingKit,
) {
    let flp = ast.fileline(netlist);

    // Grab the delay scheduler variable, if any: none without V3SchedTiming
    let delay_sched_vscp: Option<NodeId> = None;
    // 'createReady' / 'createResume': none without V3SchedTiming
    assert!(
        trig_kit.vsc_accp().is_none(),
        "trigger accumulator needs V3SchedTiming"
    );

    // Create the 'act' region
    {
        // Compute the current 'act' triggers - the NBA triggers are the latched value
        let mut stmtsp = trig_kit.new_comp_base_call(ast, netlist);
        let vscp = trig_kit.vscp();
        let name = trig_kit.name().to_string();
        let dumpp = if stmtsp.is_some() {
            trig_kit.new_dump_call(ast, netlist, ctx, vscp, &name, true)
        } else {
            None
        };
        let ext = trig_kit.new_comp_ext_call(ast, netlist, nba_kit.vscp);
        stmtsp = ast.add_next_null(stmtsp, ext);
        stmtsp = ast.add_next_null(stmtsp, dumpp);
        // Latch the 'act' triggers under the 'nba' triggers
        let or = trig_kit.new_or_into_call(ast, netlist, ctx, nba_kit.vscp, act_kit.vscp);
        stmtsp = ast.add_next_null(stmtsp, or);
        // Work statements: invoke the 'act' function
        let workp = util::call_void_func(ast, netlist, act_kit.funcp);
        create_eval_region(
            ast,
            netlist,
            ctx,
            trig_kit,
            EvalRegion {
                eval: VEval::ACT,
                first_iter_trigger: 0,
                trigp: act_kit.vscp,
                condp: None,
                phase_prepp: stmtsp,
                phase_workp: workp,
                phase_extra: None,
            },
        );
    }

    // Create the 'inact' region
    assert!(delay_sched_vscp.is_none());
    create_eval_region(
        ast,
        netlist,
        ctx,
        trig_kit,
        EvalRegion {
            eval: VEval::INACT,
            first_iter_trigger: 0,
            trigp: None,
            // Use explicit condition: none without delays
            condp: None,
            phase_prepp: None,
            // Nothing to do if there are no delays at all in the design
            phase_workp: None,
            phase_extra: None,
        },
    );

    // Create the 'nba' region
    {
        let mut workp = None;
        // Latch the 'nba' trigger flags under the following region's trigger flags
        if !obs_kit.empty() {
            workp = trig_kit.new_or_into_call(ast, netlist, ctx, obs_kit.vscp, nba_kit.vscp);
        } else if !react_kit.empty() {
            workp = trig_kit.new_or_into_call(ast, netlist, ctx, react_kit.vscp, nba_kit.vscp);
        }
        // Invoke the 'nba' function
        let call = util::call_void_func(ast, netlist, nba_kit.funcp);
        workp = ast.add_next_null(workp, call);
        // Clear the 'nba' triggers
        let clear = trig_kit.new_clear_call(ast, netlist, ctx, nba_kit.vscp);
        workp = ast.add_next_null(workp, clear);

        // Extra work (not conditional on having had a fired trigger)
        let extra: Box<dyn FnOnce(&mut Ast, NodeId) -> Option<NodeId>> =
            Box::new(move |ast, continuep| {
                // Check if any dynamic NBAs are pending, if there are any in the design
                let nba_eventp = ast.netlist_data(netlist).nba_eventp?;
                let nba_event_triggerp = ast
                    .netlist_data(netlist)
                    .nba_event_triggerp
                    .expect("NBA event trigger var should exist");
                ast.netlist_data_mut(netlist).nba_eventp = None;
                ast.netlist_data_mut(netlist).nba_event_triggerp = None;

                // If a dynamic NBA is pending, clear the pending flag and fire the ready event
                let cond = au::new_var_ref(ast, flp, nba_event_triggerp, VAccess::READ);
                let ifp = au::new_if(ast, flp, cond, None, None);
                let s1 = util::set_var(ast, netlist, continuep, 1);
                ast.add_op(ifp, 2, s1);
                let s2 = util::set_var(ast, netlist, nba_event_triggerp, 0);
                ast.add_op(ifp, 2, s2);
                let target = au::new_var_ref(ast, flp, nba_eventp, VAccess::WRITE);
                let firep = au::new_cmethod_hard(ast, flp, target, au::cmethod::EVENT_FIRE, None);
                au::dtype_set_void(ast, netlist, firep);
                let stmt = au::make_stmt(ast, firep);
                ast.add_op(ifp, 2, stmt);
                Some(ifp)
            });
        create_eval_region(
            ast,
            netlist,
            ctx,
            trig_kit,
            EvalRegion {
                eval: VEval::NBA,
                first_iter_trigger: 0,
                trigp: nba_kit.vscp,
                condp: None,
                phase_prepp: None,
                phase_workp: workp,
                phase_extra: Some(extra),
            },
        );
    }

    // Create the 'obs' region
    {
        let mut workp = None;
        if !obs_kit.empty() {
            // Latch the Observed trigger flags under the Reactive trigger flags
            if !react_kit.empty() {
                workp = trig_kit.new_or_into_call(ast, netlist, ctx, react_kit.vscp, obs_kit.vscp);
            }
            // Invoke the 'obs' function
            let call = util::call_void_func(ast, netlist, obs_kit.funcp);
            workp = ast.add_next_null(workp, call);
            // Clear the 'obs' triggers
            let clear = trig_kit.new_clear_call(ast, netlist, ctx, obs_kit.vscp);
            workp = ast.add_next_null(workp, clear);
        }
        create_eval_region(
            ast,
            netlist,
            ctx,
            trig_kit,
            EvalRegion {
                eval: VEval::OBS,
                first_iter_trigger: 0,
                trigp: obs_kit.vscp,
                condp: None,
                phase_prepp: None,
                phase_workp: workp,
                phase_extra: None,
            },
        );
    }

    // Create the 'react' region
    {
        let mut workp = None;
        if !react_kit.empty() {
            // Invoke the 'react' function
            workp = util::call_void_func(ast, netlist, react_kit.funcp);
            // Clear the 'react' triggers
            let clear = trig_kit.new_clear_call(ast, netlist, ctx, react_kit.vscp);
            workp = ast.add_next_null(workp, clear);
        }
        create_eval_region(
            ast,
            netlist,
            ctx,
            trig_kit,
            EvalRegion {
                eval: VEval::REACT,
                first_iter_trigger: 0,
                trigp: react_kit.vscp,
                condp: None,
                phase_prepp: None,
                phase_workp: workp,
                phase_extra: None,
            },
        );
    }
}

// ---------------------------------------------------------------------------------------
// Preparation kits that only exist for designs using unported features

/// V3SchedVirtIface.cpp `makeVirtIfaceTriggers`: only designs without virtual interfaces.
fn make_virt_iface_triggers(ast: &Ast, netlist: NodeId) -> VirtIfaceTriggers {
    let has_virt = au::exists(ast, netlist, &mut |n| {
        ast.kind(n) == NodeKind::IfaceRefDType && ast.iface_ref_d_type_data(n).virtual_
    });
    assert!(
        !has_virt,
        "virtual interface triggers need V3SchedVirtIface (not ported)"
    );
    VirtIfaceTriggers::default()
}

/// V3SchedCovergroup.cpp `makeCovergroupRefBindings`: only designs without covergroups.
fn make_covergroup_ref_bindings(ast: &Ast, netlist: NodeId) -> CovergroupRefBindings {
    let has_cg = au::exists(ast, netlist, &mut |n| {
        matches!(ast.kind(n), NodeKind::Covergroup | NodeKind::Coverpoint)
    });
    assert!(
        !has_cg,
        "covergroup reference bindings need V3SchedCovergroup (not ported)"
    );
    CovergroupRefBindings::default()
}

/// V3SchedTiming.cpp `prepareTiming`: only designs without timing constructs.
fn prepare_timing(ast: &Ast, netlist: NodeId) -> TimingKit {
    let uses_timing = au::exists(ast, netlist, &mut |n| {
        ast.kind(n) == NodeKind::CAwait
            || (ast.kind(n).is_node_procedure() && proc_suspendable(ast, n))
    });
    assert!(
        !uses_timing,
        "timing scheduling needs V3SchedTiming (not ported)"
    );
    TimingKit::default()
}

// ---------------------------------------------------------------------------------------
// Top level entry-point to scheduling

/// `V3Sched::schedule`, V3Sched.cpp:787.
pub fn schedule(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let stats = ctx.opts.flag("stats");
    let add_size_stat = |ast: &Ast, ctx: &mut Ctx, name: &str, lbs: &LogicByScope| {
        let mut size = 0usize;
        lbs.foreach_logic(ast, &mut |n| size += au::node_count(ast, n));
        ctx.diag
            .stats
            .add_stage("*", &format!("Scheduling, {name}"), size as f64, 0);
    };
    let mut split = SplitState::default();

    // Step 2: Prepare external domains for timing and virtual interfaces
    let virt_iface_triggers = make_virt_iface_triggers(ast, netlist);
    let cg_ref_bindings = make_covergroup_ref_bindings(ast, netlist);
    let mut timing_kit = prepare_timing(ast, netlist);

    // Step 3: Gather and classify all logic in the design
    let mut logic_classes = gather_logic_classes(ast, netlist);

    if stats {
        add_size_stat(ast, ctx, "size of class: static", &logic_classes.static_);
        add_size_stat(ast, ctx, "size of class: initial", &logic_classes.initial);
        add_size_stat(ast, ctx, "size of class: final", &logic_classes.final_);
    }

    // Step 4: Schedule static, initial and final logic classes in source order
    let staticp = create_static(ast, netlist, ctx, &mut split, &logic_classes);
    create_initial(ast, netlist, ctx, &mut split, &logic_classes);
    create_final(ast, netlist, ctx, &mut split, &logic_classes);

    // Step 5: Break combinational cycles by introducing hybrid logic
    // Note: breakCycles also removes corresponding logic from logicClasses.comb;
    logic_classes.hybrid = break_cycles(ast, netlist, ctx, &mut logic_classes.comb);
    if stats {
        add_size_stat(ast, ctx, "size of class: clocked", &logic_classes.clocked);
        add_size_stat(
            ast,
            ctx,
            "size of class: combinational",
            &logic_classes.comb,
        );
        add_size_stat(ast, ctx, "size of class: hybrid", &logic_classes.hybrid);
    }

    // We pass around a single SenExprBuilder instance, as we only need one set of 'prev'
    // variables for edge/change detection in sensitivity expressions.
    let scope_topp = nl::top_scope_scopep(ast, netlist);
    let mut sen_expr_builder = SenExprBuilder::new(scope_topp);

    // Step 6: Create 'settle' region that restores the combinational invariant
    create_settle(
        ast,
        netlist,
        ctx,
        &mut split,
        staticp,
        &mut sen_expr_builder,
        &logic_classes,
        &cg_ref_bindings,
    );

    // Step 7: Partition the clocked and combinational (including hybrid) logic into
    // pre/act/nba. All clocks (signals referenced in an AstSenTree) generated via a blocking
    // assignment (including combinationally generated signals) are computed within the act
    // region.
    let mut logic_regions: LogicRegions = partition(
        ast,
        netlist,
        ctx,
        &mut logic_classes.clocked,
        &mut logic_classes.comb,
        &mut logic_classes.hybrid,
    );
    logic_regions.obs = std::mem::take(&mut logic_classes.observed);
    logic_regions.react = std::mem::take(&mut logic_classes.reactive);
    if stats {
        add_size_stat(ast, ctx, "size of region: Active Pre", &logic_regions.pre);
        add_size_stat(ast, ctx, "size of region: Active", &logic_regions.act);
        add_size_stat(ast, ctx, "size of region: NBA", &logic_regions.nba);
        add_size_stat(ast, ctx, "size of region: Observed", &logic_regions.obs);
        add_size_stat(ast, ctx, "size of region: Reactive", &logic_regions.react);
    }

    // Step 8: Replicate combinational logic
    let mut logic_replicas: LogicReplicas = replicate_logic(ast, netlist, ctx, &mut logic_regions);
    if stats {
        add_size_stat(
            ast,
            ctx,
            "size of replicated logic: Input",
            &logic_replicas.ico,
        );
        add_size_stat(
            ast,
            ctx,
            "size of replicated logic: Active",
            &logic_replicas.act,
        );
        add_size_stat(
            ast,
            ctx,
            "size of replicated logic: NBA",
            &logic_replicas.nba,
        );
        add_size_stat(
            ast,
            ctx,
            "size of replicated logic: Observed",
            &logic_replicas.obs,
        );
        add_size_stat(
            ast,
            ctx,
            "size of replicated logic: Reactive",
            &logic_replicas.react,
        );
    }

    // Step 9: Create the input combinational logic
    create_ico_region(
        ast,
        netlist,
        ctx,
        &mut split,
        staticp,
        &mut sen_expr_builder,
        &mut logic_replicas.ico,
        &cg_ref_bindings,
    );

    // Step 10: Create the triggers
    let dpi_export_trigger_vscp = ast.netlist_data(netlist).dpi_export_triggerp;
    ast.netlist_data_mut(netlist).dpi_export_triggerp = None; // Finished with this here

    // We may have an extra trigger for variable updated in DPI exports
    let mut extra_triggers = ExtraTriggers::new();
    let dpi_export_trigger_index = if dpi_export_trigger_vscp.is_some() {
        extra_triggers.allocate("DPI export trigger")
    } else {
        u32::MAX
    };
    assert!(virt_iface_triggers.triggers.is_empty());

    let pre_treeps = get_sen_trees_used_by(ast, &[&logic_regions.pre]);
    let sen_treeps = get_sen_trees_used_by(
        ast,
        &[
            &logic_regions.act,
            &logic_regions.nba,
            &logic_regions.obs,
            &logic_regions.react,
            &timing_kit.lbs,
        ],
    );
    let mut trig_kit = TriggerKit::create(
        ast,
        netlist,
        ctx,
        &mut split,
        staticp,
        &mut sen_expr_builder,
        &pre_treeps,
        &sen_treeps,
        "act",
        &extra_triggers,
        false,
        false, // v3Global.usesTiming()
    );

    // Add post updates from the timing kit
    assert!(timing_kit.post_updates.is_none());

    if let Some(v) = dpi_export_trigger_vscp {
        trig_kit.add_extra_trigger_assignment(ast, netlist, v, dpi_export_trigger_index);
    }

    // Step 11: Create the 'act' region evaluation function

    // Add the trigger indices of the input logic
    add_trigger_indices(ast, &mut logic_regions.pre, &trig_kit, true);
    add_trigger_indices(ast, &mut logic_regions.act, &trig_kit, false);
    add_trigger_indices(ast, &mut logic_replicas.act, &trig_kit, false);
    add_trigger_indices(ast, &mut timing_kit.lbs, &trig_kit, false);

    // External triggers of variables. Trigger indices are the same in all regions, so share.
    let dpi_trigger = if dpi_export_trigger_vscp.is_some() {
        Some(trig_kit.extra_trigger_index(dpi_export_trigger_index))
    } else {
        None
    };
    let external_triggers = move |ast: &Ast, vscp: NodeId, triggers: &mut BTreeSet<u32>| {
        let varp = ast.var_scope_data(vscp).varp.expect("varp");
        if ast.var_data(varp).is_written_by_dpi {
            triggers.insert(dpi_trigger.expect("DPI export trigger"));
        }
        if ast.var_data(varp).sens_ifacep.is_some() {
            add_triggered_iface(triggers);
        }
    };
    let external_triggers: &ExternalTriggersProvider<'_> = &external_triggers;

    let trig_vscp = trig_kit.vscp();
    let act_funcp = v3_order::order(
        ast,
        netlist,
        ctx,
        &mut [
            &mut logic_regions.pre,
            &mut logic_regions.act,
            &mut logic_replicas.act,
        ],
        &trig_kit,
        trig_vscp,
        &cg_ref_bindings,
        "act",
        false,
        false,
        external_triggers,
    );
    util::split_check(ast, netlist, ctx, &mut split, Some(act_funcp));

    let act_kit = EvalKit {
        vscp: trig_vscp,
        funcp: Some(act_funcp),
    };

    // Orders a region's logic and creates the region eval function
    let order = |ast: &mut Ast,
                 ctx: &mut Ctx,
                 trig_kit: &mut TriggerKit,
                 name: &str,
                 logic: &mut [&mut LogicByScope]|
     -> EvalKit {
        let trig_vscp = trig_kit.new_trig_vec(ast, netlist, name);
        // Add the trigger indices of the input logic
        for lbs in logic.iter_mut() {
            add_trigger_indices(ast, lbs, trig_kit, false);
        }
        let funcp = v3_order::order(
            ast,
            netlist,
            ctx,
            logic,
            trig_kit,
            trig_vscp,
            &cg_ref_bindings,
            name,
            // name == "nba" && v3Global.opt.mtasks(): multithreading is not ported
            false,
            false,
            external_triggers,
        );
        EvalKit {
            vscp: trig_vscp,
            funcp: Some(funcp),
        }
    };

    // Step 12: Create the 'nba' region evaluation function
    let nba_kit = order(
        ast,
        ctx,
        &mut trig_kit,
        "nba",
        &mut [&mut logic_regions.nba, &mut logic_replicas.nba],
    );
    util::split_check(ast, netlist, ctx, &mut split, nba_kit.funcp);

    // Step 13: Create the 'obs' region evaluation function
    let obs_kit = if logic_regions.obs.is_empty() {
        // if region is empty, replica is supposed to be empty as well
        EvalKit::default()
    } else {
        order(
            ast,
            ctx,
            &mut trig_kit,
            "obs",
            &mut [&mut logic_regions.obs, &mut logic_replicas.obs],
        )
    };

    // Step 14: Create the 'react' region evaluation function
    let react_kit = if logic_regions.react.is_empty() {
        EvalKit::default()
    } else {
        order(
            ast,
            ctx,
            &mut trig_kit,
            "react",
            &mut [&mut logic_regions.react, &mut logic_replicas.react],
        )
    };

    // Step 15: Create the 'postponed' region evaluation function
    create_postponed(ast, netlist, ctx, &mut split, &logic_classes);

    // Step 16: Populate the eval entry point function of each region of a time step
    create_eval(
        ast,
        netlist,
        ctx,
        &mut trig_kit,
        act_kit,
        nba_kit,
        obs_kit,
        react_kit,
        &mut timing_kit,
    );

    // Step 17: Add neccessary evaluation before awaits. Without timing there are no
    // AstCAwait nodes whose sentree pointers need clearing (prepareTiming rejected them).

    // Step 18: Clean up
    nl::clear_stl_first_iterationp(ast, netlist);

    if stats {
        ctx.diag.stats.add(
            "Scheduling, covergroup ref sample calls, per instance",
            cg_ref_bindings.num_exact_calls as f64,
        );
        ctx.diag.stats.add(
            "Scheduling, covergroup ref sample calls, per type",
            cg_ref_bindings.num_union_calls as f64,
        );
    }

    // Haven't split static initializer yet
    util::split_check(ast, netlist, ctx, &mut split, Some(staticp));

    // Record eval stats
    nl::add_eval_stats(ast, netlist, ctx, "sched");
}
