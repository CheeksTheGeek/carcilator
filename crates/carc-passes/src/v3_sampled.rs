// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Sampled.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Capture the value of every variable read inside `$sampled(...)` into a `__Vsampled_*`
//! temporary that is assigned at the start of each evaluation (in the `_eval_sample`
//! function), whole-signal force reads are captured by value as `__VsampledForce_*`, and
//! the `AstSampled` wrappers are removed.
//!
//! Not ported: `V3Sched::util::splitCheck` (V3SchedUtil.cpp:174) only for functions at or
//! above `--output-split-cfuncs` nodes; the guard is ported and larger functions panic
//! instead of being split.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, NodeId, VAccess, VCMethod, VEval, VVarType, Visitor};

use crate::Ctx;
use crate::v3_shared_tmps::SharedTmps;

// Clock state, as a visitor of each AstNode (V3Sampled.cpp:30)
struct SampledVisitor {
    // NODE STATE
    //  AstVarScope::user1()  -> AstVarScope*. The VarScope that stores sampled value
    //  AstVarRef::user1()    -> bool. Whether already converted
    vscp_sampled: HashMap<NodeId, NodeId>,
    ref_converted: HashSet<NodeId>,

    // STATE - across all visitors
    sample_funcp: NodeId, // The 'sample' eval function assigning the sampled values
    sampled_tmps: SharedTmps, // Sampled variables
    force_tmps: SharedTmps, // Sampled force values
    // Keys remain in the tree as the sampled variables' value expressions.
    force_samples: Vec<(NodeId, NodeId)>,

    // STATE - for current visit position (use VL_RESTORER)
    scopep: Option<NodeId>, // Current scope
    in_sampled: bool,       // True inside a sampled expression
}

enum Which {
    Sampled,
    Force,
}

impl SampledVisitor {
    // Create a variable in the current scope, assigned 'valuep' at the start of each evaluation
    fn create_sampled_var(
        &mut self,
        ast: &mut Ast,
        which: Which,
        valuep: NodeId,
        name: &str,
    ) -> NodeId {
        let flp = ast.fileline(valuep);
        let dtypep = ast.dtype(valuep).expect("Sampled value without dtype");
        let scopep = self.scopep.expect("Sampled outside a scope");
        let tmps = match which {
            Which::Sampled => &mut self.sampled_tmps,
            Which::Force => &mut self.force_tmps,
        };
        let vscp = tmps.make(ast, flp, scopep, dtypep, name);
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        ast.var_data_mut(varp).sampled = true;
        let lhsp = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
        let asgn = ast.new_node_assign(carc_ast::NodeKind::Assign, flp, lhsp, valuep);
        ast.add_op3p(self.sample_funcp, asgn); // addStmtsp
        vscp
    }
}

impl Visitor for SampledVisitor {
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }
    fn visit_sampled(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.in_sampled;
        self.in_sampled = true;
        ast.iterate_children(self, nodep);
        self.in_sampled = saved;
        let exprp = ast.op1p(nodep).expect("Sampled without expr");
        let exprp = ast.unlink_fr_back_nolink(exprp);
        ast.replace_with(nodep, exprp);
        ast.push_deletep(nodep);
    }
    fn visit_c_method_hard(&mut self, ast: &mut Ast, nodep: NodeId) {
        let is_force_read =
            ast.c_method_hard_data(nodep).method == VCMethod::from_ascii("read").unwrap();
        if !self.in_sampled || !is_force_read {
            ast.iterate_children(self, nodep);
            return;
        }
        // Force vectors hold pointers to live RHS shadows. Copying the vector and base
        // separately would let later writes change the sampled value (IEEE 1800-2023 16.5.1).
        // Whole-signal reads have no user expressions to evaluate at the point of use.
        let existing = self
            .force_samples
            .iter()
            .find(|(k, _)| ast.same_tree(*k, nodep))
            .map(|(_, v)| *v);
        let flp = ast.fileline(nodep);
        let (p, relinker) = ast.unlink_fr_back(nodep);
        debug_assert_eq!(p, nodep);
        let vscp = match existing {
            None => {
                let v = self.create_sampled_var(ast, Which::Force, nodep, "");
                self.force_samples.push((nodep, v));
                v
            }
            Some(v) => {
                ast.push_deletep(nodep);
                v
            }
        };
        let refp = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
        self.ref_converted.insert(refp);
        relinker.relink(ast, refp);
    }
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if self.in_sampled && self.ref_converted.insert(nodep) {
            assert!(
                ast.var_ref_data(nodep).access.is_read_only(),
                "Should have failed in V3Access"
            );
            let vscp = ast
                .var_ref_data(nodep)
                .var_scopep
                .expect("VarRef without VarScope");
            if !self.vscp_sampled.contains_key(&vscp) {
                let fl = ast.fileline(vscp);
                let valuep = ast.new_var_ref_vscp(fl, vscp, VAccess::READ);
                let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
                let name = ast.var_data(varp).name.clone();
                let s = self.create_sampled_var(ast, Which::Sampled, valuep, &name);
                self.vscp_sampled.insert(vscp, s);
            }
            let sampledp = self.vscp_sampled[&vscp];
            let fl = ast.fileline(nodep);
            let newp = ast.new_var_ref_vscp(fl, sampledp, VAccess::READ);
            self.ref_converted.insert(newp); // Don't sample this one
            ast.replace_with(nodep, newp);
            ast.push_deletep(nodep);
        }
    }
}

// Counts the nodes of a tree (`AstNode::nodeCount`).
struct NodeCounter(i64);
impl Visitor for NodeCounter {
    fn visit_node(&mut self, ast: &mut Ast, id: NodeId) {
        self.0 += 1;
        ast.iterate_children(self, id);
    }
}

/// `V3Sched::util::splitCheck` (V3SchedUtil.cpp:174), guard only.
fn split_check(ast: &mut Ast, ofuncp: NodeId, ctx: &Ctx) {
    assert!(
        ast.op2p(ofuncp).is_none(),
        "Can't split function with local variables"
    );
    let mut limit = ctx.opts.int("output-split-cfuncs");
    if limit < 0 {
        // Options::finalize resolves the unset (-1) value to --output-split
        limit = ctx.opts.int("output-split");
    }
    if limit == 0 || ast.op3p(ofuncp).is_none() {
        return;
    }
    let mut c = NodeCounter(0);
    ast.iterate_children(&mut c, ofuncp);
    c.0 += 1;
    assert!(
        c.0 < limit,
        "splitting functions of {} nodes (--output-split-cfuncs {limit}) is not ported",
        c.0
    );
}

/// `V3Sampled::sampledAll`
pub fn sampled_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let cost = ctx.opts.int("instr-count-dpi") as i32;
    let sample_funcp = ast.netlist_eval_funcp(netlist, VEval::SAMPLE, cost);
    let mut v = SampledVisitor {
        vscp_sampled: HashMap::new(),
        ref_converted: HashSet::new(),
        sample_funcp,
        sampled_tmps: SharedTmps::new("__Vsampled", VVarType::MODULETEMP),
        force_tmps: SharedTmps::new("__VsampledForce", VVarType::MODULETEMP),
        force_samples: Vec::new(),
        scopep: None,
        in_sampled: false,
    };
    ast.accept(&mut v, netlist);
    split_check(ast, sample_funcp, ctx);
    ast.do_deletes(); // SampledVisitor destructor runs before the dump
}
