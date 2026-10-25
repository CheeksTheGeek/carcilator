// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Clock.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! V3Clock's transformations: this pass is historic and does some arbitrary post
//! scheduling rewrites (lowers `AstCoverToggle`, deletes the now unneeded `AstSenTree`s).

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, Visitor};

use crate::Ctx;

// Convert every WRITE AstVarRef to a READ ref (V3Clock.cpp:25-52)
struct ConvertWriteRefsToRead;

impl ConvertWriteRefsToRead {
    /// `ConvertWriteRefsToRead::main`
    fn main(ast: &mut Ast, nodep: NodeId) -> NodeId {
        let mut v = ConvertWriteRefsToRead;
        ast.iterate_subtree_return_edits(&mut v, nodep)
    }
}

impl Visitor for ConvertWriteRefsToRead {
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let access = ast.var_ref_data(nodep).access;
        assert!(!access.is_rw(), "Cannot handle a READWRITE reference");
        if access.is_write_only() {
            let fl = ast.fileline(nodep);
            let vscp = ast
                .var_ref_data(nodep)
                .var_scopep
                .expect("VarRef without VarScope");
            let newp = ast.new_var_ref_vscp(fl, vscp, VAccess::READ);
            ast.replace_with(nodep, newp);
            ast.push_deletep(nodep);
        }
    }
}

// Clock state, as a visitor of each AstNode (V3Clock.cpp:57-100)
struct ClockVisitor {
    dt: DTypeTable,
}

impl Visitor for ClockVisitor {
    fn visit_cover_toggle(&mut self, ast: &mut Ast, nodep: NodeId) {
        // COVERTOGGLE(INC, ORIG, CHANGE) ->
        //   IF(ORIG ^ CHANGE) { INC; CHANGE = ORIG; }
        let incp = ast.unlink_fr_back_nolink(ast.op1p(nodep).expect("CoverToggle incp"));
        let origp = ast.unlink_fr_back_nolink(ast.op2p(nodep).expect("CoverToggle origp"));
        let change_wrp = ast.unlink_fr_back_nolink(ast.op3p(nodep).expect("CoverToggle changep"));
        let cloned = ast.clone_tree(change_wrp, false);
        let change_rdp = ConvertWriteRefsToRead::main(ast, cloned);
        let orig_cl = ast.clone_tree(origp, false);
        ast.set_op1p(incp, orig_cl); // toggleExprp
        let change_cl = ast.clone_tree(change_rdp, false);
        ast.set_op2p(incp, change_cl); // toggleCovExprp
        let flp = ast.fileline(nodep);
        // Xor will optimize better than Eq, when CoverToggle has bit selects,
        // but can only use Xor with non-opaque types
        let mut comparedp = None;
        let odt = ast.dtype(origp).expect("CoverToggle orig without dtype");
        let sk = ast.skip_refp(odt);
        if ast.kind(sk) == NodeKind::BasicDType && !ast.basic_d_type_data(sk).keyword.is_opaque() {
            let zp = ast.new_const_dtyped(&mut self.dt, flp, odt);
            let xorp = ast.new_biop_from_lhs(NodeKind::Xor, flp, origp, change_rdp);
            comparedp = Some(ast.new_neq(&mut self.dt, flp, zp, xorp));
        }
        let comparedp =
            comparedp.unwrap_or_else(|| ast.new_neq_typed(&mut self.dt, flp, origp, change_rdp));
        let newp = ast.new_if(flp, comparedp, Some(incp), None);
        // We could add another IF to detect posedges, and only increment if so.
        // It's another whole branch though versus a potential memory miss.
        // We'll go with the miss.
        let orig_cl2 = ast.clone_tree(origp, false);
        let asgn = ast.new_node_assign(NodeKind::Assign, flp, change_wrp, orig_cl2);
        ast.add_op2p(newp, asgn); // addThensp
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
    }

    fn visit_sen_tree(&mut self, ast: &mut Ast, nodep: NodeId) {
        let p = ast.unlink_fr_back_nolink(nodep); // advances any iterator cursor
        ast.push_deletep(p); // No longer needed
    }
}

/// `V3Clock::clockAll`
pub fn clock_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without TypeTable");
    let mut v = ClockVisitor {
        dt: DTypeTable::new(tt),
    };
    ast.accept(&mut v, netlist);
    ast.do_deletes(); // ClockVisitor destructor runs before the dump
}
