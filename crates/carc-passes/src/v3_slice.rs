//! Port of V3Slice.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Expands unpacked-array assignments, `==`/`!=` comparisons and bare `SliceSel`s into
//! per-element operations. Ported: all of `SliceVisitor` and `V3Slice::sliceAll`
//! (V3Slice.cpp:46-323).
//!
//! Differences: `cloneTree(false, needPure)` is `Ast::clone_tree` (the purity assertion of
//! `cloneTreePure` is omitted); `prettyTypeName()` is the upper-cased kind name; the
//! `didWidth(true)` / `protect(false)` flags of the new `AstCMethodHard` for a bare `SliceSel`
//! are not modelled by `carc-ast`.

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, UserGuard, VCMethod, VNumRange, Visitor};
use carc_util::{FileLineId, Severity};

use crate::Ctx;
use crate::astutil::{add_child, child, exists};
use crate::v3_inst::is_reverse_of;

struct SliceVisitor<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,
    // NODE STATE
    //  AstNodeAssign::user1()      -> bool.  True if find is complete
    //  AstNodeUniop::user1()       -> bool.  True if find is complete
    user1: UserGuard<1, bool>,

    // STATE - across all visitors
    stat_assigns: f64,
    stat_slice_element_skips: f64,

    // STATE - for current visit position (use VL_RESTORER)
    /// Assignment we are under
    assignp: Option<NodeId>,
    /// True if the current assign already has an error
    assign_error: bool,
    /// Allow ConsArray children
    ok_cons_array: bool,
}

/// `AstNodeArrayDType::rangep()->ascending()`.
fn array_ascending(ast: &Ast, d: NodeId) -> bool {
    let r = child(ast, d, "rangep").expect("rangep");
    let l = ast.const_i32(ast.op(r, 1).expect("left"));
    let rr = ast.const_i32(ast.op(r, 2).expect("right"));
    l < rr
}

fn type_name(ast: &Ast, id: NodeId) -> String {
    format!("{:?}", ast.kind(id)).to_uppercase()
}

impl SliceVisitor<'_> {
    fn err(&mut self, ast: &Ast, nodep: NodeId, msg: &str) {
        let fl = ast.fileline(nodep);
        self.ctx.diag.emit(Severity::Error, None, fl, msg);
    }

    /// `new AstEq/AstNeq/AstLogAnd/AstLogOr{fl, l, r}`: `dtypeSetBitOrLogic(isFourstateOrNoDtype)`;
    /// `AstEqCase/AstNeqCase`: `dtypeSetBit()`.
    fn new_biop(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let four = ast.is_fourstate_or_no_dtype2(l, r);
        let id = ast.new_node(kind, fl);
        ast.set_op(id, 1, l);
        ast.set_op(id, 2, r);
        let d = if matches!(kind, NodeKind::EqCase | NodeKind::NeqCase) || !four {
            self.dt.find_bit_default(ast, fl)
        } else {
            self.dt.find_logic_default(ast, fl)
        };
        ast.set_dtype(id, Some(d));
        id
    }

    /// `new AstArraySel{fl, fromp, bit}` (V3AstNodeExpr.h:4879).
    fn new_array_sel(&mut self, ast: &mut Ast, fl: FileLineId, fromp: NodeId, bit: i32) -> NodeId {
        let bitp = ast.new_const_u32(&mut self.dt, fl, bit as u32);
        let id = ast.new_node(NodeKind::ArraySel, fl);
        // init(fromp)
        let fdt = ast.dtype(fromp).map(|d| ast.skip_refp(d));
        ast.set_op(id, 1, fromp);
        ast.set_op(id, 2, bitp);
        if let Some(fdt) = fdt
            && matches!(
                ast.kind(fdt),
                NodeKind::PackArrayDType | NodeKind::UnpackArrayDType
            )
        {
            let sub = ast.sub_dtypep(fdt);
            ast.set_dtype(id, sub);
        }
        id
    }

    // V3Slice.cpp:57
    fn clone_and_sel(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        mut elements: u64,
        mut elem_idx: u64,
        need_pure: bool,
    ) -> NodeId {
        let _ = need_pure;
        // Insert an ArraySel, except for a few special cases
        let arrayp = ast
            .dtype(nodep)
            .map(|d| ast.skip_refp(d))
            .filter(|&d| ast.kind(d) == NodeKind::UnpackArrayDType);
        let Some(arrayp) = arrayp else {
            // V3Width should have complained, but...
            if !self.assign_error {
                let msg = format!(
                    "{} is not an unpacked array, but is in an unpacked array context",
                    type_name(ast, nodep)
                );
                self.err(ast, nodep, &msg);
            }
            self.assign_error = true;
            // Likely will cause downstream errors
            return ast.clone_tree(nodep, false);
        };
        if ast.elements_const(arrayp) as u64 != elements {
            if !self.assign_error {
                let msg = format!(
                    "Slices of arrays in assignments have different unpacked dimensions, \
                     {elements} versus {}",
                    ast.elements_const(arrayp)
                );
                self.err(ast, nodep, &msg);
            }
            self.assign_error = true;
            elements = 1;
            elem_idx = 0;
        }
        let fl = ast.fileline(nodep);
        let newp;
        match ast.kind(nodep) {
            NodeKind::ConsArray => {
                let index = if array_ascending(ast, arrayp) {
                    elem_idx
                } else {
                    elements - 1 - elem_idx
                };
                let item = *ast
                    .cons_array_data(nodep)
                    .itemps
                    .get(&index)
                    .expect("ConsArray element");
                let valuep = ast.op(item, 1).expect("valuep");
                newp = ast.clone_tree(valuep, false);
            }
            NodeKind::CvtUnpackToUnpack => {
                // The element in the same left-to-right position of the source
                let fromp = ast.op(nodep, 1).expect("fromp");
                let elemp = self.clone_and_sel(ast, fromp, elements, elem_idx, need_pure);
                let sub_dtypep = ast.sub_dtypep(arrayp).expect("subDTypep");
                let sub_arrayp = Some(ast.skip_refp(sub_dtypep))
                    .filter(|&d| ast.kind(d) == NodeKind::UnpackArrayDType);
                let reverse = match sub_arrayp {
                    Some(s) => {
                        let edt = ast.dtype(elemp).expect("dtype");
                        is_reverse_of(ast, s, edt)
                    }
                    None => false,
                };
                if !reverse {
                    return elemp;
                }
                let cv = ast.new_node(NodeKind::CvtUnpackToUnpack, fl);
                ast.set_op(cv, 1, elemp);
                ast.set_dtype(cv, Some(sub_dtypep));
                return cv;
            }
            NodeKind::Cond => {
                let c = ast.op(nodep, 1).expect("condp");
                let t = ast.op(nodep, 2).expect("thenp");
                let e = ast.op(nodep, 3).expect("elsep");
                let cc = ast.clone_tree(c, false);
                let tt = self.clone_and_sel(ast, t, elements, elem_idx, need_pure);
                let ee = self.clone_and_sel(ast, e, elements, elem_idx, need_pure);
                let id = ast.new_node(NodeKind::Cond, fl);
                ast.set_op(id, 1, cc);
                ast.set_op(id, 2, tt);
                ast.set_op(id, 3, ee);
                ast.dtype_from(id, tt);
                return id;
            }
            NodeKind::SliceSel => {
                let decl: VNumRange = ast.slice_sel_data(nodep).decl_range;
                let le_offset = decl.lo()
                    + if !decl.ascending() {
                        decl.elements() as i64 - 1 - elem_idx as i64
                    } else {
                        elem_idx as i64
                    } as i32;
                let fromp = ast.op(nodep, 1).expect("fromp");
                let fc = ast.clone_tree(fromp, false);
                newp = self.new_array_sel(ast, fl, fc, le_offset);
            }
            NodeKind::Sampled => {
                let exprp = ast.op(nodep, 1).expect("exprp");
                let selp = self.clone_and_sel(ast, exprp, elements, elem_idx, need_pure);
                let internal = ast.sampled_data(nodep).internal;
                let id = ast.new_node(NodeKind::Sampled, fl);
                ast.set_op(id, 1, selp);
                ast.dtype_from(id, selp);
                ast.sampled_data_mut(id).internal = internal;
                return id;
            }
            NodeKind::ExprStmt => {
                let resultp = ast.op(nodep, 2).expect("resultp");
                let result_selp = self.clone_and_sel(ast, resultp, elements, elem_idx, need_pure);
                if let Some(stmtsp) = ast.op(nodep, 1) {
                    let stmts = ast.unlink_fr_back_with_next(stmtsp);
                    let id = ast.new_node(NodeKind::ExprStmt, fl);
                    ast.add_op1p(id, stmts);
                    ast.set_op(id, 2, result_selp);
                    ast.dtype_from(id, result_selp);
                    return id;
                }
                return result_selp;
            }
            // NodeVarRef, NodeSel, CMethodHard, MemberSel, StructSel
            NodeKind::VarRef
            | NodeKind::VarXRef
            | NodeKind::ArraySel
            | NodeKind::AssocSel
            | NodeKind::WildcardSel
            | NodeKind::WordSel
            | NodeKind::CMethodHard
            | NodeKind::MemberSel
            | NodeKind::StructSel => {
                let le_offset = if !array_ascending(ast, arrayp) {
                    ast.elements_const(arrayp) as i64 - 1 - elem_idx as i64
                } else {
                    elem_idx as i64
                } as i32;
                let c = ast.clone_tree(nodep, false);
                newp = self.new_array_sel(ast, fl, c, le_offset);
            }
            _ => {
                if !self.assign_error {
                    let msg = format!(
                        "{} unexpected in assignment to unpacked array",
                        type_name(ast, nodep)
                    );
                    self.err(ast, nodep, &msg);
                }
                self.assign_error = true;
                // Likely will cause downstream errors
                newp = ast.clone_tree(nodep, false);
            }
        }
        newp
    }

    // V3Slice.cpp:157
    fn assign_optimize(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Return true if did optimization
        let lhsp = ast.op(nodep, 2).expect("lhsp");
        let rhsp = ast.op(nodep, 1).expect("rhsp");
        let dtp = ast.skip_refp(ast.dtype(lhsp).expect("dtype"));
        if ast.kind(dtp) != NodeKind::UnpackArrayDType {
            return false;
        }
        let arrayp = dtp;
        if ast.kind(rhsp) == NodeKind::CvtPackedToArray {
            return false;
        }
        if ast.kind(rhsp) == NodeKind::CReset {
            return false;
        }

        // Any isSc variables must be expanded regardless of --fno-slice
        let has_sc = exists(ast, nodep, &mut |ast, n| {
            ast.kind(n) == NodeKind::VarRef
                && ast.var_ref_data(n).varp.is_some_and(|v| ast.var_data(v).sc)
        });
        if !has_sc && !self.ctx.opts.fopt("slice") {
            self.ok_cons_array = true; // VL_RESTORER in visit(AstNodeAssign)
            return false;
        }

        // Skip optimization if array is too large
        let elements = ast.elements_const(arrayp);
        let element_limit = self.ctx.opts.int("fslice-element-limit");
        if elements as i64 > element_limit && element_limit > 0 {
            self.stat_slice_element_skips += 1.0;
            self.ok_cons_array = true; // VL_RESTORER in visit(AstNodeAssign)
            return false;
        }

        // Skip if this is a simple a = b assignment of identical arrays
        if ast.kind(lhsp) == NodeKind::VarRef && ast.kind(rhsp) == NodeKind::VarRef {
            let ldt = ast.skip_refp(ast.dtype(lhsp).expect("dtype"));
            let rdt = ast.skip_refp(ast.dtype(rhsp).expect("dtype"));
            if !has_sc && ast.same_tree(ldt, rdt) {
                self.ok_cons_array = true; // VL_RESTORER in visit(AstNodeAssign)
                return false;
            }
        }

        self.stat_assigns += 1.0;

        // Left and right could have different ascending/descending range,
        // but #elements is common and all variables are realigned to start at zero
        // Assign of an ascending range slice to a descending range one must reverse
        // the elements
        let kind = ast.kind(nodep);
        let fl = ast.fileline(nodep);
        let mut newlistp: Option<NodeId> = None;
        for elem_idx in 0..elements as u64 {
            // Original node is replaced, so it is safe to copy it one time even if it is impure.
            let l = self.clone_and_sel(ast, lhsp, elements as u64, elem_idx, elem_idx != 0);
            let r = self.clone_and_sel(ast, rhsp, elements as u64, elem_idx, elem_idx != 0);
            let newp = ast.new_node_assign(kind, fl, l, r);
            newlistp = Some(ast.add_next(newlistp, newp));
        }
        let newlistp = newlistp.expect("unpacked array with empty indices range");
        ast.replace_with(nodep, newlistp);
        ast.delete_tree(nodep);
        // Normal edit iterator will now iterate on all of the expansion assignments
        // This will potentially call this function again to resolve next level of slicing
        true
    }

    // V3Slice.cpp:261
    fn expand_bi_op(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.user1.get(nodep) {
            return; // Process once
        }
        self.user1.set(nodep, true);
        let mut nodep = nodep;

        // Only expand if lhs is an unpacked array (we assume type checks already passed)
        let lhsp = ast.op(nodep, 1).expect("lhsp");
        let rhsp = ast.op(nodep, 2).expect("rhsp");
        let from_dtp = ast.skip_refp(ast.dtype(lhsp).expect("dtype"));
        if ast.kind(from_dtp) == NodeKind::UnpackArrayDType {
            let kind = ast.kind(nodep);
            let fl = ast.fileline(nodep);
            let mut logp: Option<NodeId> = None;
            let elements = ast.elements_const(from_dtp);
            for elem_idx in 0..elements as u64 {
                // EQ(a,b) -> LOGAND(EQ(ARRAYSEL(a,0), ARRAYSEL(b,0)), ...[1])
                // Original node is replaced, so it is safe to copy it one time even if it is
                // impure.
                let l = self.clone_and_sel(ast, lhsp, elements as u64, elem_idx, elem_idx != 0);
                let r = self.clone_and_sel(ast, rhsp, elements as u64, elem_idx, elem_idx != 0);
                let clonep = self.new_biop(ast, kind, fl, l, r);
                logp = Some(match logp {
                    None => clonep,
                    Some(prev) => match kind {
                        NodeKind::Eq | NodeKind::EqCase => {
                            self.new_biop(ast, NodeKind::LogAnd, fl, prev, clonep)
                        }
                        NodeKind::Neq | NodeKind::NeqCase => {
                            self.new_biop(ast, NodeKind::LogOr, fl, prev, clonep)
                        }
                        _ => panic!("Unknown node type processing array slice"),
                    },
                });
            }
            let logp = logp.expect("Unpacked array with empty indices range");
            ast.replace_with(nodep, logp);
            ast.push_deletep(nodep);
            nodep = logp;
        }

        ast.iterate_children(self, nodep);
    }
}

impl Visitor for SliceVisitor<'_> {
    // V3Slice.cpp:222
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Called recursively on newly created assignments
        if self.user1.get(nodep) {
            return; // Process once
        }
        self.user1.set(nodep, true);
        let (e, a, o) = (self.assign_error, self.assignp, self.ok_cons_array);
        self.assign_error = false;
        self.assignp = Some(nodep);
        if self.assign_optimize(ast, nodep) {
            (self.assign_error, self.assignp, self.ok_cons_array) = (e, a, o);
            return;
        }
        ast.iterate_children(self, nodep);
        (self.assign_error, self.assignp, self.ok_cons_array) = (e, a, o);
    }

    // V3Slice.cpp:240
    fn visit_node_cons(&mut self, ast: &mut Ast, nodep: NodeId) {
        let o = self.ok_cons_array;
        self.ok_cons_array = true;
        ast.iterate_children(self, nodep);
        self.ok_cons_array = o;
    }
    fn visit_cons_array(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        assert!(
            self.assignp.is_none() || self.ok_cons_array,
            "Array initialization should have been removed earlier"
        );
    }

    // V3Slice.cpp:313
    fn visit_eq(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.expand_bi_op(ast, nodep);
    }
    fn visit_neq(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.expand_bi_op(ast, nodep);
    }
    fn visit_eq_case(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.expand_bi_op(ast, nodep);
    }
    fn visit_neq_case(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.expand_bi_op(ast, nodep);
    }

    // V3Slice.cpp:318
    fn visit_slice_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Slice used as a bare value, e.g. a $display argument. Build it via
        // VlUnpacked::slice<N_Out>(loIdx), as DYN_SLICE already does for Queues.
        ast.iterate_children(self, nodep);
        let fl = ast.fileline(nodep);
        let fromp = ast.op(nodep, 1).expect("fromp");
        let (fromp, _) = ast.unlink_fr_back(fromp);
        let lo = ast.slice_sel_data(nodep).decl_range.lo();
        let lop = ast.new_const_widthed(&mut self.dt, fl, 32, lo as u32);
        let newp = ast.new_node(NodeKind::CMethodHard, fl);
        ast.set_op(newp, 1, fromp);
        ast.c_method_hard_data_mut(newp).method = VCMethod(ARRAY_SLICE);
        debug_assert_eq!(VCMethod(ARRAY_SLICE).ascii(), "slice");
        add_child(ast, newp, "pinsp", lop);
        ast.dtype_from(newp, nodep); // Reuse the already-correct sliced array dtype
        ast.replace_with(nodep, newp);
        ast.push_deletep(nodep);
    }
}

/// `VCMethod::ARRAY_SLICE` ordinal (V3AstAttr.h).
const ARRAY_SLICE: u32 = 30;

/// `V3Slice::sliceAll` (V3Slice.cpp:316).
pub fn slice_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let dt = DTypeTable::new(ast.netlist_data(netlist).type_tablep.expect("typeTablep"));
    let mut v = SliceVisitor {
        ctx,
        dt,
        user1: ast.user_in_use::<1, bool>(),
        stat_assigns: 0.0,
        stat_slice_element_skips: 0.0,
        assignp: None,
        assign_error: false,
        ok_cons_array: false,
    };
    ast.accept(&mut v, netlist);
    let (a, s) = (v.stat_assigns, v.stat_slice_element_skips);
    v.ctx
        .diag
        .stats
        .add("Optimizations, Slice array assignments", a);
    v.ctx
        .diag
        .stats
        .add("Optimizations, Slice array skips due to size limit", s);
}
