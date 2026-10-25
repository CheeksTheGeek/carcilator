// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstNetlist` / `AstTopScope` / `VEval` members the scheduler uses (Verilator 5.053 rev
//! 1838b6ed0): `VEval` (V3AstAttr.h:1700-1800), `AstTopScope::createTemp`
//! (V3AstNodes.cpp:4007), `AstNetlist::evalFuncp` / `dumpTriggersFuncp` /
//! `stlFirstIterationp` / `addEvalStats` (V3AstNodes.cpp:2269-2380).

use carc_ast::{Ast, NodeId, VBoolOrUnknown, VSigning, VVarType};
use carc_passes::Ctx;

use crate::astutil::{self as au};

/// V3AstAttr.h:1716 `VEval`: the model's evaluation entry points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VEval(pub usize);

impl VEval {
    pub const STATIC: VEval = VEval(0);
    pub const INITIAL: VEval = VEval(1);
    pub const STL: VEval = VEval(2);
    pub const SAMPLE: VEval = VEval(3);
    pub const ICO: VEval = VEval(4);
    pub const ACT: VEval = VEval(5);
    pub const INACT: VEval = VEval(6);
    pub const NBA: VEval = VEval(7);
    pub const OBS: VEval = VEval(8);
    pub const REACT: VEval = VEval(9);
    pub const POSTPONED: VEval = VEval(10);
    pub const FINAL: VEval = VEval(11);
    pub const ENUM_END: usize = 12;

    // V3AstAttr.h:1700 FOR_EACH_EVAL: id, iterated, hasTrigs, firstIt, slow
    const TABLE: [(&'static str, bool, bool, bool, bool); 12] = [
        ("STATIC", false, false, false, true),
        ("INITIAL", false, false, false, true),
        ("STL", true, true, true, true),
        ("SAMPLE", false, false, false, false),
        ("ICO", true, true, true, false),
        ("ACT", true, true, false, false),
        ("INACT", true, false, false, false),
        ("NBA", true, true, false, false),
        ("OBS", true, true, false, false),
        ("REACT", true, true, false, false),
        ("POSTPONED", false, false, false, false),
        ("FINAL", false, false, false, true),
    ];

    pub fn ascii(self) -> &'static str {
        Self::TABLE[self.0].0
    }
    pub fn is_iterated(self) -> bool {
        Self::TABLE[self.0].1
    }
    pub fn has_triggers(self) -> bool {
        Self::TABLE[self.0].2
    }
    pub fn first_iteration(self) -> bool {
        Self::TABLE[self.0].3
    }
    pub fn slow(self) -> bool {
        Self::TABLE[self.0].4
    }
    /// Short name.
    pub fn tag(self) -> String {
        self.ascii().to_lowercase()
    }
    /// Name of the generated entry point function.
    pub fn func_name(self) -> String {
        format!("_eval_{}", self.tag())
    }
    /// Name of the function dumping the triggers of this region.
    pub fn dump_triggers_func_name(self) -> String {
        format!("_eval_dump_triggers__{}", self.tag())
    }
}

/// `netlistp->topScopep()`.
pub fn top_scope(ast: &Ast, netlist: NodeId) -> NodeId {
    ast.netlist_data(netlist).top_scopep.expect("topScopep")
}

/// `AstTopScope::scopep()`.
pub fn top_scope_scopep(ast: &Ast, netlist: NodeId) -> NodeId {
    ast.op(top_scope(ast, netlist), 2).expect("TopScope scopep")
}

/// V3AstNodes.cpp:4007 `AstTopScope::createTemp(name, dtypep)`.
pub fn create_temp(ast: &mut Ast, netlist: NodeId, name: &str, dtypep: NodeId) -> NodeId {
    assert!(
        name.starts_with("__V"),
        "Temporary name must start with '__V': {name}"
    );
    let scopep = top_scope_scopep(ast, netlist);
    let flp = ast.fileline(scopep);
    let varp = au::new_var(ast, flp, VVarType::MODULETEMP, name, dtypep);
    let modp = ast.scope_data(scopep).modp.expect("scope modp");
    ast.add_op(modp, 1, varp);
    let vscp = au::new_var_scope(ast, flp, scopep, varp);
    au::scope_add_varsp(ast, scopep, vscp);
    vscp
}

/// V3AstNodes.cpp:4004 `AstTopScope::createTemp(name, width)`.
pub fn create_temp_width(ast: &mut Ast, netlist: NodeId, name: &str, width: i32) -> NodeId {
    let fl = ast.fileline(netlist);
    let mut tt = au::type_table(ast, netlist);
    let d = tt.find_bit(ast, fl, width, width, VSigning::UNSIGNED);
    create_temp(ast, netlist, name, d)
}

/// V3AstNodes.cpp:2371 `AstNetlist::evalFuncp`: the first call creates every entry point.
pub fn eval_funcp(ast: &mut Ast, netlist: NodeId, ctx: &Ctx, eval: VEval) -> NodeId {
    if ast.netlist_data(netlist).eval_funcps.len() < VEval::ENUM_END {
        ast.netlist_data_mut(netlist)
            .eval_funcps
            .resize(VEval::ENUM_END, None);
        ast.netlist_data_mut(netlist)
            .dump_triggers_funcps
            .resize(VEval::ENUM_END, None);
    }
    if let Some(f) = ast.netlist_data(netlist).eval_funcps[eval.0] {
        return f;
    }
    let new_eval_func = |ast: &mut Ast, name: &str, slow: bool| -> NodeId {
        let scope_topp = top_scope_scopep(ast, netlist);
        let fl = ast.fileline(netlist);
        let funcp = au::new_cfunc(ast, &ctx.opts, fl, name, scope_topp, "");
        let d = ast.c_func_data_mut(funcp);
        d.dont_combine = true;
        d.is_static = false;
        d.is_loose = true;
        d.slow = slow;
        d.is_const = VBoolOrUnknown::FALSE;
        d.decl_private = true;
        d.entry_point = true;
        d.keep_if_empty = true;
        au::scope_add_blocksp(ast, scope_topp, funcp);
        funcp
    };
    // Create all entry points at once, in order, as the runtime calls every one
    for i in 0..VEval::ENUM_END {
        let ieval = VEval(i);
        let funcp = new_eval_func(ast, &ieval.func_name(), ieval.slow());
        ast.netlist_data_mut(netlist).eval_funcps[i] = Some(funcp);
        if ieval.is_iterated() {
            ast.c_func_data_mut(funcp).rtn_type = "bool".to_string();
        }
        if ieval.has_triggers() {
            let dp = new_eval_func(ast, &ieval.dump_triggers_func_name(), true);
            ast.netlist_data_mut(netlist).dump_triggers_funcps[i] = Some(dp);
        }
    }
    ast.netlist_data(netlist).eval_funcps[eval.0].expect("evalFuncp")
}

/// V3AstNodes.cpp:2363 `AstNetlist::dumpTriggersFuncp`.
pub fn dump_triggers_funcp(ast: &mut Ast, netlist: NodeId, ctx: &Ctx, eval: VEval) -> NodeId {
    assert!(
        eval.has_triggers(),
        "Region has no triggers to dump: {}",
        eval.ascii()
    );
    eval_funcp(ast, netlist, ctx, eval);
    ast.netlist_data(netlist).dump_triggers_funcps[eval.0].expect("dumpTriggersFuncp")
}

/// V3AstNodes.cpp:2377 `AstNetlist::stlFirstIterationp`.
pub fn stl_first_iterationp(ast: &mut Ast, netlist: NodeId) -> NodeId {
    if ast.netlist_data(netlist).stl_first_iterationp.is_none() {
        let v = create_temp_width(ast, netlist, "__VstlFirstIteration", 1);
        ast.netlist_data_mut(netlist).stl_first_iterationp = Some(v);
    }
    ast.netlist_data(netlist).stl_first_iterationp.unwrap()
}

/// V3AstNodeOther.h:1687 `AstNetlist::clearStlFirstIterationp`.
pub fn clear_stl_first_iterationp(ast: &mut Ast, netlist: NodeId) {
    ast.netlist_data_mut(netlist).stl_first_iterationp = None;
}

/// V3AstNodes.cpp:2269 `AstNetlist::addEvalStats`. The `instr` statistic needs
/// V3InstrCount, which is not ported; only the node-count statistic is recorded.
pub fn add_eval_stats(ast: &Ast, netlist: NodeId, ctx: &mut Ctx, phase: &str) {
    if !ctx.opts.flag("stats") {
        return;
    }
    for i in 0..VEval::ENUM_END {
        let Some(Some(funcp)) = ast.netlist_data(netlist).eval_funcps.get(i).copied() else {
            continue;
        };
        let eval = VEval(i);
        let nodes = au::node_count(ast, funcp);
        ctx.diag.stats.add_stage(
            "*",
            &format!("Size of eval, nodes - '{}', {}", eval.tag(), phase),
            nodes as f64,
            0,
        );
    }
}
