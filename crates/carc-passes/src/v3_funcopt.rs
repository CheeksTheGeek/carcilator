// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3FuncOpt.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! - Split wide assignments with a concatenation (or zero extension) on the RHS at word
//!   boundaries: `foo = {l, r}` becomes `foo[_:_] = r; foo[_:_] = l;` (recursively).
//! - Balance concatenation trees: `{a, {b, {c, d}}}` becomes `{{a, b}, {c, d}}`.
//!
//! C++-emission-motivated: both transformations exist to make the generated C++ cheaper
//! (VL_CONCAT_* on wide values, shallower expression nesting for compilers). Semantics are
//! unchanged; a Rust emitter with native wide integers could skip the pass entirely.
//!
//! Differences: `cloneTreePure`'s purity assertion (`purityCheck`) is a debug check and is
//! not reproduced (`clone_tree` is used). `AstNode::isPure` is the local `late_util::is_pure`.
//! `-ffunc-opt-*` option names are `func-opt-split-cat` / `func-opt-balance-cat`.

use std::collections::HashSet;

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VSigning, Visitor};

use crate::Ctx;
use crate::late_util::{dtype_table, is_pure, new_assign, new_const_widthed, new_sel, op_named};

const VL_EDATASIZE: usize = 32;
const VL_QUADSIZE: i32 = 64;

/// A term of a concatenation tree: expression plus bit offset in the tree.
#[derive(Clone, Copy)]
struct Term {
    exprp: Option<NodeId>,
    offset: usize,
}

/// V3FuncOpt.cpp:38 `BalanceConcatTree`.
struct BalanceConcatTree<'a> {
    dtt: &'a mut DTypeTable,
}

impl BalanceConcatTree<'_> {
    // V3FuncOpt.cpp:50
    fn gather_terms_recursive(ast: &Ast, exprp: NodeId, terms: &mut Vec<NodeId>) {
        match ast.kind(exprp) {
            NodeKind::Concat => {
                // Recursive case: gather sub terms, right to left
                Self::gather_terms_recursive(ast, op_named(ast, exprp, "rhsp").unwrap(), terms);
                Self::gather_terms_recursive(ast, op_named(ast, exprp, "lhsp").unwrap(), terms);
            }
            NodeKind::Extend => {
                Self::gather_terms_recursive(ast, op_named(ast, exprp, "lhsp").unwrap(), terms);
                terms.push(exprp);
            }
            // Base case: different operation
            _ => terms.push(exprp),
        }
    }

    // V3FuncOpt.cpp:74
    fn gather_terms(ast: &Ast, rootp: NodeId) -> Vec<NodeId> {
        let mut terms = Vec::new();
        match ast.kind(rootp) {
            NodeKind::Concat => {
                Self::gather_terms_recursive(
                    ast,
                    op_named(ast, rootp, "rhsp").unwrap(),
                    &mut terms,
                );
                Self::gather_terms_recursive(
                    ast,
                    op_named(ast, rootp, "lhsp").unwrap(),
                    &mut terms,
                );
            }
            NodeKind::Extend => {
                Self::gather_terms_recursive(
                    ast,
                    op_named(ast, rootp, "lhsp").unwrap(),
                    &mut terms,
                );
                terms.push(rootp);
            }
            _ => panic!("Unexpected node type"),
        }
        terms
    }

    // V3FuncOpt.cpp:93
    fn construct(
        &mut self,
        ast: &mut Ast,
        user1: &mut carc_ast::UserGuard<1, bool>,
        terms: &[Term],
        begin: usize,
        end: usize,
    ) -> NodeId {
        assert!(end < terms.len(), "Invalid end");
        assert!(begin < end, "Invalid range");
        // Base case: just return the term
        if end == begin + 1 {
            return terms[begin].exprp.unwrap();
        }

        // Recursive case:
        // Compute the mid-point, trying to create roughly equal width intermediates
        let width = terms[end].offset - terms[begin].offset;
        let mid_offset = width / 2 + terms[begin].offset;
        // std::lower_bound over [begin + 1, end - 1) for the first term.offset >= midOffset
        let (mut lo, mut hi) = (begin + 1, end - 1);
        while lo < hi {
            let m = lo + (hi - lo) / 2;
            if terms[m].offset < mid_offset {
                lo = m + 1;
            } else {
                hi = m;
            }
        }
        let mid = lo;
        assert!(begin < mid && mid < end, "Must make some progress");
        // Construct the subtrees
        let rhsp = self.construct(ast, user1, terms, begin, mid);
        let lhsp = self.construct(ast, user1, terms, mid, end);
        // Construct new node
        let newp = new_concat(ast, self.dtt, lhsp, rhsp);
        user1.set(newp, true); // Must not attempt to balance again.
        newp
    }

    /// Returns replacement node, or None if no change (V3FuncOpt.cpp:125).
    fn balance(
        &mut self,
        ast: &mut Ast,
        user1: &mut carc_ast::UserGuard<1, bool>,
        rootp: NodeId,
    ) -> Option<NodeId> {
        // Gather all input vertices of the tree
        let exprps = Self::gather_terms(ast, rootp);
        // Don't bother with trivial trees
        if exprps.len() <= 3 {
            return None;
        }
        // Don't do it if any of the terms are impure
        for &e in &exprps {
            if !is_pure(ast, e) {
                return None;
            }
        }

        // Construct the terms Vector that we are going to do processing on
        let mut terms = vec![
            Term {
                exprp: None,
                offset: 0
            };
            exprps.len() + 1
        ];
        for i in 0..exprps.len() {
            let src = exprps[i];
            let exprp = if ast.kind(src) == NodeKind::Extend {
                let lhs = op_named(ast, src, "lhsp").unwrap();
                let width = ast.width(src) - ast.width(lhs);
                let fl = ast.fileline(src);
                new_const_widthed(ast, self.dtt, fl, width, 0)
            } else {
                ast.clone_tree(src, false)
            };
            terms[i].exprp = Some(exprp);
            terms[i + 1].offset = terms[i].offset + ast.width(exprp) as usize;
        }

        // Round 1: try to create terms ending on VL_EDATASIZE boundaries.
        let mut terms2: Vec<Term> = Vec::with_capacity(terms.len());
        {
            let mut begin = 0usize; // Start of current range considered
            let mut end = 0usize; // End of current range considered
            let mut offset = 0usize; // Offset of current range considered

            // Create a term from the current range
            let mut make_term = |this: &mut Self,
                                 ast: &mut Ast,
                                 user1: &mut carc_ast::UserGuard<1, bool>,
                                 begin: &mut usize,
                                 end: usize,
                                 offset: &mut usize| {
                let exprp = this.construct(ast, user1, &terms, *begin, end);
                terms2.push(Term {
                    exprp: Some(exprp),
                    offset: *offset,
                });
                *offset += ast.width(exprp) as usize;
                *begin = end;
            };

            // Create all terms ending on a boundary.
            loop {
                end += 1;
                if end >= terms.len() - 1 {
                    break;
                }
                if terms[end].offset.is_multiple_of(VL_EDATASIZE) {
                    make_term(self, ast, user1, &mut begin, end, &mut offset);
                }
            }
            // Final term. Loop condition above ensures this always exists,
            // and might or might not be on a boundary.
            make_term(self, ast, user1, &mut begin, end, &mut offset);
            // Sentinel term
            terms2.push(Term {
                exprp: None,
                offset,
            });
            // should have ended up with the same number of bits at least...
            assert!(
                terms2.last().unwrap().offset == terms.last().unwrap().offset,
                "Inconsistent terms"
            );
        }

        // Round 2: Combine the partial terms
        let n = terms2.len() - 1;
        Some(self.construct(ast, user1, &terms2, 0, n))
    }

    // V3FuncOpt.cpp:218
    fn apply(
        ast: &mut Ast,
        user1: &mut carc_ast::UserGuard<1, bool>,
        dtt: &mut DTypeTable,
        opt_balance_cat: bool,
        nodep: NodeId,
    ) -> Option<NodeId> {
        if !opt_balance_cat {
            return None;
        }
        if user1.get(nodep) {
            return None; // Created by us, don't try to balance again
        }
        let back = ast.back(nodep);
        if let Some(b) = back
            && matches!(ast.kind(b), NodeKind::Concat | NodeKind::Extend)
        {
            return None; // Not root of tree
        }
        let mut this = BalanceConcatTree { dtt };
        let exprp = this.balance(ast, user1, nodep);
        if let Some(e) = exprp {
            user1.set(e, true); // Must not attempt again.
        }
        exprp
    }
}

/// `isFourstateOrNoDtype` (V3Ast.h): no dtype, or a 4-state one.
fn is_fourstate_or_no_dtype(ast: &Ast, id: NodeId) -> bool {
    match ast.dtype(id) {
        None => true,
        Some(dt) => ast
            .basicp(dt)
            .is_some_and(|b| ast.basic_d_type_data(b).keyword.is_fourstate()),
    }
}

/// `new AstConcat{fl, lhsp, rhsp}` (V3AstNodeExpr.h:3102).
fn new_concat(ast: &mut Ast, dtt: &mut DTypeTable, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let fl = ast.fileline(lhsp);
    let (lw, rw) = (ast.width(lhsp), ast.width(rhsp));
    let four = is_fourstate_or_no_dtype(ast, lhsp) || is_fourstate_or_no_dtype(ast, rhsp);
    let catp = ast.new_node(NodeKind::Concat, fl);
    ast.set_op1p(catp, lhsp);
    ast.set_op2p(catp, rhsp);
    if ast.dtype(lhsp).is_some() && ast.dtype(rhsp).is_some() {
        // dtypeSetBitOrLogicSized(width, UNSIGNED, fourstate)
        let w = lw + rw;
        let dt = if four {
            dtt.find_logic(ast, fl, w, w, VSigning::UNSIGNED)
        } else {
            dtt.find_bit(ast, fl, w, w, VSigning::UNSIGNED)
        };
        ast.set_dtype(catp, Some(dt));
    }
    catp
}

/// Visit every node of the tree below `root` (not following `root`'s next), V3Ast `foreach`.
fn foreach_node(ast: &Ast, root: NodeId, f: &mut dyn FnMut(NodeId)) {
    f(root);
    for n in 1..=4 {
        let mut cur = ast.op(root, n);
        while let Some(c) = cur {
            foreach_node(ast, c, f);
            cur = ast.next(c);
        }
    }
}

/// V3FuncOpt.cpp:243 `FuncOptStats`.
#[derive(Default)]
struct FuncOptStats {
    /// Number of concatenations balanced
    balanced_concats: f64,
    /// Number of splits in assignments with Concat on RHS
    concat_splits: f64,
}

/// V3FuncOpt.cpp:255 `FuncOptVisitor`.
struct FuncOptVisitor<'a> {
    // NODE STATE
    //  AstNodeAssign::user()     -> bool.  Already checked, safe to split.
    //  AstConcat::user()         -> bool.  Already balanced.
    user1: carc_ast::UserGuard<1, bool>,
    stats: &'a mut FuncOptStats,
    dtt: DTypeTable,
    opt_split_cat: bool,
    opt_balance_cat: bool,
    delete_list: Vec<NodeId>,
}

impl FuncOptVisitor<'_> {
    /// True for e.g.: foo = foo >> 1; or foo[foo[0]] = ...; (V3FuncOpt.cpp:263)
    fn reads_lhs(ast: &Ast, nodep: NodeId) -> bool {
        let lhsp = op_named(ast, nodep, "lhsp").unwrap();
        let rhsp = op_named(ast, nodep, "rhsp").unwrap();
        let mut wr: HashSet<Option<NodeId>> = HashSet::new();
        let mut rd: HashSet<Option<NodeId>> = HashSet::new();
        foreach_node(ast, lhsp, &mut |n| {
            if ast.kind(n) == NodeKind::VarRef {
                let d = ast.var_ref_data(n);
                if d.access.is_write_or_rw() {
                    wr.insert(d.varp);
                }
                if d.access.is_read_or_rw() {
                    rd.insert(d.varp);
                }
            }
        });
        // Check Rhs doesn't read the written vars
        let mut rhs_reads_written = false;
        foreach_node(ast, rhsp, &mut |n| {
            if ast.kind(n) == NodeKind::VarRef && wr.contains(&ast.var_ref_data(n).varp) {
                rhs_reads_written = true;
            }
        });
        if rhs_reads_written {
            return true;
        }
        // Check Lhs doesn't read the written vars
        wr.iter().any(|v| rd.contains(v))
    }

    /// Split wide assignments with a wide concatenation on the RHS.
    /// Returns true if 'nodep' was deleted (V3FuncOpt.cpp:301)
    fn split_concat(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let rhsp = op_named(ast, nodep, "rhsp").unwrap();
        // Only care about concatenations an zero extend on the RHS
        if !matches!(ast.kind(rhsp), NodeKind::Concat | NodeKind::Extend) {
            return false;
        }
        // Will need the LHS
        let mut lhsp = op_named(ast, nodep, "lhsp").unwrap();
        let lhs_dt = ast.dtype(lhsp).unwrap();
        if ast.skip_refp_opt(lhs_dt).map(|d| ast.kind(d)) != Some(NodeKind::QueueDType) {
            assert!(
                ast.width(lhsp) == ast.width(rhsp),
                "Inconsistent assignment"
            );
        }
        // Only consider pure assignments. Nodes inserted below are safe.
        if !self.user1.get(nodep) && (!is_pure(ast, lhsp) || !is_pure(ast, rhsp)) {
            return false;
        }
        // Do not split assignments to SC variables, they cannot be assigned in parts
        let mut has_sc = false;
        foreach_node(ast, lhsp, &mut |n| {
            if ast.kind(n) == NodeKind::VarRef
                && let Some(v) = ast.var_ref_data(n).varp
                && ast.var_data(v).sc
            {
                has_sc = true;
            }
        });
        if has_sc {
            return false;
        }
        // Check for a Sel on the LHS if present, and skip over it
        let mut lsb: u32 = 0;
        if ast.kind(lhsp) == NodeKind::Sel {
            let lsbp = op_named(ast, lhsp, "lsbp").unwrap();
            if ast.kind(lsbp) == NodeKind::Const {
                let fromp = op_named(ast, lhsp, "fromp").unwrap();
                lsb = ast.const_data(lsbp).num.to_uint();
                lhsp = fromp;
            } else {
                // Don't optimize if it's a variable select
                return false;
            }
        }
        // No need to split assignments targeting storage smaller than a machine register
        if ast.width(lhsp) <= VL_QUADSIZE {
            return false;
        }

        // If it's a concat straddling a word boundary, try to split it.
        let lsb_word = lsb as usize / VL_EDATASIZE;
        let msb_word = (lsb as usize + ast.width(rhsp) as usize - 1) / VL_EDATASIZE;
        if lsb_word == msb_word {
            return false;
        }

        // If the RHS reads the LHS, we can't actually do this. Nodes inserted below are safe.
        if !self.user1.get(nodep) && Self::reads_lhs(ast, nodep) {
            return false;
        }

        // Ok, actually split it now
        self.stats.concat_splits += 1.0;
        // The 2 parts and their offsets
        let rrp = if ast.kind(rhsp) == NodeKind::Concat {
            let c = op_named(ast, rhsp, "rhsp").unwrap();
            ast.unlink_fr_back_nolink(c)
        } else {
            let c = op_named(ast, rhsp, "lhsp").unwrap();
            ast.unlink_fr_back_nolink(c)
        };
        let rlp = if ast.kind(rhsp) == NodeKind::Concat {
            let c = op_named(ast, rhsp, "lhsp").unwrap();
            ast.unlink_fr_back_nolink(c)
        } else {
            let l_width = ast.width(rhsp) - ast.width(rrp);
            let fl = ast.fileline(rhsp);
            new_const_widthed(ast, &mut self.dtt, fl, l_width, 0)
        };
        let r_lsb = lsb as i32;
        let l_lsb = lsb as i32 + ast.width(rrp);
        // Insert the 2 assignment right after the original. They will be visited next.
        let lfl = ast.fileline(lhsp);
        let nfl = ast.fileline(nodep);
        let lhs_clone = ast.clone_tree(lhsp, false);
        let rr_w = ast.width(rrp);
        let sel_r = new_sel(ast, &mut self.dtt, lfl, lhs_clone, r_lsb, rr_w);
        let arp = new_assign(ast, nfl, sel_r, rrp);
        let lhs_unl = ast.unlink_fr_back_nolink(lhsp);
        let rl_w = ast.width(rlp);
        let sel_l = new_sel(ast, &mut self.dtt, lfl, lhs_unl, l_lsb, rl_w);
        let alp = new_assign(ast, nfl, sel_l, rlp);
        ast.add_next_here(nodep, arp);
        ast.add_next_here(arp, alp);
        // Safe to split these.
        self.user1.set(arp, true);
        self.user1.set(alp, true);
        // Nuke what is left
        let u = ast.unlink_fr_back_nolink(nodep);
        self.delete_list.push(u);
        true
    }

    fn balance_visit(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(newp) = BalanceConcatTree::apply(
            ast,
            &mut self.user1,
            &mut self.dtt,
            self.opt_balance_cat,
            nodep,
        ) {
            self.stats.balanced_concats += 1.0;
            ast.replace_with(nodep, newp);
            self.delete_list.push(nodep);
            return; // The new node will be iterated next
        }
        ast.iterate_children(self, nodep);
    }
}

impl Visitor for FuncOptVisitor<'_> {
    // V3FuncOpt.cpp:403
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);

        if self.opt_split_cat && self.split_concat(ast, nodep) {
            // Must return here, in case more code is added below
        }
    }
    fn visit_concat(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.balance_visit(ast, nodep);
    }
    fn visit_extend(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.balance_visit(ast, nodep);
    }
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// V3FuncOpt.cpp:464 `V3FuncOpt::funcOptAll`.
pub fn func_opt_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut stats = FuncOptStats::default();
    {
        // NODE STATE
        //  AstNode::user1()     -> bool.  Processed
        let user1 = ast.user_in_use::<1, bool>();
        let mut v = FuncOptVisitor {
            user1,
            stats: &mut stats,
            dtt: dtype_table(ast, netlist),
            opt_split_cat: ctx.opts.fopt("func-opt-split-cat"),
            opt_balance_cat: ctx.opts.fopt("func-opt-balance-cat"),
            delete_list: Vec::new(),
        };
        let mut modp = op_named(ast, netlist, "modulesp");
        while let Some(m) = modp {
            let mut stmtp = op_named(ast, m, "stmtsp");
            while let Some(s) = stmtp {
                if ast.kind(s) == NodeKind::CFunc {
                    // FuncOptVisitor::apply
                    ast.iterate_children(&mut v, s);
                }
                stmtp = ast.next(s);
            }
            modp = ast.next(m);
        }
        for d in std::mem::take(&mut v.delete_list) {
            ast.delete_tree(d);
        }
    }
    ctx.diag.stats.add_sum(
        "Optimizations, FuncOpt concat trees balanced",
        stats.balanced_concats,
    );
    ctx.diag
        .stats
        .add_sum("Optimizations, FuncOpt concat splits", stats.concat_splits);
}
