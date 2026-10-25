// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3ActiveTop.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! V3Active's Transformations:
//!
//! Note this can be called multiple times.
//!   Across all ACTIVES
//!      SenTrees are now under each ACTIVE statement, we want them global:
//!          Find SenTree in under global TopScope, or create it there
//!          Move SenTree the global SenTree

use carc_ast::{Ast, NodeId, NodeKind, Visitor};

use crate::Ctx;
use crate::v3_const;
use crate::v3_sen_tree::SenTreeFinder;

struct ActiveTopVisitor<'a> {
    // NODE STATE
    // AstVarScope::user1()  // bool.  Processed

    // STATE
    finder: SenTreeFinder, // Find global sentree's / add them under the AstTopScope
    ctx: &'a mut Ctx,
}

impl ActiveTopVisitor<'_> {
    // METHODS
    /// Return true if no variables that read (V3ActiveTop.cpp:41).
    fn is_initial(ast: &Ast, nodep: NodeId) -> bool {
        let mut user1 = ast.user_in_use::<1, bool>();
        ast.forall_var_refs(nodep, &mut |ast, refp| {
            let vscp = ast
                .var_ref_data(refp)
                .var_scopep
                .expect("VarRef without VarScope");
            // Note: Use same heuristic as ordering does to ignore written variables
            // TODO: Use live variable analysis.
            if ast.var_ref_data(refp).access.is_write_only() {
                user1.set(vscp, true);
                return true;
            }
            // Read or ReadWrite: OK if written before
            user1.get(vscp)
        })
    }
}

impl Visitor for ActiveTopVisitor<'_> {
    // VISITORS
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Create required actives and add to module
        // We can start ordering at a module, or a scope
        ast.iterate_children(self, nodep);
    }
    fn visit_active(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Remove duplicate clocks and such; sensesp() may change!
        v3_const::constify_expensive_edit(ast, nodep, self.ctx);
        let sentreep = ast
            .active_data(nodep)
            .sentreep
            .expect("ACTIVE without sentreep");
        if let Some(first) = ast.op1p(sentreep) {
            if ast.sen_item_is_never(first) {
                // Never executing.  Kill it.
                assert!(
                    ast.next(first).is_none(),
                    "Never senitem should be alone, else the never should be eliminated."
                );
                let p = ast.unlink_fr_back_nolink(nodep);
                ast.delete_tree(p);
                return;
            }
        }

        // Delete empty procedures
        let mut stmtp = ast.op2p(nodep);
        while let Some(s) = stmtp {
            let nextp = ast.next(s);
            if ast.kind(s).is_node_procedure() && ast.op2p(s).is_none() {
                // NodeProcedure::stmtsp is op2 (op1 holds declsp)
                let p = ast.unlink_fr_back_nolink(s);
                ast.push_deletep(p);
            }
            stmtp = nextp;
        }

        // Delete empty actives
        if ast.op2p(nodep).is_none() {
            let p = ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(p);
            return;
        }

        // Move the SENTREE for each active up to the global level.
        // This way we'll easily see what clock domains are identical
        let wantp = self.finder.get_sen_tree(ast, sentreep);
        if wantp != sentreep {
            // Move the active's contents to the other active
            if let Some(storep) = ast.op1p(nodep) {
                // senTreeStorep
                assert!(
                    sentreep == storep,
                    "sensesStore should have been deleted earlier if different"
                );
                ast.unlink_fr_back_nolink(sentreep);
                // There may be other references to same sense tree,
                // we'll be removing all references when we get to them,
                // but don't dangle our pointer yet!
                ast.push_deletep(sentreep);
            }
            ast.active_data_mut(nodep).sentreep = Some(wantp);
        }

        // If this is combinational logic that does not read any variables, then it really is an
        // initial block in disguise, so move such logic under an Initial AstActive, V3Order would
        // prune these otherwise.
        // TODO: we should warn for these if they were 'always @*' as some (including strictly
        //       compliant) simulators will never execute these.
        let cur = ast.active_data(nodep).sentreep.unwrap();
        if ast.sen_tree_has_combo(cur) {
            let flp = ast.fileline(nodep);
            let mut initialp: Option<NodeId> = None;
            let mut logicp = ast.op2p(nodep);
            while let Some(l) = logicp {
                let nextp = ast.next(l);
                if Self::is_initial(ast, l) {
                    let ip = match initialp {
                        Some(i) => i,
                        None => {
                            let init_tree = self.finder.get_initial(ast);
                            let i = ast.new_active(flp, "", init_tree);
                            initialp = Some(i);
                            i
                        }
                    };
                    let u = ast.unlink_fr_back_nolink(l);
                    ast.add_op2p(ip, u); // addStmtsp
                }
                logicp = nextp;
            }
            if let Some(i) = initialp {
                ast.add_here_this_as_next(nodep, i);
            }
        }
    }
    fn visit_node_procedure(&mut self, ast: &mut Ast, nodep: NodeId) {
        panic!(
            "{}: Node should have been under ACTIVE",
            ast.fileline(nodep).0
        );
    }
    //--------------------
    fn visit_node_expr(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_var_scope(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// `V3ActiveTop::activeTopAll`
pub fn active_top_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let finder = SenTreeFinder::new(ast, netlist);
    let mut v = ActiveTopVisitor { finder, ctx };
    ast.accept(&mut v, netlist);
    let _ = NodeKind::Netlist;
    ast.do_deletes();
}
