// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Localize.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! LOCALIZE TRANSFORMATIONS:
//!   All modules:
//!     VARSCOPE(BLOCKTEMP...
//!        if only referenced in one CFUNC, make it local
//!     VARSCOPE
//!        if non-public, always written before used, make it local
//!
//! The caller gates the pass on `--fno-localize` (Verilator.cpp:518).

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, NodeId, NodeKind, VVarType, Visitor};

use crate::Ctx;

// LocalizeVisitor
struct LocalizeVisitor {
    // NODE STATE
    //  AstVarScope::user1()    ->  bool.  VarScope is not optimizable
    //  AstCFunc::user1()       ->  bool.  CFunc is not a leaf function
    //  AstVarScope::user2()    ->  bool.  VarScope was fully assigned in current function
    //  AstVarScope::user3p()   ->  Set of CFuncs referencing this VarScope. (via m_accessors)
    //  AstCFunc::user4p()      ->  Multimap of 'VarScope -> VarRefs that reference that VarScope'
    //                              in this function. (via m_references)
    vscp_not_optimizable: HashSet<NodeId>,
    cfunc_not_leaf: HashSet<NodeId>,
    vscp_assigned: HashSet<NodeId>,
    /// `m_accessors`, with first-reference order kept for determinism.
    accessors: HashMap<NodeId, Vec<NodeId>>,
    /// `m_references`
    references: HashMap<NodeId, HashMap<NodeId, Vec<NodeId>>>,

    // STATE - across all visitors
    var_scopeps: Vec<NodeId>, // List of variables to consider for localization
    stat_loc_vars: f64,       // Statistic tracking
    localize_max_size: i64,

    // STATE - for current visit position (use VL_RESTORER)
    cfuncp: Option<NodeId>, // Current active function
    node_depth: u32,        // Node depth under m_cfuncp
}

impl LocalizeVisitor {
    // METHODS
    fn is_optimizable(&self, ast: &Ast, nodep: NodeId) -> bool {
        let dtp = ast.dtype(nodep).expect("VarScope without dtype");
        // Don't want to malloc/free the backing store all the time
        if ast.kind(dtp) == NodeKind::NBACommitQueueDType {
            return false;
        }
        // Do not localize strings. They result in unnecessary initialization
        // and bloated code size due to destructor calls when unused.
        // TODO: Local variables should be pushed into the narrowest scope rather
        // than emitted at the top of the function. See discussion in #6969.
        if ast.is_string_dtype(ast.skip_refp(dtp)) {
            return false;
        }
        // Variables used in super constructor call can't be localized, because
        // in C++ there is no way to declare them before base class constructor call
        let varp = ast
            .var_scope_data(nodep)
            .varp
            .expect("VarScope without Var");
        let var_dtp = ast.dtype(varp).expect("Var without dtype");
        (!self.vscp_not_optimizable.contains(&nodep) // Not marked as not optimizable, or ...
            // .. a block temp used in a single CFunc
            || (ast.var_data(varp).var_type == VVarType::BLOCKTEMP
                && self.accessors.get(&nodep).map_or(0, Vec::len) == 1))
            // and under size limit
            && i64::from(ast.width_total_bytes(var_dtp)) <= self.localize_max_size
    }

    fn exists_non_leaf(&self, funcps: &[NodeId]) -> bool {
        funcps.iter().any(|f| self.cfunc_not_leaf.contains(f))
    }

    fn move_var_scopes(&mut self, ast: &mut Ast) {
        let var_scopeps = std::mem::take(&mut self.var_scopeps);
        for nodep in var_scopeps {
            if !self.is_optimizable(ast, nodep) {
                continue; // Not optimizable
            }

            let funcps = match self.accessors.get(&nodep) {
                Some(f) if !f.is_empty() => f.clone(),
                _ => continue, // No referencing functions at all
            };

            // If more than one referencing function, but not all are leaf
            // functions, then don't localize, as one of the referencing
            // functions might be calling another, which the current analysis
            // cannot cope with. This should be rare (introduced by V3Depth).
            if funcps.len() > 1 && self.exists_non_leaf(&funcps) {
                continue;
            }

            self.stat_loc_vars += 1.0;

            // Yank the VarScope from it's parent and schedule them for deletion. Leave the Var
            // for now, as not all VarScopes referencing this Var might be localized.
            let un = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(un); // TODO nodep used past here

            // In each referencing function, create a replacement local variable
            let old_varp = ast
                .var_scope_data(nodep)
                .varp
                .expect("VarScope without Var");
            let scopep = ast.var_scope_data(nodep).scopep;
            for funcp in funcps {
                // Create the new local variable.
                let old_name = ast.var_data(old_varp).name.clone();
                let new_name = if scopep == ast.c_func_data(funcp).scopep {
                    old_name
                } else {
                    format!(
                        "{}__DOT__{}",
                        Self::name_dotless(ast, scopep.expect("VarScope without Scope")),
                        old_name
                    )
                };
                let new_varp = ast.new_var_example(
                    ast.fileline(old_varp),
                    ast.var_data(old_varp).var_type,
                    &new_name,
                    old_varp,
                );
                {
                    let no_reset = ast.var_data(old_varp).no_reset;
                    let no_subst = ast.var_data(old_varp).no_subst;
                    let d = ast.var_data_mut(new_varp);
                    d.func_local = true;
                    d.func_local_sticky = true; // AstVar::funcLocal
                    d.no_reset = no_reset;
                    d.no_subst = no_subst;
                }
                ast.add_op2p(funcp, new_varp); // addVarsp

                // Fix up all the references within this function
                if let Some(refs) = self.references.get(&funcp).and_then(|m| m.get(&nodep)) {
                    for &refp in refs {
                        let d = ast.var_ref_data_mut(refp);
                        d.var_scopep = None;
                        d.varp = Some(new_varp);
                    }
                }
            }
        }
    }

    /// `AstScope::nameDotless`
    fn name_dotless(ast: &Ast, scopep: NodeId) -> String {
        ast.scope_data(scopep)
            .name
            .replace("__PVT__", "")
            .replace('.', "__")
    }
}

impl Visitor for LocalizeVisitor {
    // VISITORS
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.move_var_scopes(ast);
    }

    fn visit_c_await(&mut self, ast: &mut Ast, nodep: NodeId) {
        let f = self.cfuncp.expect("CAwait not under function");
        self.cfunc_not_leaf.insert(f); // Mark caller as not a leaf function
        ast.iterate_children(self, nodep);
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (s_cfuncp, s_depth) = (self.cfuncp, self.node_depth);
        self.cfuncp = Some(nodep);
        self.node_depth = 0;
        // VNUser2InUse: a fresh (cleared) user2 for every function
        self.vscp_assigned.clear();
        ast.iterate_children(self, nodep);
        self.cfuncp = s_cfuncp;
        self.node_depth = s_depth;
    }

    fn visit_c_new(&mut self, ast: &mut Ast, nodep: NodeId) {
        let f = self.cfuncp.expect("CNew not under function");
        self.cfunc_not_leaf.insert(f); // Mark caller as not a leaf function
        ast.iterate_children(self, nodep);
    }

    fn visit_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        let f = self.cfuncp.expect("CCall not under function");
        self.cfunc_not_leaf.insert(f); // Mark caller as not a leaf function
        ast.iterate_children(self, nodep);
    }

    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        let rhsp = ast.op1p(nodep).expect("Assign without rhs");
        let lhsp = ast.op2p(nodep).expect("Assign without lhs");
        // Analyze RHS first so "a = a + 1" is detected as a read before write
        ast.accept(self, rhsp);
        // For now we only consider an assignment that is directly under the function, (in
        // particular: not under an AstIf, or other kind of branch). This could be improved with
        // proper data flow analysis.
        if self.node_depth == 0 {
            // Check if simple "VARREF = ..." assignment, i.e.: this assignment sets the whole
            // variable (and in particular, it is not assigned only in part).
            if ast.kind(lhsp) == NodeKind::VarRef {
                // Mark this VarScope as assigned in this function
                let vscp = ast
                    .var_ref_data(lhsp)
                    .var_scopep
                    .expect("VarRef without VarScope");
                self.vscp_assigned.insert(vscp);
            }
        }
        // Analyze LHS (in case it's not the above simple case
        ast.accept(self, lhsp);
    }

    fn visit_var_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let varp = ast
            .var_scope_data(nodep)
            .varp
            .expect("VarScope without Var");
        let vd = ast.var_data(varp);
        let virt_iface = ast.dtype(varp).is_some_and(|d| {
            ast.kind(d) == NodeKind::IfaceRefDType && ast.iface_ref_d_type_data(d).virtual_
        });
        if !vd.primary_io // Not an IO the user wants to interact with
            && !vd.sig_public // Not something the user wants to interact with
            && !vd.func_local // Not already a function local (e.g.: argument)
            && vd.var_type != VVarType::MEMBER // Statically exists in design hierarchy
            && vd.sens_ifacep.is_none() // Not sensitive to an interface
            && !virt_iface // Not interface pointer
            && !vd.const_pool_entry // Not a const pool entry
            && ast.op3p(varp).is_none()
        // Does not have an initializer
        {
            self.var_scopeps.push(nodep);
        }
        // No iterate; Don't want varrefs under it (e.g.: in child dtype?)
    }

    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let cfuncp = self.cfuncp.expect("AstVarRef not under function");

        let vscp = ast
            .var_ref_data(nodep)
            .var_scopep
            .expect("VarRef without VarScope");
        // Remember this function accesses this VarScope (we always need this as we might optimize
        // this VarScope into a local, even if it's not assigned. See 'isOptimizable')
        let acc = self.accessors.entry(vscp).or_default();
        if !acc.contains(&cfuncp) {
            acc.push(cfuncp);
        }
        // Remember the reference so we can fix it up later (we always need this as well)
        self.references
            .entry(cfuncp)
            .or_default()
            .entry(vscp)
            .or_default()
            .push(nodep);

        if !self.vscp_not_optimizable.contains(&vscp) {
            // Check if already marked as not optimizable
            // Note: we only check read variables, as it's ok to localize (and in fact discard)
            // any variables that are only written but never read.
            if ast.var_ref_data(nodep).access.is_read_or_rw() && !self.vscp_assigned.contains(&vscp)
            {
                // Variable is read, but is not known to have been assigned in this function. Mark
                // as not optimizable.
                self.vscp_not_optimizable.insert(vscp);
            }
        }
        // No iterate; Don't want varrefs under it  (e.g.: in child dtype?)
    }

    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        let s = self.node_depth;
        self.node_depth += 1;
        ast.iterate_children(self, nodep);
        self.node_depth = s;
    }
}

/// `V3Localize::localizeAll`
pub fn localize_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = LocalizeVisitor {
        vscp_not_optimizable: HashSet::new(),
        cfunc_not_leaf: HashSet::new(),
        vscp_assigned: HashSet::new(),
        accessors: HashMap::new(),
        references: HashMap::new(),
        var_scopeps: Vec::new(),
        stat_loc_vars: 0.0,
        localize_max_size: ctx.opts.int("localize-max-size"),
        cfuncp: None,
        node_depth: 0,
    };
    ast.accept(&mut v, netlist);
    ctx.diag
        .stats
        .add("Optimizations, Vars localized", v.stat_loc_vars);
    ast.do_deletes();
}
