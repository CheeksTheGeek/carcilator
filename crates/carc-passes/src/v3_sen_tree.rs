// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SenTree.h (Verilator 5.053 rev 1838b6ed0)
//!
//! AstSenTree related utilities: collect the SenTrees under the TopScope and provide
//! functions to find/add a new one.

use carc_ast::{Ast, NodeId, NodeKind, VEdgeType};

/// `SenTreeFinder`
pub struct SenTreeFinder {
    top_scopep: NodeId, // Top scope to add global SenTrees to
    // Set of global SenTrees. `std::unordered_set<VNRef<AstSenTree>>` is keyed by
    // `AstNode::sameTree`; a linear scan with the same equality gives the same answers.
    trees: Vec<NodeId>,
    combop: Option<NodeId>,   // The unique combinational domain SenTree
    initialp: Option<NodeId>, // The unique initial domain SenTree
}

impl SenTreeFinder {
    /// `SenTreeFinder(AstNetlist*)`
    pub fn new(ast: &Ast, netlist: NodeId) -> SenTreeFinder {
        let top_scopep = ast
            .netlist_data(netlist)
            .top_scopep
            .or_else(|| Self::find_top_scope(ast, netlist))
            .expect("Netlist without TopScope");
        let mut f = SenTreeFinder {
            top_scopep,
            trees: Vec::new(),
            combop: None,
            initialp: None,
        };
        // Gather existing global SenTrees
        let mut p = ast.op1p(top_scopep);
        while let Some(s) = p {
            f.trees.push(s);
            if ast.sen_tree_has_combo(s) {
                f.combop = Some(s);
            }
            if ast.sen_tree_has_initial(s) {
                f.initialp = Some(s);
            }
            p = ast.next(s);
        }
        f
    }

    /// `AstNetlist::topScopep()` is a cached pointer set by V3Scope; trees loaded from a
    /// dump do not carry it, so look the singleton up under the modules.
    fn find_top_scope(ast: &Ast, netlist: NodeId) -> Option<NodeId> {
        let mut m = ast.op1p(netlist);
        while let Some(modp) = m {
            let mut s = ast.op1p(modp); // stmtsp
            while let Some(stmt) = s {
                if ast.kind(stmt) == NodeKind::TopScope {
                    return Some(stmt);
                }
                s = ast.next(stmt);
            }
            m = ast.next(modp);
        }
        None
    }

    /// `makeUnique<T_Domain>`
    fn make_unique(&mut self, ast: &mut Ast, edge: VEdgeType) -> NodeId {
        let fl = ast.fileline(self.top_scopep);
        let item = ast.new_sen_item_kind(fl, edge);
        let sen_treep = ast.new_sen_tree(fl, item);
        let resultp = self.get_sen_tree(ast, sen_treep);
        ast.delete_tree(sen_treep); // getSenTree clones, so can delete
        resultp
    }

    /// Return a global AstSenTree equivalent to the given `sen_treep`.
    /// If no such global AstSenTree exists create one and add it to the stored AstTopScope.
    pub fn get_sen_tree(&mut self, ast: &mut Ast, sen_treep: NodeId) -> NodeId {
        // If match found, return it.
        if let Some(&m) = self.trees.iter().find(|&&t| ast.same_tree(t, sen_treep)) {
            return m;
        }
        // Not found, create a new one
        let new_sen_treep = ast.clone_tree(sen_treep, false);
        ast.add_op1p(self.top_scopep, new_sen_treep); // addSenTreesp
        self.trees.push(new_sen_treep);
        new_sen_treep
    }

    /// Return the global combinational AstSenTree (created on demand).
    pub fn get_comb(&mut self, ast: &mut Ast) -> NodeId {
        if self.combop.is_none() {
            self.combop = Some(self.make_unique(ast, VEdgeType::COMBO));
        }
        self.combop.unwrap()
    }

    /// Return the global initial AstSenTree (created on demand).
    pub fn get_initial(&mut self, ast: &mut Ast) -> NodeId {
        if self.initialp.is_none() {
            self.initialp = Some(self.make_unique(ast, VEdgeType::INITIAL));
        }
        self.initialp.unwrap()
    }
}
