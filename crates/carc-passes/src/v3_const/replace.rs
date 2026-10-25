// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `replaceX` tree-rewrite helpers of `ConstVisitor` (V3Const.cpp:1952-2383, 2908-3326).
//! Each takes a node, rewrites the tree around it, and queues the replaced node for deletion.

use carc_ast::{Ast, NodeId, NodeKind as K, V3Number, VSigning};
use carc_util::{Code, Severity};

use super::ConstVisitor;
use super::astx as ax;
use super::numop::{NumAux, number_operate};

fn setl(ast: &mut Ast, p: NodeId, c: NodeId) {
    let s = ax::op_slot(ast.kind(p), "lhsp");
    ast.set_op(p, s, c);
}
fn setr(ast: &mut Ast, p: NodeId, c: NodeId) {
    let s = ax::op_slot(ast.kind(p), "rhsp");
    ast.set_op(p, s, c);
}
fn unl(ast: &mut Ast, c: NodeId) -> NodeId {
    ast.unlink_fr_back_nolink(c)
}
fn lhs(ast: &Ast, p: NodeId) -> NodeId {
    ax::lhsp(ast, p)
}
fn rhs(ast: &Ast, p: NodeId) -> NodeId {
    ax::rhsp(ast, p)
}

impl ConstVisitor<'_> {
    // ---- constant replacement (V3Const.cpp:1952) -----------------------------------------

    /// `replaceNum(oldp, const V3Number&)`
    pub(super) fn replace_num_v(&mut self, ast: &mut Ast, oldp: NodeId, num: &V3Number) {
        assert!(
            !(ast.kind(oldp) == K::Const && !ast.const_data(oldp).num.is_four_state()),
            "Already constant??"
        );
        let fl = ast.fileline(oldp);
        let newp = self.mk.const_num(ast, fl, num);
        ast.replace_with_keep_dtype(oldp, newp);
        ast.push_deletep(oldp);
    }

    /// `replaceNum(nodep, uint32_t)`
    pub(super) fn replace_num(&mut self, ast: &mut Ast, nodep: NodeId, val: u32) {
        let num = V3Number::with_value(ax::width(ast, nodep), val, true);
        self.replace_num_v(ast, nodep, &num);
    }

    /// `replaceValChkPure`: constant result, keeping impure operands as statements.
    pub(super) fn replace_val_chk_pure(&mut self, ast: &mut Ast, nodep: NodeId, val: u32) {
        let (l, r) = (lhs(ast, nodep), rhs(ast, nodep));
        if super::purity::is_pure(ast, l) && super::purity::is_pure(ast, r) {
            self.replace_num(ast, nodep, val);
            return;
        }
        let flp = ast.fileline(nodep);
        // C++ clones the FileLine with IGNOREDRETURN off; carc-util has no per-line
        // warning state, so the same line is used (documented as not ported).
        let mut stmtsp: Option<NodeId> = None;
        for opp in [l, r] {
            if !super::purity::is_pure(ast, opp) {
                let c = unl(ast, opp);
                let st = ast.new_node(K::StmtExpr, flp);
                ast.set_op(st, 1, c);
                stmtsp = ast.add_next(stmtsp, st).into();
            }
        }
        let num = V3Number::with_value(ax::width(ast, nodep), val, true);
        let constp = self.mk.const_num(ast, flp, &num);
        ast.dtype_from(constp, nodep);
        let es = ast.new_node(K::ExprStmt, flp);
        if let Some(s) = stmtsp {
            ast.set_op(es, 1, s);
        }
        ast.set_op(es, 2, constp);
        ast.replace_with_keep_dtype(nodep, es);
        ast.push_deletep(nodep);
    }

    /// `replaceNumSigned`
    pub(super) fn replace_num_signed(&mut self, ast: &mut Ast, nodep: NodeId, val: u32) {
        // We allow both sides to be constant, as one may have come from parameter propagation
        if self.warn && !(ax::is_const(ast, lhs(ast, nodep)) && ax::is_const(ast, rhs(ast, nodep)))
        {
            let fl = ast.fileline(nodep);
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::UNSIGNED),
                fl,
                "Comparison is constant due to unsigned arithmetic",
            );
        }
        self.replace_val_chk_pure(ast, nodep, val);
    }

    /// `replaceNumLimited`
    pub(super) fn replace_num_limited(&mut self, ast: &mut Ast, nodep: NodeId, val: u32) {
        if self.warn {
            let fl = ast.fileline(nodep);
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::CMPCONST),
                fl,
                "Comparison is constant due to limited range",
            );
        }
        self.replace_val_chk_pure(ast, nodep, val);
    }

    /// `replaceZero`
    pub(super) fn replace_zero(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.replace_num(ast, nodep, 0);
    }

    /// `replaceAllOnes`
    pub(super) fn replace_all_ones(&mut self, ast: &mut Ast, nodep: NodeId) {
        let w = ax::width(ast, nodep);
        let mut ones = V3Number::with_value(w, 0, true);
        ones.set_mask(w, 0);
        self.replace_num_v(ast, nodep, &ones);
    }

    /// `replaceConst(AstNodeUniop/Biop/Triop/Quadop*)` (V3Const.cpp:2012-2041)
    pub(super) fn replace_const(&mut self, ast: &mut Ast, nodep: NodeId) {
        let kind = ast.kind(nodep);
        let wmv = ax::width_min_v(ast, self.ctx.globals.width_min_usage, nodep);
        let mut numv = V3Number::new(wmv);
        let mut args: Vec<V3Number> = Vec::new();
        for slot in 1..=4 {
            if let Some(c) = ast.op(nodep, slot)
                && (ast.kind(c) == K::Const || slot == 1)
            {
                args.push(self.const_num_v(ast, c));
            }
        }
        let mut aux = NumAux::default();
        if let Some(l) = ast.op(nodep, 1) {
            aux.lhs_width_min_v = ax::width_min_v(ast, self.ctx.globals.width_min_usage, l);
        }
        match kind {
            K::Sel => aux.width_const = ast.sel_data(nodep).width_const,
            K::CompareNN => aux.ignore_case = ast.compare_nn_data(nodep).ignore_case,
            K::AtoN => aux.ato_base = ast.ato_n_data(nodep).fmt_type.0 as i32,
            _ => {}
        }
        let refs: Vec<&V3Number> = args.iter().collect();
        let ok = number_operate(kind, &mut numv, &refs, &aux);
        assert!(ok, "replaceConst on {} without numberOperate", kind.name());
        let num = self.to_num_c(ast, nodep, numv);
        self.replace_num_v(ast, nodep, &num);
    }

    /// `replaceConstString`
    pub(super) fn replace_const_string(&mut self, ast: &mut Ast, oldp: NodeId, s: &[u8]) {
        let fl = ast.fileline(oldp);
        let num = V3Number::from_bytes_string(s);
        let newp = self.mk.const_num(ast, fl, &num);
        ast.replace_with_keep_dtype(oldp, newp);
        ast.push_deletep(oldp);
    }

    // ---- structural replacement (V3Const.cpp:2052) --------------------------------------

    /// `replaceWChild`
    pub(super) fn replace_w_child(&mut self, ast: &mut Ast, nodep: NodeId, childp: NodeId) {
        // NODE(..., CHILD(...)) -> CHILD(...)
        let c = ast.unlink_fr_back_with_next(childp);
        // If replacing a SEL for example, the data type comes from the parent (is less wide).
        ast.replace_with_keep_dtype(nodep, c);
        ast.push_deletep(nodep);
    }

    /// `replaceWChildBool`
    pub(super) fn replace_w_child_bool(&mut self, ast: &mut Ast, nodep: NodeId, childp: NodeId) {
        // NODE(..., CHILD(...)) -> REDOR(CHILD(...))
        let c = unl(ast, childp);
        if ax::width1(ast, c) {
            ast.replace_with_keep_dtype(nodep, c);
        } else {
            let fl = ast.fileline(c);
            let r = self.mk.expr(ast, K::RedOr, fl, &[c]);
            ast.replace_with_keep_dtype(nodep, r);
        }
        ast.push_deletep(nodep);
    }

    /// `replaceWIteratedRhs`
    pub(super) fn replace_w_iterated_rhs(&mut self, ast: &mut Ast, nodep: NodeId) {
        let r = ax::opt(ast, nodep, "rhsp");
        self.iterate_and_next_null(ast, r);
        let r = rhs(ast, nodep); // May have changed
        self.replace_w_child(ast, nodep, r);
    }

    /// `replaceWIteratedThs`
    pub(super) fn replace_w_iterated_ths(&mut self, ast: &mut Ast, nodep: NodeId) {
        let t = ax::opt(ast, nodep, "thsp");
        self.iterate_and_next_null(ast, t);
        let t = ax::thsp(ast, nodep);
        self.replace_w_child(ast, nodep, t);
    }

    /// `replaceWLhs`
    pub(super) fn replace_w_lhs(&mut self, ast: &mut Ast, nodep: NodeId) {
        let l = lhs(ast, nodep);
        self.replace_w_child(ast, nodep, l);
    }
    /// `replaceWRhs`
    pub(super) fn replace_w_rhs(&mut self, ast: &mut Ast, nodep: NodeId) {
        let r = rhs(ast, nodep);
        self.replace_w_child(ast, nodep, r);
    }
    /// `replaceWLhsBool`
    pub(super) fn replace_w_lhs_bool(&mut self, ast: &mut Ast, nodep: NodeId) {
        let l = lhs(ast, nodep);
        self.replace_w_child_bool(ast, nodep, l);
    }
    /// `replaceWRhsBool`
    pub(super) fn replace_w_rhs_bool(&mut self, ast: &mut Ast, nodep: NodeId) {
        let r = rhs(ast, nodep);
        self.replace_w_child_bool(ast, nodep, r);
    }

    /// `replaceAsv` (V3Const.cpp:2103)
    pub(super) fn replace_asv(&mut self, ast: &mut Ast, nodep: NodeId) {
        // BIASV(CONSTa, BIASV(CONSTb, c)) -> BIASV( BIASV_CONSTED(a,b), c)
        let ap = lhs(ast, nodep);
        let rp = rhs(ast, nodep);
        let bp = lhs(ast, rp);
        let cp = rhs(ast, rp);
        unl(ast, ap);
        unl(ast, bp);
        unl(ast, cp);
        unl(ast, rp);
        setl(ast, nodep, rp);
        setr(ast, nodep, cp);
        setl(ast, rp, ap);
        setr(ast, rp, bp);
        ast.dtype_from(rp, nodep); // Upper widthMin more likely correct
        if ax::is_const(ast, lhs(ast, rp)) && ax::is_const(ast, rhs(ast, rp)) {
            self.replace_const(ast, rp);
        }
        self.iterate(ast, nodep); // Proceed to fixed point
    }

    /// `replaceAsvLUp` (V3Const.cpp:2123)
    pub(super) fn replace_asv_l_up(&mut self, ast: &mut Ast, nodep: NodeId) {
        // BIASV(BIASV(CONSTll,lr),r) -> BIASV(CONSTll,BIASV(lr,r))
        let lp = unl(ast, lhs(ast, nodep));
        let llp = unl(ast, lhs(ast, lp));
        let lrp = unl(ast, rhs(ast, lp));
        let rp = unl(ast, rhs(ast, nodep));
        setl(ast, nodep, llp);
        setr(ast, nodep, lp);
        setl(ast, lp, lrp);
        setr(ast, lp, rp);
        ast.dtype_from(lp, nodep);
        self.iterate(ast, nodep);
    }

    /// `replaceAsvRUp` (V3Const.cpp:2136)
    pub(super) fn replace_asv_r_up(&mut self, ast: &mut Ast, nodep: NodeId) {
        // BIASV(l,BIASV(CONSTrl,rr)) -> BIASV(CONSTrl,BIASV(l,rr))
        let lp = unl(ast, lhs(ast, nodep));
        let rp = unl(ast, rhs(ast, nodep));
        let rlp = unl(ast, lhs(ast, rp));
        let rrp = unl(ast, rhs(ast, rp));
        setl(ast, nodep, rlp);
        setr(ast, nodep, rp);
        setl(ast, rp, lp);
        setr(ast, rp, rrp);
        ast.dtype_from(rp, nodep);
        self.iterate(ast, nodep);
    }

    /// `replaceAndOr` (V3Const.cpp:2149)
    pub(super) fn replace_and_or(&mut self, ast: &mut Ast, nodep: NodeId) {
        //  OR  (AND (CONSTll,lr), AND(CONSTrl==ll,rr))    -> AND (CONSTll, OR(lr,rr))
        //  OR  (AND (CONSTll,lr), AND(CONSTrl,    rr=lr)) -> AND (OR(ll,rl), rr)
        let lp = unl(ast, lhs(ast, nodep));
        let llp = unl(ast, lhs(ast, lp));
        let lrp = unl(ast, rhs(ast, lp));
        let rp = unl(ast, rhs(ast, nodep));
        let rlp = unl(ast, lhs(ast, rp));
        let rrp = unl(ast, rhs(ast, rp));
        ast.replace_with_keep_dtype(nodep, lp);
        if self.operands_same(ast, llp, rlp) {
            setl(ast, lp, llp);
            setr(ast, lp, nodep);
            ast.dtype_from(lp, nodep);
            setl(ast, nodep, lrp);
            setr(ast, nodep, rrp);
            ast.push_deletep(rp);
            ast.push_deletep(rlp);
        } else if self.operands_same(ast, lrp, rrp) {
            setl(ast, lp, nodep);
            setr(ast, lp, rrp);
            ast.dtype_from(lp, nodep);
            setl(ast, nodep, llp);
            setr(ast, nodep, rlp);
            ast.push_deletep(rp);
            ast.push_deletep(lrp);
        } else {
            panic!("replaceAndOr on something operandAndOrSame shouldn't have matched");
        }
    }

    /// `replaceShiftSame` (V3Const.cpp:2182)
    pub(super) fn replace_shift_same(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Or(Shift(ll,CONSTlr),Shift(rl,CONSTrr==lr)) -> Shift(Or(ll,rl),CONSTlr)
        let lp = unl(ast, lhs(ast, nodep));
        let llp = unl(ast, lhs(ast, lp));
        let lrp = unl(ast, rhs(ast, lp));
        let rp = unl(ast, rhs(ast, nodep));
        let rlp = unl(ast, lhs(ast, rp));
        let rrp = unl(ast, rhs(ast, rp));
        ast.replace_with_keep_dtype(nodep, lp);
        setl(ast, lp, nodep);
        setr(ast, lp, lrp);
        setl(ast, nodep, llp);
        setr(ast, nodep, rlp);
        ast.dtype_from(nodep, llp); // dtype of Biop is before shift.
        ast.push_deletep(rp);
        ast.push_deletep(rrp);
    }

    /// `replaceConcatSel` (V3Const.cpp:2201)
    pub(super) fn replace_concat_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // {a[1], a[0]} -> a[1:0]
        let lselp = unl(ast, lhs(ast, nodep));
        let rselp = unl(ast, rhs(ast, nodep));
        let lwidth = ast.sel_data(lselp).width_const;
        let rstart = self.sel_lsb_const(ast, rselp);
        let rwidth = ast.sel_data(rselp).width_const;
        let lstart = self.sel_lsb_const(ast, lselp);
        assert!(
            rstart + rwidth == lstart,
            "tried to merge two selects which are not adjacent"
        );
        let lfromfl = ast.fileline(ax::fromp(ast, lselp));
        let rfrom = unl(ast, ax::fromp(ast, rselp));
        let newselp = self
            .mk
            .sel_lsb(ast, lfromfl, rfrom, rstart, lwidth + rwidth, 0);
        ast.replace_with_keep_dtype(nodep, newselp);
        ast.push_deletep(lselp);
        ast.push_deletep(rselp);
        ast.push_deletep(nodep);
    }

    /// `AstSel::lsbConst()`
    pub(super) fn sel_lsb_const(&self, ast: &Ast, selp: NodeId) -> i32 {
        ax::const_to_sint(ast, ax::opt(ast, selp, "lsbp").expect("Sel lsbp"))
    }

    /// `replaceConcatMerge` (V3Const.cpp:2221)
    pub(super) fn replace_concat_merge(&mut self, ast: &mut Ast, nodep: NodeId) {
        // {llp OP lrp, rlp OP rrp} => {llp, rlp} OP {lrp, rrp}, where OP = AND/OR/XOR
        let lp = lhs(ast, nodep);
        let rp = rhs(ast, nodep);
        if self.concat_mergeable(ast, lp, rp, 0) {
            let (llp, lrp) = (lhs(ast, lp), rhs(ast, lp));
            let (rlp, rrp) = (lhs(ast, rp), rhs(ast, rp));
            let a = ast.clone_tree(llp, false);
            let b = ast.clone_tree(rlp, false);
            let rlfl = ast.fileline(rlp);
            let newlp = self.mk.expr(ast, K::Concat, rlfl, &[a, b]);
            let c = ast.clone_tree(lrp, false);
            let d = ast.clone_tree(rrp, false);
            let rrfl = ast.fileline(rrp);
            let newrp = self.mk.expr(ast, K::Concat, rrfl, &[c, d]);
            // use the lhs to replace the parent concat
            ast.replace_with(llp, newlp);
            ast.push_deletep(llp);
            ast.replace_with(lrp, newrp);
            ast.push_deletep(lrp);
            let w = ax::width(ast, newlp);
            self.mk.chg_width_signed(ast, lp, w, w, VSigning::UNSIGNED);
            self.stat_concat_merge += 1.0;
            let rpu = unl(ast, rp);
            ast.push_deletep(rpu);
            let lpu = unl(ast, lp);
            ast.replace_with_keep_dtype(nodep, lpu);
            ast.push_deletep(nodep);
            let (a, b) = (lhs(ast, lp), rhs(ast, lp));
            self.iterate(ast, a);
            self.iterate(ast, b);
        } else {
            panic!("tried to merge two Concat which are not adjacent");
        }
    }

    /// `replaceExtend` (V3Const.cpp:2251)
    pub(super) fn replace_extend(&mut self, ast: &mut Ast, nodep: NodeId, arg0p: NodeId) {
        // -> EXTEND(nodep): like a AstExtend{$rhsp}, but width comes from the base node
        let a = unl(ast, arg0p);
        let fl = ast.fileline(nodep);
        let newp = ast.new_node(
            if ast.kind(nodep) == K::ExtendS {
                K::ExtendS
            } else {
                K::Extend
            },
            fl,
        );
        ast.set_op(newp, 1, a);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replacePowShift` (V3Const.cpp:2262)
    pub(super) fn replace_pow_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        let r = unl(ast, rhs(ast, nodep));
        let fl = ast.fileline(nodep);
        let one = self.mk.const_u32(ast, fl, 1);
        let newp = self.mk.shift(ast, K::ShiftL, fl, one, r, 0);
        ast.dtype_from(one, nodep);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceMulShift` (V3Const.cpp:2271)
    pub(super) fn replace_mul_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        let amount = ast.const_data(lhs(ast, nodep)).num.most_set_bit_p1() - 1; // 2^n->n+1
        let opp = unl(ast, rhs(ast, nodep));
        let fl = ast.fileline(nodep);
        let c = self.mk.const_u32(ast, fl, amount);
        let newp = self.mk.shift(ast, K::ShiftL, fl, opp, c, 0);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceDivShift` (V3Const.cpp:2280)
    pub(super) fn replace_div_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        let amount = ast.const_data(rhs(ast, nodep)).num.most_set_bit_p1() - 1;
        let opp = unl(ast, lhs(ast, nodep));
        let fl = ast.fileline(nodep);
        let c = self.mk.const_u32(ast, fl, amount);
        let newp = self.mk.shift(ast, K::ShiftR, fl, opp, c, 0);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceModAnd` (V3Const.cpp:2289)
    pub(super) fn replace_mod_and(&mut self, ast: &mut Ast, nodep: NodeId) {
        let amount = ast.const_data(rhs(ast, nodep)).num.most_set_bit_p1() - 1;
        let mut mask = V3Number::new(ax::width(ast, nodep));
        mask.set_mask(amount as i32, 0);
        let opp = unl(ast, lhs(ast, nodep));
        let fl = ast.fileline(nodep);
        let mc = self.mk.const_num(ast, fl, &mask);
        let newp = self.mk.expr(ast, K::And, fl, &[opp, mc]);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceShiftOp` (V3Const.cpp:2300)
    pub(super) fn replace_shift_op(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SHIFT(AND(a,b),CONST) -> AND(SHIFT(a,CONST),SHIFT(b,CONST))
        let width = ax::width(ast, nodep);
        let width_min = ax::width_min(ast, nodep);
        let (_, mut handle) = ast.unlink_fr_back(nodep);
        let lhsp = unl(ast, lhs(ast, nodep));
        let shiftp = unl(ast, rhs(ast, nodep));
        let ap = unl(ast, lhs(ast, lhsp));
        let bp = unl(ast, rhs(ast, lhsp));
        let shift1p = nodep;
        let shift2p = ast.clone_tree(nodep, true);
        setl(ast, shift1p, ap);
        let sc = ast.clone_tree(shiftp, true);
        setr(ast, shift1p, sc);
        setl(ast, shift2p, bp);
        setr(ast, shift2p, shiftp);
        let newp = lhsp;
        setl(ast, newp, shift1p);
        setr(ast, newp, shift2p);
        // The new AND must have width of the original SHIFT
        let numeric = ast
            .dtype(newp)
            .map_or(VSigning::UNSIGNED, |d| ax::dtype_meta(ast, d).2);
        self.mk
            .chg_width_signed(ast, newp, width, width_min, numeric);
        ast.relink(&mut handle, newp);
        self.iterate(ast, newp); // Further reduce, either node may have more reductions.
    }

    /// `replaceShiftShift` (V3Const.cpp:2325)
    pub(super) fn replace_shift_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SHIFT(SHIFT(a,s1),s2)->SHIFT(a,ADD(s1,s2))
        let lhsp = unl(ast, lhs(ast, nodep));
        let ap = unl(ast, lhs(ast, lhsp));
        let shift1p = unl(ast, rhs(ast, lhsp));
        let shift2p = unl(ast, rhs(ast, nodep));
        let fl = ast.fileline(nodep);
        if ast.kind(nodep) == ast.kind(lhsp) {
            let shift1 = ax::const_to_uint(ast, shift1p) as i32;
            let shift2 = ax::const_to_uint(ast, shift2p) as i32;
            let newshift = shift1.wrapping_add(shift2);
            ast.push_deletep(shift1p);
            ast.push_deletep(shift2p);
            setl(ast, nodep, ap);
            let c = self.mk.const_u32(ast, fl, newshift as u32);
            setr(ast, nodep, c);
            self.iterate(ast, nodep); // Further reduce, either node may have more reductions.
        } else {
            // We know shift amounts are constant, but might be a mixed left/right shift
            let mut shift1 = ax::const_to_uint(ast, shift1p) as i32;
            if ast.kind(lhsp) == K::ShiftR {
                shift1 = -shift1;
            }
            let mut shift2 = ax::const_to_uint(ast, shift2p) as i32;
            if ast.kind(nodep) == K::ShiftR {
                shift2 = -shift2;
            }
            let newshift = shift1 + shift2;
            ast.push_deletep(shift1p);
            ast.push_deletep(shift2p);
            let w = ax::width(ast, nodep);
            let mut mask1 = V3Number::new(w);
            let mut ones = V3Number::new(w);
            ones.set_mask(w, 0);
            if shift1 < 0 {
                mask1.op_shift_r(&ones, &V3Number::with_value(32, (-shift1) as u32, true));
            } else {
                mask1.op_shift_l(&ones, &V3Number::with_value(32, shift1 as u32, true));
            }
            let mut mask = V3Number::new(w);
            if shift2 < 0 {
                mask.op_shift_r(&mask1, &V3Number::with_value(32, (-shift2) as u32, true));
            } else {
                mask.op_shift_l(&mask1, &V3Number::with_value(32, shift2 as u32, true));
            }
            let newp = if newshift < 0 {
                let c = self.mk.const_u32(ast, fl, (-newshift) as u32);
                self.mk.shift(ast, K::ShiftR, fl, ap, c, 0)
            } else {
                let c = self.mk.const_u32(ast, fl, newshift as u32);
                self.mk.shift(ast, K::ShiftL, fl, ap, c, 0)
            };
            ast.dtype_from(newp, nodep);
            let mc = self.mk.const_num(ast, fl, &mask);
            let newp = self.mk.expr(ast, K::And, fl, &[newp, mc]);
            ast.replace_with_keep_dtype(nodep, newp);
            ast.push_deletep(nodep);
            self.iterate(ast, newp); // Further reduce, either node may have more reductions.
        }
        ast.push_deletep(lhsp);
    }

    /// `replaceBoolShift` (V3Const.cpp:2920)
    pub(super) fn replace_bool_shift(&mut self, ast: &mut Ast, nodep: NodeId) {
        let and_const = lhs(ast, nodep);
        let shiftr = rhs(ast, nodep);
        let fromp = unl(ast, lhs(ast, shiftr));
        let shift_const = rhs(ast, shiftr);
        let mut val = V3Number::new(ax::width(ast, and_const));
        val.op_shift_l(
            &ast.const_data(and_const).num,
            &ast.const_data(shift_const).num,
        );
        let fl = ast.fileline(nodep);
        let vc = self.mk.const_num(ast, fl, &val);
        let newp = self.mk.expr(ast, K::And, fl, &[vc, fromp]);
        // widthMin no longer applicable if different C-expanded width
        ast.replace_with(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceLogEq` (V3Const.cpp:3156)
    pub(super) fn replace_log_eq(&mut self, ast: &mut Ast, nodep: NodeId) {
        // LOGEQ(a,b) => AstEq{a,b}, as V3Width made both 1 bit
        let l = unl(ast, lhs(ast, nodep));
        let r = unl(ast, rhs(ast, nodep));
        let fl = ast.fileline(nodep);
        let newp = self.mk.expr(ast, K::Eq, fl, &[l, r]);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceSelSel` (V3Const.cpp:3165)
    pub(super) fn replace_sel_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SEL(SEL({x},a,b),c,d) => SEL({x},a+c,d)
        let belowp = ax::fromp(ast, nodep);
        let fromp = unl(ast, ax::fromp(ast, belowp));
        let lsb1p = unl(ast, ax::req(ast, nodep, "lsbp"));
        let lsb2p = unl(ast, ax::req(ast, belowp, "lsbp"));
        let newlsbp;
        if ax::is_const(ast, lsb1p) && ax::is_const(ast, lsb2p) {
            let fl = ast.fileline(lsb1p);
            let v = ax::const_to_uint(ast, lsb1p).wrapping_add(ax::const_to_uint(ast, lsb2p));
            newlsbp = self.mk.const_u32(ast, fl, v);
            ast.push_deletep(lsb1p);
            ast.push_deletep(lsb2p);
        } else {
            // Width is important, we need the width of the fromp's expression, not the
            // potentially smaller lsb1p's width, but don't insert a redundant AstExtend.
            let (w1, w2) = (ax::width(ast, lsb1p), ax::width(ast, lsb2p));
            let widep = if w1 > w2 { lsb1p } else { lsb2p };
            let ww = ax::width(ast, widep);
            let lhsp = if ww > w2 {
                let fl = ast.fileline(lsb2p);
                self.mk.extend(ast, fl, lsb2p, 0, 0)
            } else {
                lsb2p
            };
            let rhsp = if ww > w1 {
                let fl = ast.fileline(lsb1p);
                self.mk.extend(ast, fl, lsb1p, 0, 0)
            } else {
                lsb1p
            };
            ast.dtype_from(lhsp, widep);
            ast.dtype_from(rhsp, widep);
            let fl = ast.fileline(lsb1p);
            newlsbp = self.mk.expr(ast, K::Add, fl, &[lhsp, rhsp]);
            ast.dtype_from(newlsbp, widep);
        }
        let fl = ast.fileline(nodep);
        let wc = ast.sel_data(nodep).width_const;
        let newp = self.mk.sel_expr(ast, fl, fromp, newlsbp, wc);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `replaceSelConcat` (V3Const.cpp:3202)
    pub(super) fn replace_sel_concat(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SEL(CONCAT(a,b),c,d) => SEL(a or b, . .)
        let conp = ax::fromp(ast, nodep);
        let con_lhs = lhs(ast, conp);
        let con_rhs = rhs(ast, conp);
        let fl = ast.fileline(nodep);
        let lsb = self.sel_lsb_const(ast, nodep);
        let wc = ast.sel_data(nodep).width_const;
        let msb = lsb + wc - 1;
        let rw = ax::width(ast, con_rhs);
        if lsb >= rw {
            unl(ast, con_lhs);
            let newp = self.mk.sel_lsb(ast, fl, con_lhs, lsb - rw, wc, 0);
            ast.replace_with_keep_dtype(nodep, newp);
        } else if msb < rw {
            unl(ast, con_rhs);
            let newp = self.mk.sel_lsb(ast, fl, con_rhs, lsb, wc, 0);
            ast.replace_with_keep_dtype(nodep, newp);
        } else {
            // Yuk, split between the two
            unl(ast, con_rhs);
            unl(ast, con_lhs);
            let a = self.mk.sel_lsb(ast, fl, con_lhs, 0, msb - rw + 1, 0);
            let b = self.mk.sel_lsb(ast, fl, con_rhs, lsb, rw - lsb, 0);
            let newp = self.mk.expr(ast, K::Concat, fl, &[a, b]);
            ast.replace_with_keep_dtype(nodep, newp);
        }
        ast.push_deletep(nodep);
    }

    /// `operandSelReplicate` (V3Const.cpp:3232)
    pub(super) fn operand_sel_replicate(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // SEL(REPLICATE(from,rep),lsb,width) => SEL(from,0,width) as long as SEL's width <=
        // from's width
        let repp = ax::fromp(ast, nodep);
        let fromp = ax::req(ast, repp, "srcp");
        let Some(lsbp) = ax::opt(ast, nodep, "lsbp").filter(|l| ax::is_const(ast, *l)) else {
            return false;
        };
        let fw = ax::width(ast, fromp);
        assert!(fw != 0, "Not widthed");
        let lsb = ax::const_to_uint(ast, lsbp);
        let nw = ax::width(ast, nodep);
        if (lsb / fw as u32) != ((lsb + nw as u32 - 1) / fw as u32) {
            return false;
        }
        unl(ast, fromp);
        let fl = ast.fileline(nodep);
        let lfl = ast.fileline(lsbp);
        let c = self.mk.const_u32(ast, lfl, lsb % fw as u32);
        let wc = ast.sel_data(nodep).width_const;
        let newp = self.mk.sel_expr(ast, fl, fromp, c, wc);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `operandRepRep` (V3Const.cpp:3254)
    pub(super) fn operand_rep_rep(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // REPLICATE(REPLICATE2(from2,cnt2),cnt1) => REPLICATE(from2,(cnt1+cnt2))
        let rep2p = ax::req(ast, nodep, "srcp");
        let from2p = ax::req(ast, rep2p, "srcp");
        let Some(cnt1p) = ax::opt(ast, nodep, "countp").filter(|c| ax::is_const(ast, *c)) else {
            return false;
        };
        let Some(cnt2p) = ax::opt(ast, rep2p, "countp").filter(|c| ax::is_const(ast, *c)) else {
            return false;
        };
        let cnt = ax::const_to_uint(ast, cnt1p).wrapping_mul(ax::const_to_uint(ast, cnt2p));
        unl(ast, from2p);
        let fl = ast.fileline(nodep);
        let c = self.mk.const_u32(ast, fl, cnt);
        let newp = self.mk.expr(ast, K::Replicate, fl, &[from2p, c]);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `operandConcatSame` (V3Const.cpp:3271)
    pub(super) fn operand_concat_same(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // CONCAT(fromp,fromp) -> REPLICATE(fromp,1+1), and the REP(fromp,cnt) variants
        let mut from1p = lhs(ast, nodep);
        let mut cnt1: u32 = 1;
        let mut from2p = rhs(ast, nodep);
        let mut cnt2: u32 = 1;
        if ast.kind(from1p) == K::Replicate {
            let Some(c) = ax::opt(ast, from1p, "countp").filter(|c| ax::is_const(ast, *c)) else {
                return false;
            };
            cnt1 = ax::const_to_uint(ast, c);
            from1p = ax::req(ast, from1p, "srcp");
        }
        if ast.kind(from2p) == K::Replicate {
            let Some(c) = ax::opt(ast, from2p, "countp").filter(|c| ax::is_const(ast, *c)) else {
                return false;
            };
            cnt2 = ax::const_to_uint(ast, c);
            from2p = ax::req(ast, from2p, "srcp");
        }
        if !self.operands_same(ast, from1p, from2p) {
            return false;
        }
        unl(ast, from1p);
        let fl = ast.fileline(nodep);
        let c = self.mk.const_u32(ast, fl, cnt1.wrapping_add(cnt2));
        let newp = self.mk.expr(ast, K::Replicate, fl, &[from1p, c]);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `replaceSelIntoBiop` (V3Const.cpp:3300)
    pub(super) fn replace_sel_into_biop(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SEL(BUFIF1(a,b),1,bit) => BUFIF1(SEL(a,1,bit),SEL(b,1,bit))
        let fromp = unl(ast, ax::fromp(ast, nodep));
        let lsbp = unl(ast, ax::req(ast, nodep, "lsbp"));
        let bilhsp = unl(ast, lhs(ast, fromp));
        let birhsp = unl(ast, rhs(ast, fromp));
        let fl = ast.fileline(nodep);
        let wc = ast.sel_data(nodep).width_const;
        let lsbc = ast.clone_tree(lsbp, true);
        let a = self.mk.sel_expr(ast, fl, bilhsp, lsbc, wc);
        setl(ast, fromp, a);
        let b = self.mk.sel_expr(ast, fl, birhsp, lsbp, wc);
        setr(ast, fromp, b);
        ast.replace_with_keep_dtype(nodep, fromp);
        ast.push_deletep(nodep);
    }

    /// `replaceSelIntoUniop` (V3Const.cpp:3315)
    pub(super) fn replace_sel_into_uniop(&mut self, ast: &mut Ast, nodep: NodeId) {
        // SEL(NOT(a),1,bit) => NOT(SEL(a,bit))
        let fromp = unl(ast, ax::fromp(ast, nodep));
        let lsbp = unl(ast, ax::req(ast, nodep, "lsbp"));
        let bilhsp = unl(ast, lhs(ast, fromp));
        let fl = ast.fileline(nodep);
        let wc = ast.sel_data(nodep).width_const;
        let a = self.mk.sel_expr(ast, fl, bilhsp, lsbp, wc);
        setl(ast, fromp, a);
        ast.replace_with_keep_dtype(nodep, fromp);
        ast.push_deletep(nodep);
    }

    // ---- concat / misc (V3Const.cpp:2998-3132) ------------------------------------------

    /// `swapSides` (V3Const.cpp:2998)
    pub(super) fn swap_sides(&mut self, ast: &mut Ast, nodep: NodeId) {
        // COMMUTATIVE({a},CONST) -> COMMUTATIVE(CONST,{a})
        let l = ast.unlink_fr_back_with_next(lhs(ast, nodep));
        let r = ast.unlink_fr_back_with_next(rhs(ast, nodep));
        setl(ast, nodep, r);
        setr(ast, nodep, l);
        self.iterate(ast, nodep); // Again?
    }

    /// `containsMemberAccessRecurse` (V3Const.cpp:3008)
    pub(super) fn contains_member_access_recurse(
        &mut self,
        ast: &Ast,
        nodep: Option<NodeId>,
    ) -> bool {
        let Some(nodep) = nodep else { return false };
        if let Some(r) = self.contains_member_access.get(&nodep) {
            return *r;
        }
        self.stat_member_access_visits += 1.0;
        let k = ast.kind(nodep);
        let mut result = false;
        if matches!(k, K::MemberSel | K::MethodCall | K::CMethodCall) {
            result = true;
        } else if k.is_node_f_task_ref() {
            let taskp = match k {
                K::FuncRef => ast.func_ref_data(nodep).taskp,
                K::TaskRef => ast.task_ref_data(nodep).taskp,
                _ => ast.method_call_data(nodep).taskp,
            };
            if self.contains_member_access_recurse(ast, taskp) {
                result = true;
            }
        } else if k.is_node_c_call() {
            let funcp = ast.c_call_data(nodep).funcp;
            if self.contains_member_access_recurse(ast, funcp) {
                result = true;
            }
        } else if k == K::Func {
            // Assume that it has a member access
            if ast.func_data(nodep).recursive {
                result = true;
            }
        } else if k == K::Task {
            if ast.task_data(nodep).recursive {
                result = true;
            }
        } else if k == K::CFunc && ast.c_func_data(nodep).recursive {
            result = true;
        }
        if !result {
            for n in 1..=4 {
                if self.contains_member_access_recurse(ast, ast.op(nodep, n)) {
                    result = true;
                    break;
                }
            }
        }
        if !result
            && !matches!(k, K::Func | K::Task | K::CFunc)  // don't enter into next function
            && self.contains_member_access_recurse(ast, ast.next(nodep))
        {
            result = true;
        }
        self.contains_member_access.insert(nodep, result);
        result
    }

    /// `matchBiopToBitwise` (V3Const.cpp:3042)
    pub(super) fn match_biop_to_bitwise(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if !self.convert_logic_to_bit {
            return false;
        }
        if !ax::width1(ast, lhs(ast, nodep)) {
            return false;
        }
        if !ax::width1(ast, rhs(ast, nodep)) {
            return false;
        }
        if !super::purity::is_pure(ast, nodep) {
            return false;
        }
        if self.contains_member_access_recurse(ast, Some(nodep)) {
            return false;
        }
        true
    }

    /// `matchConcatRand` (V3Const.cpp:3050)
    pub(super) fn match_concat_rand(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        //    CONCAT(RAND, RAND) - created by Chisel code
        let (a, b) = (lhs(ast, nodep), rhs(ast, nodep));
        if ast.kind(a) != K::Rand || ast.kind(b) != K::Rand {
            return false;
        }
        // AstRand::combinable: same seed-less, same dtype width
        if !self.rand_combinable(ast, a, b) {
            return false;
        }
        let ap = unl(ast, a);
        ast.replace_with_keep_dtype(nodep, ap);
        ast.push_deletep(nodep);
        true
    }

    /// `AstRand::combinable` (V3AstNodeExpr.h)
    fn rand_combinable(&self, ast: &Ast, a: NodeId, b: NodeId) -> bool {
        let rand_a = ast.rand_data(a);
        let rand_b = ast.rand_data(b);
        rand_a.urandom == rand_b.urandom
            && ax::opt(ast, a, "seedp").is_none()
            && ax::opt(ast, b, "seedp").is_none()
    }

    /// `matchSelRand` (V3Const.cpp:3061)
    pub(super) fn match_sel_rand(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        //    SEL(RAND) - created by Chisel code
        let a = ax::fromp(ast, nodep);
        if ast.kind(a) != K::Rand {
            return false;
        }
        if ax::opt(ast, a, "seedp").is_some() {
            return false;
        }
        let ap = unl(ast, a);
        ast.replace_with_keep_dtype(nodep, ap);
        ast.push_deletep(nodep);
        true
    }

    /// `matchToStringNConst` (V3Const.cpp:3071)
    pub(super) fn match_to_string_n_const(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        self.iterate_children(ast, nodep);
        let l = lhs(ast, nodep);
        if ast.kind(l) == K::ConsArray {
            if !(self.do_expensive || self.params) {
                return false;
            }
            if !super::purity::is_predict_optimizable(ast, l) {
                return false;
            }
        } else if !ax::is_const(ast, l) {
            return false;
        }
        self.replace_with_simulation(ast, nodep);
        true
    }

    /// `replaceWithSimulation` (V3Const.cpp:2937).  The SimulateVisitor (V3Simulate.h) is a
    /// separate pass not yet ported: report the node as non-constant like an
    /// unoptimizable simulation would.
    pub(super) fn replace_with_simulation(&mut self, ast: &mut Ast, nodep: NodeId) {
        let msg = format!(
            "Expecting expression to be constant, but can't determine constant for {}",
            ax::pretty_type_name(ast, nodep)
        );
        self.v3error(ast, nodep, &msg);
        self.replace_zero(ast, nodep);
    }

    /// `moveConcat` (V3Const.cpp:3099)
    pub(super) fn move_concat(&mut self, ast: &mut Ast, nodep: NodeId) {
        //    1: CONCAT(CONCAT({a},{b}),{c})  -> CONCAT({a},CONCAT({b}, {c}))
        // or 2: CONCAT({a}, CONCAT({b},{c})) -> CONCAT(CONCAT({a},{b}),{c})
        if self.operand_concat_move_n(ast, nodep) > 1 {
            let ap = unl(ast, lhs(ast, nodep));
            let bc = rhs(ast, nodep);
            unl(ast, bc);
            let bp = unl(ast, lhs(ast, bc));
            let cp = unl(ast, rhs(ast, bc));
            let fl = ast.fileline(bc);
            let ab = self.mk.expr(ast, K::Concat, fl, &[ap, bp]);
            setl(ast, nodep, ab);
            setr(ast, nodep, cp);
            // If bp was a concat, then we have this exact same form again!
            // Recurse rather then calling node->iterate to prevent 2^n recursion!
            if self.operand_concat_move_n(ast, ab) != 0 {
                self.move_concat(ast, ab);
            }
            ast.push_deletep(bc);
        } else {
            let ab = lhs(ast, nodep);
            unl(ast, ab);
            let ap = unl(ast, lhs(ast, ab));
            let bp = unl(ast, rhs(ast, ab));
            let cp = unl(ast, rhs(ast, nodep));
            let fl = ast.fileline(ab);
            let bc = self.mk.expr(ast, K::Concat, fl, &[bp, cp]);
            setl(ast, nodep, ap);
            setr(ast, nodep, bc);
            if self.operand_concat_move_n(ast, bc) != 0 {
                self.move_concat(ast, bc);
            }
            ast.push_deletep(ab);
        }
    }

    /// `new AstCCast{fl, exprp, typeFromp}`
    pub(super) fn mk_ccast(&mut self, ast: &mut Ast, exprp: NodeId, type_fromp: NodeId) -> NodeId {
        let fl = ast.fileline(exprp);
        let id = ast.new_node(K::CCast, fl);
        ast.set_op(id, 1, exprp);
        ast.dtype_from(id, type_fromp);
        let w = ax::width(ast, id);
        ast.c_cast_data_mut(id).size = w;
        id
    }
}
