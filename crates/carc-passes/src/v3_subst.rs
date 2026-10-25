// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Subst.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Substitutes constants and expressions in the expression temporaries V3Premit/V3Expand made:
//! within each `CFunc`, every `ASSIGN(VARREF|WORDSEL(VARREF, const))` to a statement temporary
//! is remembered, later reads of that word are replaced by the assigned expression as long as
//! nothing it depends on was written meanwhile, and assignments whose value was never consumed
//! are deleted. Constant-pool words are re-inlined.
//!
//! C++-emission-motivated: the whole pass. It exists to undo the temporaries and per-word
//! assignments that wide-value expansion (V3Expand) and V3Premit introduced for the C++
//! backend. The `CCast` inserted when a quad expression replaces a non-quad reference is
//! likewise a C++ typing artifact.
//!
//! Notes:
//! * `V3Const::constifyEditCpp` is the identity placeholder in `v3_const.rs` (lane p4-const):
//!   the `simplify()` folds and the CFunc-level `fConstEager` fold are missing.
//! * `Var::noSubst` / `Var::substConstOnly` are not printed by Verilator's tree dump, so a
//!   tree loaded from a dump never carries them: every dump-based test runs with both false and
//!   the `isSubstitutable` `noSubst` gate and the `substConstOnly` gate are NOT exercised (the
//!   designs that match strictly do not depend on them). `constPoolEntry` does round-trip
//!   (`[CONSTPOOL]`).
//! * `iterateSubtreeReturnEdits` is emulated by re-reading the operand from its parent.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, VVarType, Visitor};

use crate::Ctx;
use crate::late_util::{dtype_table, is_pure, new_c_cast_from, new_const_sized_edata, op_named};
use crate::v3_const::constify_edit_cpp;

const SUBST_MAX_OPS_SUBST: u32 = 30; // Maximum number of ops to substitute in
const SUBST_MAX_OPS_NA: u32 = 9999; // Not allowed to substitute

//######################################################################
// Data stored for every variable that tracks assignments and usage

/// `SubstVarEntry::Record`.
#[derive(Clone, Copy, Default)]
struct Record {
    assignp: Option<NodeId>, // Last assignment to this part
    step: u32,               // Step number of last assignment. 0 means invalid entry.
    used: bool,              // True if consumed. Can be set even if entry is invalid.
}

impl Record {
    fn invalidate(&mut self) {
        *self = Record::default();
    }
}

/// `SubstVarEntry`: a Record for each word, and one extra for the whole variable.
struct SubstVarEntry {
    varp: NodeId,
    whole_record: Record,
    word_records: Vec<Record>,
}

impl SubstVarEntry {
    fn new(ast: &Ast, varp: NodeId) -> Self {
        SubstVarEntry {
            varp,
            whole_record: Record::default(),
            word_records: vec![Record::default(); ast.width_words(varp).max(0) as usize],
        }
    }

    /// Record assignment of whole variable. `assp` None means the variable is known to be
    /// assigned, but to an unknown value.
    fn assign_whole(&mut self, assp: Option<NodeId>, step: u32) {
        // Invalidate all word records
        for r in &mut self.word_records {
            r.invalidate();
        }
        // Set whole record
        self.whole_record = Record {
            assignp: assp,
            step,
            used: false,
        };
    }

    /// Like `assign_whole`, but records assignment to a specific word of the variable.
    fn assign_word(&mut self, assp: Option<NodeId>, step: u32, word: u32) {
        // Invalidate whole record
        self.whole_record.invalidate();
        // Set word record
        self.word_records[word as usize] = Record {
            assignp: assp,
            step,
            used: false,
        };
    }

    /// Mark the whole variable as used (value consumed)
    fn used_whole(&mut self) {
        self.whole_record.used = true;
        for r in &mut self.word_records {
            r.used = true;
        }
    }

    /// Mark the specific word as used (value consumed)
    fn used_word(&mut self, word: u32) {
        self.whole_record.used = true;
        self.word_records[word as usize].used = true;
    }

    fn delete_unused_assignments(
        &mut self,
        ast: &mut Ast,
        n_word_assign_deleted: &mut usize,
        n_whole_assign_deleted: &mut usize,
    ) {
        // Delete assignments to temporaries if they are not used
        if ast.var_data(self.varp).var_type != VVarType::STMTTEMP {
            return;
        }
        for r in &mut self.word_records {
            delete_assignment_if_unused(ast, r, n_word_assign_deleted);
        }
        delete_assignment_if_unused(ast, &mut self.whole_record, n_whole_assign_deleted);
    }
}

fn delete_assignment_if_unused(ast: &mut Ast, record: &mut Record, n_assign_deleted: &mut usize) {
    let Some(assignp) = record.assignp else {
        return;
    };
    if record.used {
        return;
    }
    *n_assign_deleted += 1;
    let u = ast.unlink_fr_back_nolink(assignp);
    ast.delete_tree(u);
    record.assignp = None;
}

//######################################################################
// See if any variables in the expression we are considering to
// substitute have changed value since we recorded the assignment.

struct EntryMap<'a> {
    entries: &'a [SubstVarEntry],
    index: &'a HashMap<NodeId, usize>,
}

impl EntryMap<'_> {
    /// `SubstValidVisitor::getEntry`: always invoked on the RHS of an assignment we are
    /// considering to substitute, so the entry must exist for each referenced variable.
    fn get_entry(&self, ast: &Ast, refp: NodeId) -> &SubstVarEntry {
        let varp = ast.var_ref_data(refp).varp.expect("unlinked VarRef");
        &self.entries[*self.index.get(&varp).expect("SubstVarEntry must exist")]
    }

    /// `SubstValidVisitor` over `nodep`; returns whether still valid.
    fn valid_visit(&self, ast: &Ast, step: u32, nodep: NodeId) -> bool {
        match ast.kind(nodep) {
            NodeKind::WordSel => {
                if let Some(refp) = ast
                    .op(nodep, 1)
                    .filter(|r| ast.kind(*r) == NodeKind::VarRef)
                    && let Some(idxp) = ast.op(nodep, 2).filter(|i| ast.kind(*i) == NodeKind::Const)
                {
                    let entry = self.get_entry(ast, refp);
                    let mut valid = true;
                    // If either the whole variable, or the indexed word was written to
                    // after the original assignment was recorded, the value is invalid.
                    if step < entry.whole_record.step {
                        valid = false;
                    }
                    let w = ast.const_data(idxp).num.to_uint() as usize;
                    if step < entry.word_records[w].step {
                        valid = false;
                    }
                    return valid;
                }
                self.valid_children(ast, step, nodep)
            }
            NodeKind::VarRef => {
                // If either the whole variable, or any of the words were written to
                // after the original assignment was recorded, the value is invalid.
                let entry = self.get_entry(ast, nodep);
                if step < entry.whole_record.step {
                    return false;
                }
                !entry.word_records.iter().any(|r| step < r.step)
            }
            NodeKind::Const => true, // Accelerate
            NodeKind::Text => true,  // CExpr/CStmt literal text has no variable dependencies
            k if k.is_node_expr() => self.valid_children(ast, step, nodep),
            _ => panic!("Non AstNodeExpr under AstNodeExpr"),
        }
    }

    fn valid_children(&self, ast: &Ast, step: u32, nodep: NodeId) -> bool {
        for n in 1..=4 {
            let mut cur = ast.op(nodep, n);
            while let Some(c) = cur {
                if !self.valid_visit(ast, step, c) {
                    return false;
                }
                cur = ast.next(c);
            }
        }
        true
    }

    /// `SubstValidVisitor::valid`
    fn valid(&self, ast: &Ast, record: &Record) -> bool {
        let Some(assignp) = record.assignp else {
            return false;
        };
        let rhsp = ast.op(assignp, 1).expect("assign without rhs");
        self.valid_visit(ast, record.step, rhsp)
    }

    /// `SubstVarEntry::substRecord`
    fn subst_record(&self, ast: &Ast, record: &Record) -> Option<NodeId> {
        if !self.valid(ast, record) {
            return None;
        }
        let rhsp = ast.op(record.assignp?, 1)?;
        assert!(is_pure(ast, rhsp), "Substituting impure expression");
        Some(rhsp)
    }
}

//######################################################################
// Substitution visitor

struct SubstVisitor<'a> {
    ctx: &'a mut Ctx,
    dtt: carc_ast::DTypeTable,
    // NODE STATE - only Under AstCFunc
    // AstVar::user1p -> SubstVarEntry* for assignment tracking: `index`.
    entries: Vec<SubstVarEntry>, // Storage for SubstVarEntry instances
    index: HashMap<NodeId, usize>,
    // STATE
    ops: u32,              // Number of nodes on the RHS of an assignment
    assign_step: u32,      // Assignment number to determine variable lifetimes
    funcp: Option<NodeId>, // Current function we are under
    n_subst: usize,        // Number of substitutions performed - for avoiding constant folding
    // Statistics
    n_word_substituted: usize,
    n_whole_substituted: usize,
    n_word_assign_deleted: usize,
    n_whole_assign_deleted: usize,
    n_const_words_reinlined: usize,
    const_eager: bool,
}

impl SubstVisitor<'_> {
    // METHODS
    fn get_entry(&mut self, ast: &Ast, refp: NodeId) -> usize {
        let varp = ast.var_ref_data(refp).varp.expect("unlinked VarRef");
        if let Some(i) = self.index.get(&varp) {
            return *i;
        }
        self.entries.push(SubstVarEntry::new(ast, varp));
        let i = self.entries.len() - 1;
        self.index.insert(varp, i);
        i
    }

    fn simplify(&mut self, ast: &mut Ast, exprp: NodeId) {
        // Often constant, so short circuit
        if ast.kind(exprp) == NodeKind::Const {
            return;
        }
        // Iterate expression, then constant fold it if anything changed
        let n_subst_before = self.n_subst;
        // iterateSubtreeReturnEdits: re-read the operand from its parent afterwards
        let parent = ast.back(exprp).expect("operand without parent");
        let idx = (1..=4)
            .find(|n| ast.op(parent, *n) == Some(exprp))
            .expect("operand not an op of its parent");
        ast.accept(self, exprp);
        let exprp = ast.op(parent, idx).expect("operand vanished");
        if n_subst_before != self.n_subst {
            constify_edit_cpp(ast, exprp, self.ctx);
        }
    }

    // The way the analysis algorithm works based on statement numbering only works
    // for variables that are written in the same basic block (ignoring AstCond) as
    // where they are consumed. The temporaries introduced in V3Premit are such, so
    // only substitute those for now.
    fn is_substitutable(ast: &Ast, varp: NodeId) -> bool {
        let d = ast.var_data(varp);
        d.var_type == VVarType::STMTTEMP && !d.no_subst
    }

    fn substitute(&mut self, ast: &mut Ast, nodep: NodeId, substp: NodeId) {
        let mut newp = if ast.back(substp).is_some() {
            ast.clone_tree(substp, true)
        } else {
            substp
        };
        if !ast.is_quad(nodep) && ast.is_quad(newp) {
            let fl = ast.fileline(newp);
            newp = new_c_cast_from(ast, fl, newp, nodep);
        }
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
        self.n_subst += 1;
    }

    fn entry_map(&self) -> EntryMap<'_> {
        EntryMap {
            entries: &self.entries,
            index: &self.index,
        }
    }
}

impl Visitor for SubstVisitor<'_> {
    // VISITORS
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(m) = op_named(ast, nodep, "modulesp") {
            ast.iterate_and_next(self, m);
        }
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(self.funcp.is_none(), "Should not nest");
        assert!(
            self.entries.is_empty(),
            "Should not visit outside functions"
        );

        // Process the function body
        {
            let saved = self.funcp;
            self.funcp = Some(nodep);
            // VNUser1InUse: `index` is empty on entry
            ast.iterate_children(self, nodep);
            // Deletes unused assignments and clear entries
            let mut entries = std::mem::take(&mut self.entries);
            for entry in &mut entries {
                entry.delete_unused_assignments(
                    ast,
                    &mut self.n_word_assign_deleted,
                    &mut self.n_whole_assign_deleted,
                );
            }
            self.index.clear();
            self.funcp = saved;
        }

        // Constant fold here, as Ast size can likely be reduced
        if self.const_eager {
            constify_edit_cpp(ast, nodep, self.ctx);
        }
    }

    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.funcp.is_none() {
            return;
        }

        let ops = {
            let saved = self.ops;
            self.ops = 0;
            // Simplify the RHS
            let rhsp = ast.op(nodep, 1).expect("assign without rhs");
            self.simplify(ast, rhsp);
            // If the became constant, we can continue substituting it
            let rhsp = ast.op(nodep, 1).expect("assign without rhs");
            let ops = if ast.kind(rhsp) == NodeKind::Const {
                0
            } else {
                self.ops
            };
            self.ops = saved;
            ops
        };

        // Assignment that defines the value, which is either this 'nodep',
        // or None, if the value should not be substituted.
        let get_assignp = |ast: &Ast, refp: NodeId| -> Option<NodeId> {
            // If too complex, don't substitute
            if ops > SUBST_MAX_OPS_SUBST {
                return None;
            }
            let rhsp = ast.op(nodep, 1).expect("assign without rhs");
            // AstCvtPackedToArray can't be anywhere else than on the RHS of assignment
            if ast.kind(rhsp) == NodeKind::CvtPackedToArray {
                return None;
            }
            // If non-const but want const subtitutions only
            let varp = ast.var_ref_data(refp).varp.expect("unlinked VarRef");
            if ast.var_data(varp).subst_const_only && ast.kind(rhsp) != NodeKind::Const {
                return None;
            }
            // Otherwise can substitute based on the assignment
            Some(nodep)
        };

        let lhsp = ast.op(nodep, 2).expect("assign without lhs");
        // If LHS is a whole variable reference, track the whole variable
        if ast.kind(lhsp) == NodeKind::VarRef {
            let a = get_assignp(ast, lhsp);
            let e = self.get_entry(ast, lhsp);
            self.assign_step += 1;
            self.entries[e].assign_whole(a, self.assign_step);
            return;
        }

        // If LHS is a known word reference, track the word
        if ast.kind(lhsp) == NodeKind::WordSel {
            let selp = lhsp;
            let fromp = ast.op(selp, 1).expect("WordSel without fromp");
            if ast.kind(fromp) == NodeKind::VarRef {
                // Simplify the index
                let bitp = ast.op(selp, 2).expect("WordSel without bitp");
                self.simplify(ast, bitp);
                let bitp = ast.op(selp, 2).expect("WordSel without bitp");
                if ast.kind(bitp) == NodeKind::Const {
                    let word = ast.const_data(bitp).num.to_uint();
                    let a = get_assignp(ast, fromp);
                    let e = self.get_entry(ast, fromp);
                    self.assign_step += 1;
                    self.entries[e].assign_word(a, self.assign_step, word);
                    return;
                }
            }
        }

        // Not tracked, iterate LHS to simplify/reset tracking
        ast.accept(self, lhsp);
    }

    fn visit_word_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.funcp.is_none() {
            return;
        }

        // Simplify the index
        let bitp = ast.op(nodep, 2).expect("WordSel without bitp");
        self.simplify(ast, bitp);

        // If this is a known word reference, track/substitute it
        let fromp = ast.op(nodep, 1).expect("WordSel without fromp");
        if ast.kind(fromp) == NodeKind::VarRef {
            let refp = fromp;
            let bitp = ast.op(nodep, 2).expect("WordSel without bitp");
            if ast.kind(bitp) == NodeKind::Const {
                let e = self.get_entry(ast, refp);
                let word = ast.const_data(bitp).num.to_uint();

                // If it's a write, reset tracking as we don't know the assigned value,
                // otherwise we would have picked it up in visit(AstNodeAssign*)
                let access = ast.var_ref_data(refp).access;
                if access.is_write_or_rw() {
                    self.assign_step += 1;
                    self.entries[e].assign_word(None, self.assign_step, word);
                    return;
                }

                // Otherwise it's a read,
                assert!(access.is_read_only(), "Invalid access");

                // If it's a constant pool variable, substiute with the constant word
                let varp = ast.var_ref_data(refp).varp.expect("unlinked VarRef");
                if ast.var_data(varp).const_pool_entry {
                    let constp = op_named(ast, varp, "valuep").expect("const pool var w/o value");
                    assert!(ast.kind(constp) == NodeKind::Const, "VN_AS Const");
                    let value = ast.const_data(constp).num.edata_word(word as i32);
                    let flp = ast.fileline(nodep);
                    self.n_const_words_reinlined += 1;
                    let c = new_const_sized_edata(ast, &mut self.dtt, flp, u64::from(value));
                    self.substitute(ast, nodep, c);
                    return;
                }

                // Substitute other variables if possible
                if Self::is_substitutable(ast, varp) {
                    let substp = {
                        let m = self.entry_map();
                        m.subst_record(ast, &self.entries[e].word_records[word as usize])
                    };
                    if let Some(substp) = substp {
                        self.n_word_substituted += 1;
                        self.substitute(ast, nodep, substp);
                        return;
                    }
                }

                // If not substituted, mark the assignment setting this word as used
                self.entries[e].used_word(word);
                return;
            }
        }

        // If not a known word reference, iterate fromp to simplify/reset tracking
        ast.accept(self, fromp);
    }

    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.funcp.is_none() {
            return;
        }

        let e = self.get_entry(ast, nodep);

        // If it's a write, reset tracking as we don't know the assigned value,
        // otherwise we would have picked it up in visit(AstNodeAssign*)
        let access = ast.var_ref_data(nodep).access;
        if access.is_write_or_rw() {
            self.assign_step += 1;
            self.entries[e].assign_whole(None, self.assign_step);
            return;
        }

        // Otherwise it's a read, substitute it if possible
        assert!(access.is_read_only(), "Invalid access");
        let varp = ast.var_ref_data(nodep).varp.expect("unlinked VarRef");
        if Self::is_substitutable(ast, varp) {
            let substp = {
                let m = self.entry_map();
                m.subst_record(ast, &self.entries[e].whole_record)
            };
            if let Some(substp) = substp {
                // Do not substitute a compound wide expression.
                // The whole point of adding temporaries is to eliminate them.
                if !ast.is_wide(nodep) || ast.kind(substp) == NodeKind::VarRef {
                    self.n_whole_substituted += 1;
                    self.substitute(ast, nodep, substp);
                    return;
                }
            }
        }

        // If not substituted, mark the assignment setting this variable as used
        self.entries[e].used_whole();
    }

    fn visit_node_expr(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.funcp.is_none() {
            return;
        }

        // Count nodes as we descend to track complexity
        self.ops += 1;
        // First iterate children, this can cache child purity
        ast.iterate_children(self, nodep);
        // Do not substitute impure expressions
        if !is_pure(ast, nodep) {
            self.ops = SUBST_MAX_OPS_NA;
        }
    }

    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_const(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate

    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

//######################################################################
// Subst class functions

/// `V3Subst::substituteAll` (V3Subst.cpp:464).
pub fn subst_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // Verilator.cpp:559 gates the call on `v3Global.opt.fSubst()`.
    if !ctx.opts.fopt("subst") {
        return;
    }
    let dtt = dtype_table(ast, netlist);
    let const_eager = ctx.opts.fopt("const-eager");
    let mut v = SubstVisitor {
        ctx,
        dtt,
        entries: Vec::new(),
        index: HashMap::new(),
        ops: 0,
        assign_step: 0,
        funcp: None,
        n_subst: 0,
        n_word_substituted: 0,
        n_whole_substituted: 0,
        n_word_assign_deleted: 0,
        n_whole_assign_deleted: 0,
        n_const_words_reinlined: 0,
        const_eager,
    };
    ast.accept(&mut v, netlist);
    // ~SubstVisitor
    assert!(v.entries.is_empty(), "Should not visit outside functions");
    let s = [
        ("Optimizations, Subst, Substituted temps", v.n_subst),
        (
            "Optimizations, Subst, Constant words reinlined",
            v.n_const_words_reinlined,
        ),
        (
            "Optimizations, Subst, Whole variable assignments deleted",
            v.n_whole_assign_deleted,
        ),
        (
            "Optimizations, Subst, Whole variables substituted",
            v.n_whole_substituted,
        ),
        (
            "Optimizations, Subst, Word assignments deleted",
            v.n_word_assign_deleted,
        ),
        (
            "Optimizations, Subst, Words substituted",
            v.n_word_substituted,
        ),
    ];
    for (name, n) in s {
        ctx.diag.stats.add_sum(name, n as f64);
    }
}
