// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Premit.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Pre-emit fixups: wide expressions get a statement-local temporary (`__Vtemp_N`) assigned
//! just before the statement that uses them, `?:` with a wide result becomes an `if`,
//! over-wide shifts become `Shift*Ovr` nodes (or zero / the replicated MSB), `$display`
//! gets an `FFlush` under `--autoflush`, string `$display` arguments get temporaries, and
//! constant values of 256 bits or more move to the constant pool.
//!
//! C++-emission-motivated: the temporaries for wide values (C++ cannot return a `VlWide` by
//! value from an expression), the `Shift*Ovr` conversion (C++ overshift is undefined
//! behaviour), the string-argument temporaries ("avoid taking address of rvalue"), the enum
//! `$display` temporaries, the `CvtArrayToPacked` lvalue rewrite (`VL_PACK` returns an
//! rvalue), the constant-pool extraction (static const storage), `noSubst`/`STMTTEMP`
//! marking and the autoflush `FFlush`. Nothing in this pass changes four-state semantics.
//!
//! Not ported / approximated:
//! * `V3ConstPool::find` (V3ConstPool.cpp:90-149) is re-implemented here for the DESCOPED
//!   stage only (the only stage Premit runs in): the pool is rebuilt from the constant-pool
//!   package on each call, the per-type `m_nextNumber` counter is derived from the highest
//!   `<Type>_N` already in the package, and "same cType" in `equalValue` is approximated by
//!   equal dtype width and signedness (carc has no `cType` yet).
//! * `VIsCached::clearCacheTree()` (purity caches): `late_util::is_pure` does not cache.
//! * `AstNode::sameGateTree` is approximated by `sameTree` (no gate-mode flag in the shared
//!   `same_tree_iter`); it is only used to compare `$display` file operands.
//! * The `VFormatAttr` enum is a placeholder in carc-ast and the loader does not populate it
//!   for `SFormatArg`, so enum-format arguments are detected by their ASCII code (`E`/`F`).

use std::collections::HashSet;

use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, V3Number, VAccess, VLifetime, VSigning, VVarType, Visitor,
};

use crate::Ctx;
use crate::late_util::{
    dtype_table, is_pure, new_assign, new_if, new_sel, new_var, new_var_ref, op_named,
};
use crate::v3_combine::same_tree_iter;

/// V3Premit.cpp:37 minimum size to extract to static constant.
const STATIC_CONST_MIN_WIDTH: i32 = 256;
const VL_EDATASIZE: i32 = 32;

/// Walk every node below (and including) `root`, not following `root`'s own next: V3Ast
/// `foreach`. Stops early when `f` returns false; returns false in that case (`forall`).
fn forall_node(ast: &Ast, root: NodeId, f: &mut dyn FnMut(&Ast, NodeId) -> bool) -> bool {
    if !f(ast, root) {
        return false;
    }
    for n in 1..=4 {
        let mut cur = ast.op(root, n);
        while let Some(c) = cur {
            if !forall_node(ast, c, f) {
                return false;
            }
            cur = ast.next(c);
        }
    }
    true
}

/// `AstNode::exists`.
pub(crate) fn exists_node(
    ast: &Ast,
    root: NodeId,
    f: &mut dyn FnMut(&Ast, NodeId) -> bool,
) -> bool {
    !forall_node(ast, root, &mut |a, n| !f(a, n))
}

/// `AstVar::scVarRecurse` (V3AstNodes.cpp:4639), as a predicate.
pub(crate) fn sc_var_recurse(ast: &Ast, nodep: NodeId) -> bool {
    match ast.kind(nodep) {
        NodeKind::Var => ast.var_data(nodep).sc,
        NodeKind::VarRef => ast
            .var_ref_data(nodep)
            .varp
            .is_some_and(|v| ast.var_data(v).sc),
        NodeKind::ArraySel => op_named(ast, nodep, "fromp").is_some_and(|f| sc_var_recurse(ast, f)),
        _ => false,
    }
}

/// `AstNodeExpr::isConstantTree` (V3AstNodes.cpp:3098): only Const, NodeCons and NodeConsItem.
fn is_constant_tree(ast: &Ast, nodep: NodeId) -> bool {
    forall_node(ast, nodep, &mut |a, n| {
        let k = a.kind(n);
        k == NodeKind::Const || k.is_node_cons() || k.is_node_cons_item()
    })
}

/// `V3ConstPool::equalValue` (V3ConstPool.cpp:43), cType approximated (see module docs).
fn equal_value(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    if ast.kind(a) != ast.kind(b) {
        return false;
    }
    if ast.width(a) != ast.width(b) || ast.is_signed(a) != ast.is_signed(b) {
        return false;
    }
    if ast.kind(a) == NodeKind::Const {
        return ast.const_data(a).num.is_case_eq(&ast.const_data(b).num);
    }
    same_tree_iter(ast, Some(a), Some(b), true)
}

/// `V3ConstPool::find` (V3ConstPool.cpp:90) for `Stage::DESCOPED`: returns a new READ `VarRef`
/// to the pool entry holding `initp`'s value, creating the entry if needed.
fn const_pool_find(ast: &mut Ast, netlist: NodeId, initp: NodeId) -> NodeId {
    assert!(
        is_constant_tree(ast, initp),
        "Const pool value is not constant"
    );
    let pkgp = ast
        .netlist_data(netlist)
        .const_pool_pkgp
        .expect("netlist has no constant pool package");
    let flp = ast.fileline(initp);
    let dtypep = ast.dtype(initp).expect("const pool value without dtype");
    let type_name = format!("{:?}", ast.kind(initp)).to_uppercase(); // typeName()

    // rebuildCache + insertLazy: look the value up among the existing entries
    let mut found = None;
    let mut next_number = 0u32;
    let prefix = format!("{type_name}_");
    let mut cur = op_named(ast, pkgp, "stmtsp");
    while let Some(n) = cur {
        if ast.kind(n) == NodeKind::Var {
            let d = ast.var_data(n);
            if let Some(num) = d
                .name
                .strip_prefix(&prefix)
                .and_then(|s| s.parse::<u32>().ok())
            {
                next_number = next_number.max(num + 1);
            }
            if found.is_none()
                && d.const_pool_entry
                && op_named(ast, n, "valuep").is_some_and(|v| equal_value(ast, v, initp))
            {
                found = Some(n);
            }
        }
        cur = ast.next(n);
    }
    let varp = match found {
        Some(v) => v,
        None => {
            let name = format!("{type_name}_{next_number}");
            let varp = new_var(ast, flp, VVarType::MODULETEMP, &name, dtypep);
            {
                let d = ast.var_data_mut(varp);
                d.const_pool_entry = true;
                d.lifetime = VLifetime::STATIC_EXPLICIT;
                d.is_const = true;
            }
            let clonep = ast.clone_tree(initp, false);
            let vi = Ast::op_index(NodeKind::Var, "valuep").expect("Var valuep");
            ast.set_op(varp, vi, clonep);
            let si = Ast::op_index(NodeKind::Package, "stmtsp").expect("Package stmtsp");
            ast.add_op(pkgp, si, varp);
            varp
        }
    };
    // DESCOPED: no VarScope needed
    let refp = new_var_ref(ast, flp, varp, VAccess::READ);
    // The entry might have been created with a different, but compatible dtype
    ast.set_dtype(refp, Some(dtypep));
    refp
}

/// V3Premit.cpp:42 `PremitVisitor`.
struct PremitVisitor {
    netlist: NodeId,
    dtt: DTypeTable,
    autoflush: bool,
    /// `AstNodeExpr::user1()`: true if iterated already.
    user1: HashSet<NodeId>,
    // STATE - across all visitors
    extracted_to_const_pool: f64,
    temporary_vars_created: f64,
    // STATE - for current visit position (VL_RESTORER)
    cfuncp: Option<NodeId>,
    tmp_var_cnt: usize,
    stmtp: Option<NodeId>,
    assign_lhs: bool,
    in_cons: bool,
}

/// State saved by `START_STATEMENT_OR_RETURN` (restored by `VL_RESTORER`).
struct StmtSaved {
    assign_lhs: bool,
    stmtp: Option<NodeId>,
}

impl PremitVisitor {
    /// `user1SetOnce()`: returns the old value.
    fn user1_set_once(&mut self, nodep: NodeId) -> bool {
        !self.user1.insert(nodep)
    }

    // V3Premit.cpp:60
    fn needs_temp(&mut self, ast: &Ast, nodep: NodeId) -> bool {
        // Consider adding a temp for this expression.
        if self.stmtp.is_none() {
            return false; // Not under a statement
        }
        if self.user1_set_once(nodep) {
            return false; // Already processed
        }
        if !ast.is_wide(nodep) {
            return false; // Not wide
        }
        if self.assign_lhs {
            return false; // This is an lvalue!
        }
        assert!(
            ast.first_above(nodep)
                .is_none_or(|a| ast.kind(a) != NodeKind::ArraySel),
            "Should have been ignored"
        );
        true
    }

    // V3Premit.cpp:70
    fn check_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.needs_temp(ast, nodep) {
            self.create_temp(ast, nodep);
        }
    }

    // V3Premit.cpp:75
    fn use_const_pool(ast: &Ast, nodep: NodeId) -> bool {
        let mut width: u64 = 0;
        let mut has_data = false;
        let mut has_dynamic = false;
        // Must be a tree of constants (see AstNodeExpr::isConstantTree), which can be emitted
        let emittable = forall_node(ast, nodep, &mut |a, exprp| {
            if a.kind(exprp).is_node_cons() {
                if let Some(sk) = a.dtype(exprp).and_then(|d| a.skip_refp(d)) {
                    has_dynamic |= matches!(
                        a.kind(sk),
                        NodeKind::AssocArrayDType
                            | NodeKind::DynArrayDType
                            | NodeKind::QueueDType
                            | NodeKind::WildcardArrayDType
                    );
                }
                return true;
            }
            if a.kind(exprp) != NodeKind::Const {
                return false;
            }
            width += (a.width_words(exprp) as u64) * (VL_EDATASIZE as u64);
            has_data = true;
            !a.const_data(exprp).num.is_four_state()
        });
        if !emittable {
            return false;
        }
        // Dynamically sized values allocate when built with data, so use the pool for them
        if has_dynamic {
            return has_data;
        }
        width >= STATIC_CONST_MIN_WIDTH as u64
    }

    // V3Premit.cpp:97
    fn is_rhs_of_assign_to_var(&self, ast: &Ast, nodep: NodeId) -> Option<NodeId> {
        // If enclosing statement is an assign
        let assignp = self.stmtp.filter(|s| ast.kind(*s).is_node_assign())?;
        // of which 'nodep' is the RHS of
        if op_named(ast, assignp, "rhsp") != Some(nodep) {
            return None;
        }
        // and the LHS is a simple variable reference
        let lref = op_named(ast, assignp, "lhsp").filter(|l| ast.kind(*l) == NodeKind::VarRef)?;
        let varp = ast.var_ref_data(lref).varp;
        // And the RHS does not use the same variable
        if exists_node(ast, nodep, &mut |a, n| {
            a.kind(n) == NodeKind::VarRef && a.var_ref_data(n).varp == varp
        }) {
            return None;
        }
        // Then return the LHS reference
        Some(lref)
    }

    // V3Premit.cpp:116 Create a new temporary that can hold the value of the given expression
    fn new_tmp_for(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        let flp = ast.fileline(nodep);
        self.tmp_var_cnt += 1;
        let name = format!("__Vtemp_{}", self.tmp_var_cnt);
        let dtp = ast.dtype(nodep).expect("temp for node without dtype");
        let varp = new_var(ast, flp, VVarType::STMTTEMP, &name, dtp);
        {
            let d = ast.var_data_mut(varp);
            d.func_local = true;
            d.no_reset = true;
        }
        let cfuncp = self.cfuncp.expect("temporary outside CFunc");
        let vi = Ast::op_index(NodeKind::CFunc, "varsp").expect("CFunc varsp");
        ast.add_op(cfuncp, vi, varp);
        self.temporary_vars_created += 1.0;
        varp
    }

    // V3Premit.cpp:127
    fn create_temp(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        let stmtp = self
            .stmtp
            .expect("Attempting to create temporary with no insertion point");
        let (_, relinker) = ast.unlink_fr_back(nodep);
        let flp = ast.fileline(nodep);

        let varp;
        if Self::use_const_pool(ast, nodep) {
            // Extract into constant pool.
            let refp = const_pool_find(ast, self.netlist, nodep);
            varp = ast.var_ref_data(refp).varp.expect("pool ref without var");
            ast.delete_tree(nodep);
            self.extracted_to_const_pool += 1.0;
            // Replace node with reference to the constant pool entry
            relinker.relink(ast, refp);
        } else {
            // Keep as local temporary.
            varp = self.new_tmp_for(ast, nodep);
            // Assignment to put before the referencing statement
            let refp = new_var_ref(ast, flp, varp, VAccess::WRITE);
            let assignp = new_assign(ast, flp, refp, nodep);
            // Insert before the statement
            ast.add_here_this_as_next(stmtp, assignp);
            // Replace node with VarRef to new Var
            let rd = new_var_ref(ast, flp, varp, VAccess::READ);
            relinker.relink(ast, rd);
        }
        // Return the temporary variable
        varp
    }

    // V3Premit.cpp:161
    fn replace_with_ovr_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        let flp = ast.fileline(nodep);
        let lhsp = ast.unlink_fr_back_nolink(op_named(ast, nodep, "lhsp").unwrap());
        let rhsp = ast.unlink_fr_back_nolink(op_named(ast, nodep, "rhsp").unwrap());
        let kind = match ast.kind(nodep) {
            NodeKind::ShiftL => NodeKind::ShiftLOvr,
            NodeKind::ShiftR => NodeKind::ShiftROvr,
            _ => NodeKind::ShiftRSOvr,
        };
        let newp = ast.new_node(kind, flp);
        ast.set_op1p(newp, lhsp);
        ast.set_op2p(newp, rhsp);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    // V3Premit.cpp:177
    fn visit_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(
            matches!(
                ast.kind(nodep),
                NodeKind::ShiftL | NodeKind::ShiftR | NodeKind::ShiftRS
            ),
            "Bad case"
        );
        // Shift larger than the width of the type (overshift) is undefined behavour in C++
        // (in practice will shift by the wrapped shift amount). These are required to go to
        // zero/msbs, so replacing them here.
        let flp = ast.fileline(nodep);
        let rhs = op_named(ast, nodep, "rhsp").unwrap();
        if ast.kind(rhs) == NodeKind::Const {
            // Shift amount known to be constant. If oversized shift, replace with zero/msbs.
            // Otherwise we can leave the original shifts which have better constant folding
            // than the *Ovr versions.
            let is_oversized = {
                let num = &ast.const_data(rhs).num;
                num.most_set_bit_p1() > 32 || num.to_uint() >= (ast.width(nodep) as u32)
            };
            if is_oversized {
                // If signed shift, replace with replicated MSB
                if ast.kind(nodep) == NodeKind::ShiftRS {
                    let lhsp = ast.unlink_fr_back_nolink(op_named(ast, nodep, "lhsp").unwrap());
                    let lw = ast.width_min(lhsp);
                    let msbp = new_sel(ast, &mut self.dtt, flp, lhsp, lw - 1, 1);
                    let w = ast.width(nodep);
                    let extp = ast.new_node(NodeKind::ExtendS, flp);
                    ast.set_op1p(extp, msbp);
                    // dtypeSetBitOrLogicSized(width, UNSIGNED, lhsp->isFourstateOrNoDtype())
                    let four = ast.dtype(msbp).is_none_or(|d| ast.is_fourstate_dtype(d));
                    let dt = if four {
                        self.dtt.find_logic(ast, flp, w, w, VSigning::UNSIGNED)
                    } else {
                        self.dtt.find_bit(ast, flp, w, w, VSigning::UNSIGNED)
                    };
                    ast.set_dtype(extp, Some(dt));
                    ast.replace_with_keep_dtype(nodep, extp);
                    ast.push_deletep(nodep);
                    return;
                }
                // Unsigned. If pure, replace with zero
                if is_pure(ast, op_named(ast, nodep, "lhsp").unwrap()) {
                    let ndt = ast.dtype(nodep).expect("shift without dtype");
                    // new AstConst{flp, DTyped{}, dtypep}: zero value of the node's dtype
                    let c = ast.new_node(NodeKind::Const, flp);
                    ast.const_data_mut(c).num = V3Number::new(ast.width(ndt));
                    ast.set_dtype(c, Some(ndt));
                    ast.replace_with_keep_dtype(nodep, c);
                    ast.push_deletep(nodep);
                    return;
                }
                // Impure. Keep shift
                if !ast.is_wide(nodep) {
                    self.replace_with_ovr_shift(ast, nodep);
                    return;
                }
            }
        } else {
            // Shift amount not known at compile time. Convert to *Ovr version. Don't need to do
            // if it would use a wide operation which works correctly at runtime, of if the max
            // value of the shift amount is less than the with of the shifted value.
            if !ast.is_wide(nodep) && ((ast.width(nodep) as i64) < (1i64 << ast.width_min(rhs))) {
                self.replace_with_ovr_shift(ast, nodep);
                return;
            }
        }
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }

    // V3Premit.cpp:227
    fn rhs_reads_lhs(ast: &Ast, nodep: NodeId) -> bool {
        let mut user3: HashSet<NodeId> = HashSet::new();
        let lhsp = op_named(ast, nodep, "lhsp").unwrap();
        forall_node(ast, lhsp, &mut |a, n| {
            if a.kind(n) == NodeKind::VarRef {
                let d = a.var_ref_data(n);
                if d.access.is_write_or_rw() {
                    if let Some(v) = d.varp {
                        user3.insert(v);
                    }
                }
            }
            true
        });
        let rhsp = op_named(ast, nodep, "rhsp").unwrap();
        exists_node(ast, rhsp, &mut |a, n| {
            a.kind(n) == NodeKind::VarRef && {
                let d = a.var_ref_data(n);
                d.access.is_read_only() && d.varp.is_some_and(|v| user3.contains(&v))
            }
        })
    }

    /// `START_STATEMENT_OR_RETURN`; `None` means the macro returned.
    fn start_statement(&mut self, stmtp: NodeId) -> Option<StmtSaved> {
        self.cfuncp?;
        if self.user1_set_once(stmtp) {
            return None;
        }
        let saved = StmtSaved {
            assign_lhs: self.assign_lhs,
            stmtp: self.stmtp,
        };
        self.assign_lhs = false;
        self.stmtp = Some(stmtp);
        Some(saved)
    }

    fn end_statement(&mut self, saved: StmtSaved) {
        self.assign_lhs = saved.assign_lhs;
        self.stmtp = saved.stmtp;
    }

    /// Body of `visit(AstNodeAssign*)` after the macro (early returns are plain returns).
    fn assign_body(&mut self, ast: &mut Ast, nodep: NodeId) {
        let lhs0 = op_named(ast, nodep, "lhsp").unwrap();
        if ast.kind(lhs0) == NodeKind::CvtArrayToPacked {
            // AstCvtArrayToPacked is converted to VL_PACK, which returns rvalue,
            // so it shouldn't be on the LHS. It is now replaced with unpacking of RHS.
            let packedp = lhs0;
            let from = op_named(ast, packedp, "fromp").unwrap();
            let expr_lhsp = ast.unlink_fr_back_nolink(from);
            ast.replace_with(packedp, expr_lhsp);
            ast.push_deletep(packedp);
            let rhsp = ast.unlink_fr_back_nolink(op_named(ast, nodep, "rhsp").unwrap());
            let rfl = ast.fileline(rhsp);
            let cvt = ast.new_node(NodeKind::CvtPackedToArray, rfl);
            ast.set_op1p(cvt, rhsp);
            ast.dtype_from(cvt, expr_lhsp);
            let ri = Ast::op_index(ast.kind(nodep), "rhsp").unwrap();
            ast.set_op(nodep, ri, cvt);
            ast.dtype_from(nodep, expr_lhsp);
        }
        // Direct assignment to a simple variable
        let lhsp = op_named(ast, nodep, "lhsp").unwrap();
        if ast.kind(lhsp) == NodeKind::VarRef && !sc_var_recurse(ast, lhsp) {
            let rhsp = op_named(ast, nodep, "rhsp").unwrap();
            // Rhs is already a var ref, so nothing to do
            if ast.kind(rhsp) == NodeKind::VarRef && !sc_var_recurse(ast, rhsp) {
                return;
            }
            if ast.kind(rhsp) == NodeKind::Cond {
                // Do replace Cond on RHS, even if a simple assignment
            } else if ast.kind(rhsp) != NodeKind::Const {
                // Don't replace the rhs, it's already a simple assignment
                self.user1.insert(rhsp);
            } else if ast.width_words(rhsp) * VL_EDATASIZE < STATIC_CONST_MIN_WIDTH {
                // It's a small constant, so nothing to do, otherwise will be put to const pool
                return;
            }
        }

        // If the RHS reads the LHS, we need a temporary unless the update is atomic
        let lhsp = op_named(ast, nodep, "lhsp").unwrap();
        let is_atomic = ast.kind(lhsp) == NodeKind::VarRef && !ast.is_wide(lhsp);
        if !is_atomic && Self::rhs_reads_lhs(ast, nodep) {
            let r = op_named(ast, nodep, "rhsp").unwrap();
            self.create_temp(ast, r);
        } else if let Some(r) = op_named(ast, nodep, "rhsp") {
            ast.iterate_and_next(self, r);
        }

        self.assign_lhs = true; // Restored by end_statement
        if let Some(l) = op_named(ast, nodep, "lhsp") {
            ast.iterate_and_next(self, l);
        }

        // It's possible we end up with an 'a' = 'a' after expanding an AstCond
        let rhs = op_named(ast, nodep, "rhsp");
        let lhs = op_named(ast, nodep, "lhsp");
        if let (Some(r), Some(l)) = (rhs, lhs) {
            if ast.kind(r) == NodeKind::VarRef
                && ast.kind(l) == NodeKind::VarRef
                && ast.var_ref_data(l).varp == ast.var_ref_data(r).varp
            {
                let u = ast.unlink_fr_back_nolink(nodep);
                ast.push_deletep(u);
            }
        }
    }
}

impl Visitor for PremitVisitor {
    // V3Premit.cpp:238
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(self.cfuncp.is_none(), "Should not nest");
        let old_cfuncp = self.cfuncp;
        let old_cnt = self.tmp_var_cnt;
        self.cfuncp = Some(nodep);
        self.tmp_var_cnt = 0;
        ast.iterate_children(self, nodep);
        self.cfuncp = old_cfuncp;
        self.tmp_var_cnt = old_cnt;
    }

    // VISITORS - Statements
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(saved) = self.start_statement(nodep) else {
            return;
        };
        self.assign_body(ast, nodep);
        self.end_statement(saved);
    }

    fn visit_display(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(saved) = self.start_statement(nodep) else {
            return;
        };
        ast.iterate_children(self, nodep);
        if self.autoflush {
            let mut searchp = ast.next(nodep);
            while let Some(s) = searchp {
                if ast.kind(s) == NodeKind::Comment {
                    searchp = ast.next(s);
                } else {
                    break;
                }
            }
            let filep = op_named(ast, nodep, "filep");
            let same_next = match searchp {
                Some(s) if ast.kind(s) == NodeKind::Display => {
                    let f2 = op_named(ast, s, "filep");
                    // nodep->filep()->sameGateTree(...) (approximated by sameTree; two null
                    // filep compare equal, as sameTreeIter(nullptr, nullptr) does)
                    same_tree_iter(ast, filep, f2, true)
                }
                _ => false,
            };
            if !same_next {
                // There's another display next; we can just wait to flush -- otherwise flush
                let fl = ast.fileline(nodep);
                let ff = ast.new_node(NodeKind::FFlush, fl);
                if let Some(f) = filep {
                    let c = ast.clone_tree(f, false);
                    ast.set_op1p(ff, c);
                }
                ast.add_next_here(nodep, ff);
            }
        }
        self.end_statement(saved);
    }

    fn visit_write_mem(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Task lowering and scheduling put every memory dump inside a C++ function.
        assert!(self.cfuncp.is_some(), "Memory dump not under CFunc");
        let Some(saved) = self.start_statement(nodep) else {
            return;
        };
        ast.iterate_children(self, nodep);
        // Memory dumps take an address, so force-aware reads need stable storage.
        // Keep temporaries created here or while visiting a wide memory expression.
        let memp = op_named(ast, nodep, "memp").unwrap();
        if ast.kind(memp) == NodeKind::VarRef {
            if let Some(v) = ast.var_ref_data(memp).varp {
                ast.var_data_mut(v).no_subst = true;
            }
        } else {
            let v = self.create_temp(ast, memp);
            ast.var_data_mut(v).no_subst = true;
        }
        self.end_statement(saved);
    }

    fn visit_node_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(saved) = self.start_statement(nodep) else {
            return;
        };
        ast.iterate_children(self, nodep);
        self.end_statement(saved);
    }

    // VISITORS - Expressions
    fn visit_shift_l(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_shift(ast, nodep);
    }
    fn visit_shift_r(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_shift(ast, nodep);
    }
    fn visit_shift_rs(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_shift(ast, nodep);
    }

    fn visit_const(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.check_node(ast, nodep);
    }
    // Operators
    fn visit_node_termop(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.check_node(ast, nodep);
    }
    fn visit_node_uniop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_node_biop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_rand(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_rand_rng(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_c_expr_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_c_method_hard(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_cvt_array_to_packed(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_cvt_packed_to_array(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
        let backp = ast.back(nodep);
        if !backp.is_some_and(|b| ast.kind(b).is_node_assign()) {
            self.create_temp(ast, nodep);
        }
    }
    fn visit_cvt_unpack_to_queue(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_node(ast, nodep);
    }
    fn visit_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(f) = op_named(ast, nodep, "fromp") {
            ast.iterate_and_next(self, f);
        }
        {
            // Only the 'from' is part of the assignment LHS
            let old = self.assign_lhs;
            self.assign_lhs = false;
            if let Some(l) = op_named(ast, nodep, "lsbp") {
                ast.iterate_and_next(self, l);
            }
            self.assign_lhs = old;
            // AstSel::widthp() must remain a constant, so not iterating
        }
        self.check_node(ast, nodep);
    }
    fn visit_array_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(f) = op_named(ast, nodep, "fromp") {
            ast.iterate_and_next(self, f);
        }
        {
            // Only the 'from' is part of the assignment LHS
            let old = self.assign_lhs;
            self.assign_lhs = false;
            if let Some(b) = op_named(ast, nodep, "bitp") {
                ast.iterate_and_next(self, b);
            }
            self.assign_lhs = old;
        }
        // ArraySel are just pointer arithmetic and should never be replaced
    }
    fn visit_assoc_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(f) = op_named(ast, nodep, "fromp") {
            ast.iterate_and_next(self, f);
        }
        {
            // Only the 'from' is part of the assignment LHS
            let old = self.assign_lhs;
            self.assign_lhs = false;
            if let Some(b) = op_named(ast, nodep, "bitp") {
                ast.iterate_and_next(self, b);
            }
            self.assign_lhs = old;
        }
        self.check_node(ast, nodep);
    }
    fn visit_node_cons(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Only lift whole values, as editing the parts of a constant would make it non-constant
        if !self.in_cons && is_constant_tree(ast, nodep) {
            if self.stmtp.is_some() && Self::use_const_pool(ast, nodep) {
                let refp = const_pool_find(ast, self.netlist, nodep);
                ast.replace_with(nodep, refp);
                ast.push_deletep(nodep);
                self.extracted_to_const_pool += 1.0;
            }
            return;
        }
        let old = self.in_cons;
        self.in_cons = true;
        ast.iterate_children(self, nodep);
        self.in_cons = old;
    }
    // Const associative array keys are emitted as initializers, so need no temporary
    fn visit_cons_assoc_item(&mut self, ast: &mut Ast, nodep: NodeId) {
        let keyp = op_named(ast, nodep, "keyp").unwrap();
        if ast.kind(keyp) != NodeKind::Const {
            ast.accept(self, keyp);
        }
        let valuep = op_named(ast, nodep, "valuep").unwrap();
        ast.accept(self, valuep);
    }
    fn visit_match_masked(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if !self.user1_set_once(nodep) {
            // Don't want this replicated by V3Expand
            let varp = self.create_temp(ast, nodep);
            ast.var_data_mut(varp).no_subst = true; // Do not re-inline in V3Subst
        }
    }
    fn visit_cond(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Convert AstCond to AstIf in order to avoid evaluating
        // sub-expressions in both branches unconditionally.
        if self.needs_temp(ast, nodep) {
            // Check if LHS variable could be used directly
            let lref = self.is_rhs_of_assign_to_var(ast, nodep);
            // If not, create a new temporary variable
            let varp = match lref {
                Some(l) => ast.var_ref_data(l).varp.unwrap(),
                None => self.new_tmp_for(ast, nodep),
            };
            // Can't substitute across basic blocks
            ast.var_data_mut(varp).no_subst = true;

            let flp = ast.fileline(nodep);
            // Create 'then' assignment
            let then_ref = new_var_ref(ast, flp, varp, VAccess::WRITE);
            if let Some(l) = lref {
                let sp = ast.var_ref_data(l).self_pointer.clone();
                ast.var_ref_data_mut(then_ref).self_pointer = sp;
            }
            let then_expr = ast.unlink_fr_back_nolink(op_named(ast, nodep, "thenp").unwrap());
            let then_assp = new_assign(ast, flp, then_ref, then_expr);
            // Create 'else' assignment
            let else_ref = new_var_ref(ast, flp, varp, VAccess::WRITE);
            if let Some(l) = lref {
                let sp = ast.var_ref_data(l).self_pointer.clone();
                ast.var_ref_data_mut(else_ref).self_pointer = sp;
            }
            let else_expr = ast.unlink_fr_back_nolink(op_named(ast, nodep, "elsep").unwrap());
            let else_assp = new_assign(ast, flp, else_ref, else_expr);
            // Create 'if' and insert it before the statement
            let condp = ast.unlink_fr_back_nolink(op_named(ast, nodep, "condp").unwrap());
            let ifp = new_if(ast, flp, condp, Some(then_assp), Some(else_assp));
            let stmtp = self.stmtp.unwrap();
            ast.add_here_this_as_next(stmtp, ifp);
            // Replace the AstCond with the result variable
            let rd = new_var_ref(ast, flp, varp, VAccess::READ);
            ast.replace_with(nodep, rd);
            ast.push_deletep(nodep);
            // Splitting to multiple statements can change purity: VIsCached::clearCacheTree()
            // (is_pure does not cache, nothing to clear)
            // Iterate the resulting assignments
            ast.accept(self, ifp);
            return;
        }
        ast.iterate_children(self, nodep);
    }
    fn visit_s_format_f(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // Any strings sent to a display must be var of string data type,
        // to avoid passing a pointer to a temporary.
        let is_enum = |ast: &Ast, fargp: NodeId| {
            matches!(ast.s_format_arg_data(fargp).format_attr.0, 0x45 | 0x46) // 'E' | 'F'
        };
        let mut exprsp = op_named(ast, nodep, "exprsp");
        if ast.s_format_f_data(nodep).expr_format {
            exprsp = exprsp.and_then(|e| ast.next(e));
            let mut argp = exprsp;
            while let Some(a) = argp {
                if ast.kind(a) == NodeKind::SFormatArg && is_enum(ast, a) {
                    // Evaluate the format before materializing enum arguments.
                    let head = op_named(ast, nodep, "exprsp").unwrap();
                    let varp = self.create_temp(ast, head);
                    ast.var_data_mut(varp).no_subst = true;
                    break;
                }
                argp = ast.next(a);
            }
        }
        let mut argp = exprsp;
        while let Some(a) = argp {
            let nextp = ast.next(a);
            let is_farg = ast.kind(a) == NodeKind::SFormatArg;
            let subargp = if is_farg {
                op_named(ast, a, "exprp").unwrap()
            } else {
                a
            };
            if is_farg && is_enum(ast, a) {
                // The name lookup must see the same value as the numeric argument.
                let value_var = self.create_temp(ast, subargp);
                ast.var_data_mut(value_var).no_subst = true;
                let namep = op_named(ast, a, "namep");
                if !namep.is_some_and(|n| ast.kind(n) == NodeKind::VarRef) {
                    let n = namep.expect("enum SFormatArg without name");
                    let name_var = self.create_temp(ast, n);
                    ast.var_data_mut(name_var).no_subst = true;
                }
                argp = nextp;
                continue;
            }
            // Must avoid taking address of rvalue, so even Const needs a temp
            if ast.is_string(subargp) && ast.kind(subargp) != NodeKind::VarRef {
                let varp = self.create_temp(ast, subargp);
                // Do not remove VarRefs to this in V3Const
                ast.var_data_mut(varp).no_subst = true;
            }
            argp = nextp;
        }
    }

    //--------------------
    // Default: Just iterate
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Don't hit varrefs under vars
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// V3Premit.cpp:539 `V3Premit::premitAll`.
pub fn premit_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = PremitVisitor {
        netlist,
        dtt: dtype_table(ast, netlist),
        autoflush: ctx.opts.flag("autoflush"),
        user1: HashSet::new(),
        extracted_to_const_pool: 0.0,
        temporary_vars_created: 0.0,
        cfuncp: None,
        tmp_var_cnt: 0,
        stmtp: None,
        assign_lhs: false,
        in_cons: false,
    };
    ast.iterate_children(&mut v, netlist);
    ast.do_deletes();
    // ~PremitVisitor
    ctx.diag.stats.add_sum(
        "Optimizations, Prelim extracted value to ConstPool",
        v.extracted_to_const_pool,
    );
    ctx.diag.stats.add_sum(
        "Optimizations, Prelim temporary variables created",
        v.temporary_vars_created,
    );
}
