// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SchedUtil.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Helpers for building scheduler functions: `makeSubFunction`, `newArgument`, `setVar`,
//! `incrementVar`, `callVoidFunc` and the `--output-split-cfuncs` splitter.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VDirection, VVarType};
use carc_passes::Ctx;

use crate::astutil::{self as au};

/// V3SchedUtil.cpp:35 `makeSubFunction`.
pub fn make_sub_function(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    name: &str,
    slow: bool,
) -> NodeId {
    let top_scope = ast.netlist_data(netlist).top_scopep.expect("topScopep");
    let scope_top = ast.op(top_scope, 2).expect("TopScope scopep");
    let fl = ast.fileline(netlist);
    let funcp = au::new_cfunc(ast, &ctx.opts, fl, name, scope_top, "");
    let d = ast.c_func_data_mut(funcp);
    d.dont_combine = true;
    d.is_static = false;
    d.is_loose = true;
    d.slow = slow;
    d.is_const = carc_ast::VBoolOrUnknown::FALSE;
    d.decl_private = true;
    au::scope_add_blocksp(ast, scope_top, funcp);
    funcp
}

/// V3SchedUtil.cpp:47 `newArgument`.
pub fn new_argument(
    ast: &mut Ast,
    funcp: NodeId,
    dtypep: NodeId,
    name: &str,
    direction: VDirection,
) -> NodeId {
    let flp = ast.fileline(funcp);
    let scopep = ast.c_func_data(funcp).scopep.expect("scopep");
    let varp = au::new_var(ast, flp, VVarType::BLOCKTEMP, name, dtypep);
    ast.var_data_mut(varp).func_local = true;
    ast.var_data_mut(varp).direction = direction;
    au::cfunc_add_argsp(ast, funcp, varp);
    let vscp = au::new_var_scope(ast, flp, scopep, varp);
    au::scope_add_varsp(ast, scopep, vscp);
    vscp
}

/// V3SchedUtil.cpp:60 `setVar`.
pub fn set_var(ast: &mut Ast, netlist: NodeId, vscp: NodeId, val: u32) -> NodeId {
    let flp = ast.fileline(vscp);
    let refp = au::new_var_ref(ast, flp, vscp, VAccess::WRITE);
    let dt = ast.dtype(vscp).expect("dtype");
    let valp = au::new_const_dtyped(ast, netlist, flp, dt, val);
    au::new_assign(ast, flp, refp, valp)
}

/// V3SchedUtil.cpp:69 `incrementVar`.
pub fn increment_var(ast: &mut Ast, netlist: NodeId, vscp: NodeId) -> NodeId {
    let flp = ast.fileline(vscp);
    let wrefp = au::new_var_ref(ast, flp, vscp, VAccess::WRITE);
    let rrefp = au::new_var_ref(ast, flp, vscp, VAccess::READ);
    let dt = ast.dtype(vscp).expect("dtype");
    let onep = au::new_const_dtyped(ast, netlist, flp, dt, 1);
    let addp = au::new_add(ast, flp, rrefp, onep);
    au::new_assign(ast, flp, wrefp, addp)
}

/// V3SchedUtil.cpp:79 `callVoidFunc`.
pub fn call_void_func(ast: &mut Ast, netlist: NodeId, funcp: Option<NodeId>) -> Option<NodeId> {
    let funcp = funcp?;
    let fl = ast.fileline(funcp);
    let callp = au::new_ccall(ast, fl, funcp);
    au::dtype_set_void(ast, netlist, callp);
    Some(au::make_stmt(ast, callp))
}

/// State shared by [`split_check`] calls: V3SchedUtil.cpp:86 `static s_funcNums`.
#[derive(Default)]
pub struct SplitState {
    func_nums: HashMap<NodeId, u32>,
}

fn list_from(ast: &Ast, first: Option<NodeId>) -> Vec<NodeId> {
    let mut v = Vec::new();
    let mut cur = first;
    while let Some(n) = cur {
        v.push(n);
        cur = ast.next(n);
    }
    v
}

/// V3SchedUtil.cpp:85 `splitCheckCreateNewSubFunc`.
fn split_check_create_new_sub_func(
    ast: &mut Ast,
    ctx: &Ctx,
    st: &mut SplitState,
    arg_clone_vscps: &mut HashMap<NodeId, NodeId>,
    ofuncp: NodeId,
) -> NodeId {
    let num = st.func_nums.entry(ofuncp).or_insert(0);
    let func_num = *num;
    *num += 1;
    let name = format!("{}__{}", ast.c_func_data(ofuncp).name, func_num);
    let scopep = ast.c_func_data(ofuncp).scopep.expect("scopep");
    let fl = ast.fileline(ofuncp);
    let sub = au::new_cfunc(ast, &ctx.opts, fl, &name, scopep, "");
    au::scope_add_blocksp(ast, scopep, sub);
    let (is_static, slow, decl_private, need_process) = {
        let d = ast.c_func_data(ofuncp);
        (d.is_static, d.slow, d.decl_private, d.need_process)
    };
    let d = ast.c_func_data_mut(sub);
    d.dont_combine = true;
    d.is_static = is_static;
    d.is_loose = true;
    d.slow = slow;
    d.decl_private = decl_private;
    if need_process {
        d.need_process = true;
    }
    for argp in list_from(ast, ast.op(ofuncp, 1)) {
        let clonep = ast.clone_tree(argp, false);
        au::cfunc_add_argsp(ast, sub, clonep);
        let cfl = ast.fileline(clonep);
        let vscp = au::new_var_scope(ast, cfl, scopep, clonep);
        au::scope_add_varsp(ast, scopep, vscp);
        // argp->user3p(vscp): map from the original argument
        arg_clone_vscps.insert(argp, vscp);
    }
    sub
}

/// V3SchedUtil.cpp:109 `splitCheckFinishSubFunc`.
fn split_check_finish_sub_func(
    ast: &mut Ast,
    netlist: NodeId,
    ofuncp: NodeId,
    sub_funcp: NodeId,
    arg_vscps: &HashMap<NodeId, NodeId>,
    user3: &HashMap<NodeId, NodeId>,
) {
    let flp = ast.fileline(sub_funcp);
    let callp = au::new_ccall(ast, flp, sub_funcp);
    au::dtype_set_void(ast, netlist, callp);
    // Pass arguments through to subfunction
    for argp in list_from(ast, ast.op(ofuncp, 1)) {
        assert!(
            ast.var_data(argp).direction == VDirection::CONSTREF,
            "Unexpected direction"
        );
        let r = au::new_var_ref(ast, flp, arg_vscps[&argp], VAccess::READ);
        au::add_arg(ast, callp, r);
    }

    let mut contains_await = false;
    let mut refs = Vec::new();
    au::foreach(ast, sub_funcp, &mut |n| {
        // Record if it has a CAwait
        if ast.kind(n) == NodeKind::CAwait {
            contains_await = true;
        }
        if ast.kind(n) == NodeKind::VarRef {
            refs.push(n);
        }
    });
    // Redirect references to arguments to the clone in the sub-function
    for refp in refs {
        let varp = ast.var_ref_data(refp).varp.expect("varp");
        if let Some(&vscp) = user3.get(&varp) {
            let nv = ast.var_scope_data(vscp).varp;
            ast.var_ref_data_mut(refp).varp = nv;
            ast.var_ref_data_mut(refp).var_scopep = Some(vscp);
        }
    }

    if ast.c_func_data(ofuncp).rtn_type == "VlCoroutine" && contains_await {
        // Wrap call with co_await
        ast.c_func_data_mut(sub_funcp).rtn_type = "VlCoroutine".to_string();
        let aw = ast.new_node(NodeKind::CAwait, flp);
        ast.set_op(aw, 1, callp);
        au::cfunc_add_stmtsp(ast, ofuncp, aw);
    } else {
        let s = au::make_stmt(ast, callp);
        au::cfunc_add_stmtsp(ast, ofuncp, s);
    }
}

/// V3SchedUtil.cpp:149 `splitCheckBreakable`.
fn split_check_breakable(ast: &Ast, ofuncp: NodeId) -> Vec<bool> {
    // Gather the top level statements, and where each locally declared variable is declared
    let stmtps = list_from(ast, ast.op(ofuncp, 3));
    let mut decl_idx: HashMap<NodeId, usize> = HashMap::new();
    for (i, &n) in stmtps.iter().enumerate() {
        if ast.kind(n) == NodeKind::Var {
            decl_idx.entry(n).or_insert(i);
        }
    }
    // Find the last statement referencing each locally declared variable
    let mut last_use: Vec<usize> = (0..stmtps.len()).collect();
    for (i, &s) in stmtps.iter().enumerate() {
        au::foreach(ast, s, &mut |n| {
            if ast.kind(n).is_node_var_ref() {
                if let Some(v) = au::node_var_ref_varp(ast, n) {
                    if let Some(&d) = decl_idx.get(&v) {
                        last_use[d] = last_use[d].max(i);
                    }
                }
            }
        });
    }
    // A break before statement 'i' is allowed only if no local declared before 'i' is live
    let mut breakable = vec![true; stmtps.len()];
    let mut live_end = 0usize;
    for i in 0..stmtps.len() {
        breakable[i] = live_end < i;
        if ast.kind(stmtps[i]) == NodeKind::Var {
            live_end = live_end.max(last_use[i]);
        }
    }
    breakable
}

/// V3SchedUtil.cpp:186 `splitCheck`: split a large function per `--output-split-cfuncs`.
pub fn split_check(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    st: &mut SplitState,
    ofuncp: Option<NodeId>,
) {
    let Some(ofuncp) = ofuncp else { return };
    assert!(
        ast.op(ofuncp, 2).is_none(),
        "Can't split function with local variables"
    );
    let limit = ctx.opts.int("output-split-cfuncs");
    if limit <= 0 || ast.op(ofuncp, 3).is_none() {
        return;
    }
    let limit = limit as usize;
    if au::node_count(ast, ofuncp) < limit {
        return;
    }

    // Statement boundaries that would separate a local declaration from a reference to it
    let breakable = split_check_breakable(ast, ofuncp);

    // Need to find the AstVarScopes for the function arguments. They should be in the same Scope.
    let scopep = ast.c_func_data(ofuncp).scopep.expect("scopep");
    let mut arg_vscps: HashMap<NodeId, NodeId> = HashMap::new();
    for argp in list_from(ast, ast.op(ofuncp, 1)) {
        assert!(
            arg_vscps.len() < 2,
            "There should be at most 2 arguments, or O(n^2)"
        );
        let mut found = false;
        for vscp in list_from(ast, ast.op(scopep, 1)) {
            if ast.var_scope_data(vscp).varp != Some(argp) {
                continue;
            }
            arg_vscps.insert(argp, vscp);
            found = true;
            break;
        }
        assert!(found, "Can't find VarScope for function argument");
    }

    // AstVar::user3p(): AstVarScope for function argument in clone
    let mut user3: HashMap<NodeId, NodeId> = HashMap::new();

    let mut size = 0usize;
    let mut sub_funcp: Option<NodeId> = None;

    // Move statements one by one to the new sub-functions
    let first = ast.op(ofuncp, 3).expect("stmtsp");
    let mut stmtsp = Some(ast.unlink_fr_back_with_next(first));
    let mut index = 0usize;
    while let Some(itemp) = stmtsp {
        stmtsp = ast.next(itemp);
        if let Some(n) = stmtsp {
            ast.unlink_fr_back_with_next(n);
        }
        let item_size = au::node_count(ast, itemp);
        size += item_size;

        if size > limit && breakable[index] {
            if let Some(sf) = sub_funcp {
                split_check_finish_sub_func(ast, netlist, ofuncp, sf, &arg_vscps, &user3);
            }
            sub_funcp = None;
            size = item_size;
        }

        if sub_funcp.is_none() {
            sub_funcp = Some(split_check_create_new_sub_func(
                ast, ctx, st, &mut user3, ofuncp,
            ));
        }
        au::cfunc_add_stmtsp(ast, sub_funcp.unwrap(), itemp);
        index += 1;
    }
    if let Some(sf) = sub_funcp {
        split_check_finish_sub_func(ast, netlist, ofuncp, sf, &arg_vscps, &user3);
    }
}

// ---------------------------------------------------------------------------------------
// V3Sched.h `namespace util` (V3Sched.h:35-80)

/// `V3Sched::util::VarScopeSet`.
pub type VarScopeSet = std::collections::HashSet<NodeId>;

/// V3Sched.h:38 `isVlForceVec`.
fn is_vl_force_vec(ast: &Ast, vscp: NodeId) -> bool {
    let Some(dtp) = ast.dtype(vscp) else {
        return false;
    };
    let dtp = au::skip_refp(ast, dtp);
    ast.kind(dtp) == NodeKind::CDType && ast.name(dtp) == "VlForceVec"
}

/// V3Sched.h:43 `isForceReadMethod` (`VCMethod::FORCE_READ` / `FORCE_READ_INDEX`, whose
/// `ascii()` names are "read" / "readIndex").
fn is_force_read_method(method: carc_ast::VCMethod) -> bool {
    matches!(method.ascii(), "read" | "readIndex")
}

/// V3Sched.h:47 `collectForceReadEdgeIgnores`.
pub fn collect_force_read_edge_ignores(ast: &Ast, nodep: NodeId, out: &mut VarScopeSet) {
    let mut written_force_vecs = VarScopeSet::new();
    let mut written_vars = VarScopeSet::new();

    au::foreach(ast, nodep, &mut |n| {
        if ast.kind(n) != NodeKind::VarRef {
            return;
        }
        let d = ast.var_ref_data(n);
        let vscp = d.var_scopep.expect("varScopep");
        if !d.access.is_write_or_rw() {
            return;
        }
        let varp = d.varp.expect("varp");
        if !ast.var_data(varp).ignore_sched_write {
            written_vars.insert(vscp);
        }
        if !is_vl_force_vec(ast, vscp) {
            return;
        }
        written_force_vecs.insert(vscp);
        if !ast.var_data(varp).ignore_sched_write {
            out.insert(vscp);
        }
    });

    if written_force_vecs.is_empty() || written_vars.is_empty() {
        return;
    }

    au::foreach(ast, nodep, &mut |n| {
        if ast.kind(n) != NodeKind::CMethodHard {
            return;
        }
        if !is_force_read_method(ast.c_method_hard_data(n).method) {
            return;
        }
        let Some(fromp) = ast.op(n, 1) else { return };
        if ast.kind(fromp) != NodeKind::VarRef {
            return;
        }
        let from_vscp = ast.var_ref_data(fromp).var_scopep;
        if !from_vscp.is_some_and(|v| written_force_vecs.contains(&v)) {
            return;
        }
        let Some(origp) = ast.op(n, 2) else { return };
        au::foreach(ast, origp, &mut |r| {
            if ast.kind(r) != NodeKind::VarRef {
                return;
            }
            let d = ast.var_ref_data(r);
            let vscp = d.var_scopep.expect("varScopep");
            if d.access.is_read_or_rw() && written_vars.contains(&vscp) {
                out.insert(vscp);
            }
        });
    });
}
