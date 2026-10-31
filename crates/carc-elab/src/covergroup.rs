// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Functional coverage: covergroups (IEEE 1800-2023 clause 19).
//!
//! A covergroup instance is an `int` handle into the runtime coverage database
//! (`carcilator_rt::cov`, one implementation shared by the interpreter and the native
//! generator). `new` lowers inline, at the construction site, to a sequence of `SysFn::Cov`
//! calls that declare the coverpoints, bins and crosses; `sample()` lowers inline at its call
//! site to the evaluation of every coverpoint expression and one `SAMPLE` call. Bin matching,
//! crosses and the coverage formulas all live in the runtime.
//!
//! Verilator (`V3Covergroup.cpp`) turns a covergroup into a class and emits one comparison tree
//! per bin; here the declaration is data and the runtime interprets it, which keeps the CIR small
//! and the two backends identical by construction.

use crate::expr::Lower;
use crate::types::svint_bits;
use carc_ir::{Arg, Const, ConstBits, Op, SysFn, TypeId, ValueId};
use carcilator_rt::cov::{self, op};
use sv_lang::{CoverageBinKind, Expression, RepeatKind, Symbol, Type};
use sv_lang_kinds::{ExpressionKind as EK, SymbolKind as YK};

const SEP: &str = "\u{1f}";

/// Source texts of the design's syntax trees, to find the line and column of a symbol (slang's
/// symbol locations are not exposed by the bindings; the syntax node is).
pub(crate) struct Pos {
    trees: Vec<(sv_lang::SyntaxTree, String)>,
}

impl Pos {
    pub(crate) fn new(d: &sv_lang::Design) -> Self {
        Pos {
            trees: d
                .syntax_trees()
                .into_iter()
                .map(|t| {
                    let text = t.text();
                    (t, text)
                })
                .collect(),
        }
    }

    /// `(line, column)`, 1-based, of the first token of `sym`'s declaration.
    fn of(&self, sym: Symbol<'_>) -> (u32, u32) {
        for (t, text) in &self.trees {
            let Some(n) = sym.syntax(t) else { continue };
            let off = n.byte_range().start.min(text.len());
            let before = &text.as_bytes()[..off];
            let line = before.iter().filter(|&&c| c == b'\n').count() as u32 + 1;
            let col = (off - before.iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1)) as u32 + 1;
            return (line, col);
        }
        (0, 0)
    }
}

/// The value of a constant expression as a 128-bit value plane and unknown plane.
fn const_planes(e: Expression<'_>) -> Option<(u128, u128, u32)> {
    let cv = e.constant_value()?;
    let sv = cv.as_integer()?;
    let c = svint_bits(sv);
    let lim = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    let val = u128::from(lim(&c.value, 0)) | (u128::from(lim(&c.value, 1)) << 64);
    let unk = u128::from(lim(&c.unknown, 0)) | (u128::from(lim(&c.unknown, 1)) << 64);
    Some((val, unk, c.width))
}

/// The value of an `option.x = v` setter: slang binds the whole assignment.
fn opt_rhs<'d>(o: sv_lang::CoverageOption<'d>) -> Option<Expression<'d>> {
    let e = o.expression()?;
    if e.kind() == EK::Assignment {
        e.right()
    } else {
        Some(e)
    }
}

/// A coverpoint whose expression has a type (an implicit coverpoint of a cross item that names
/// no variable has none: Verilator drops it).
fn cov_cp_ok(cp: Symbol<'_>) -> bool {
    cp.coverpoint_coverage_expr()
        .and_then(|e| e.expr_type())
        .is_some_and(|t| !t.is_error())
}

/// The coverage body scope of a covergroup type.
fn body_of<'d>(cg: Symbol<'d>) -> Option<Symbol<'d>> {
    cg.members().find(|m| m.kind() == YK::CovergroupBody)
}

impl<'d> Lower<'_, '_, 'd, '_> {
    fn cov_u128(&mut self) -> TypeId {
        self.b.types().bits(128, false, false)
    }

    fn cov_konst(&mut self, v: u128) -> ValueId {
        let ty = self.cov_u128();
        let mut c = ConstBits::zero(128);
        c.value[0] = v as u64;
        c.value[1] = (v >> 64) as u64;
        self.b.konst(ty, Const::Bits(c))
    }

    /// A bin bound as a mathematical integer: the implicit conversion to the coverpoint type is
    /// dropped (`[-1:3]` of an unsigned coverpoint holds only 0..3, IEEE 1800-2023 19.5.7) and
    /// the value extends by its own signedness.
    fn cov_math_expr(&mut self, e: Expression<'d>) -> ValueId {
        let mut e = e;
        while e.kind() == EK::Conversion {
            match e.operands()[..] {
                [inner] if inner.expr_type().is_some_and(|t| t.is_integral()) => e = inner,
                _ => break,
            }
        }
        self.cov_arg_expr(e)
    }

    /// An expression as a 128-bit argument (zero- or sign-extended by its own signedness).
    fn cov_arg_expr(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.expr(e);
        let ty = self.cov_u128();
        self.fit(v, ty)
    }

    /// One `SysFn::Cov` call.
    fn cov_call_op(&mut self, opc: u16, text: &str, args: &[ValueId], ret: TypeId) -> ValueId {
        let a = args.iter().map(|v| Arg::Val(*v)).collect();
        self.b.emit(
            ret,
            Op::SysCall(
                SysFn::Cov {
                    op: opc,
                    text: text.to_string(),
                },
                a,
            ),
        )
    }

    /// A call whose arguments are all constants.
    fn cov_c(&mut self, opc: u16, text: &str, args: &[u128]) -> ValueId {
        let vs: Vec<ValueId> = args.iter().map(|&v| self.cov_konst(v)).collect();
        let void = self.b.types().void();
        self.cov_call_op(opc, text, &vs, void)
    }

    fn cov_loc(&self, sp: sv_lang::SourceSpan) -> (String, u32, u32) {
        match self.cx.design.session().resolve_location(sp.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        }
    }

    /// Width and signedness of a coverpoint expression.
    fn cov_cp_type(&self, cp: Symbol<'d>) -> (u32, bool) {
        match cp.coverpoint_coverage_expr().and_then(|e| e.expr_type()) {
            Some(t) => (t.bit_width() as u32, t.is_signed()),
            None => (1, false),
        }
    }

    /// `new` of a covergroup: declare the instance in the runtime database; its handle.
    pub(crate) fn cov_new(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(t) = e.expr_type() else {
            return self.poison(ty);
        };
        let cg = t.canonical().as_symbol();
        let Some(body) = body_of(cg) else {
            self.unsup(sp, "covergroup without a body");
            return self.poison(ty);
        };
        // Constructor arguments are locals of this body, visible to the bins' expressions.
        let formals: Vec<Symbol<'d>> = t.canonical().covergroup_arguments().collect();
        let actuals = e.new_covergroup_arguments();
        for (f, a) in formals.iter().zip(actuals.iter()) {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            let Ok(lty) = self.lty(&ft) else { continue };
            let v = self.expr(*a);
            let v = self.fit(v, lty);
            let l = self.b.local(f.name(), lty);
            self.b.write(
                carc_ir::Place::Local(l),
                v,
                carc_ir::WriteKind::Blocking,
            );
            self.locals.insert(f.id(), (l, lty));
        }
        let (file, _, _) = self.cov_loc(sp);
        let tyname = cg.hierarchical_path();
        let (merge, tweight) = self.cov_type_options(body);
        let i32t = self.b.types().bits(32, false, false);
        let c_merge = self.cov_konst(merge);
        let c_tw = self.cov_konst(tweight);
        let c_wr = self.cov_konst(u128::from(self.cx.mode.coverage));
        let h = self.cov_call_op(
            op::NEW,
            &format!("{tyname}{SEP}{file}"),
            &[c_merge, c_tw, c_wr],
            i32t,
        );
        let hv = self.cov_u128_of(h);
        // Group options.
        for o in body.covergroup_options() {
            self.cov_option(hv, cov::SCOPE_GROUP, o);
        }
        let pos = Pos::new(self.cx.design);
        let mut cp_idx = 0u128;
        let mut cross_idx = 0u128;
        let mut cp_index_of: std::collections::HashMap<sv_lang::SymbolId, u128> =
            Default::default();
        for m in body.members() {
            match m.kind() {
                YK::Coverpoint if cov_cp_ok(m) => {
                    cp_index_of.insert(m.id(), cp_idx);
                    self.cov_decl_coverpoint(hv, cp_idx, m, &file, &pos);
                    cp_idx += 1;
                }
                YK::CoverCross => {
                    if self.cov_decl_cross(hv, cross_idx, m, &cp_index_of, &file, &pos) {
                        cross_idx += 1;
                    }
                }
                _ => {}
            }
        }
        let void = self.b.types().void();
        self.cov_call_op(op::FINISH, "", &[hv], void);
        h
    }

    fn cov_u128_of(&mut self, v: ValueId) -> ValueId {
        let ty = self.cov_u128();
        self.fit(v, ty)
    }

    /// `(merge_instances, type_option.weight)` of a covergroup.
    fn cov_type_options(&mut self, body: Symbol<'d>) -> (u128, u128) {
        let (mut merge, mut weight) = (0u128, 1u128);
        for o in body.covergroup_options() {
            if !o.is_type_option() {
                continue;
            }
            let Some(e) = opt_rhs(o) else { continue };
            let Some((v, _, _)) = const_planes(e) else {
                continue;
            };
            match o.name() {
                "merge_instances" => merge = v,
                "weight" => weight = v,
                _ => {}
            }
        }
        (merge, weight)
    }

    fn cov_option(&mut self, hv: ValueId, scope: u128, o: sv_lang::CoverageOption<'d>) {
        if o.is_type_option() {
            return;
        }
        let key = match o.name() {
            "weight" => cov::OPT_WEIGHT,
            "goal" => cov::OPT_GOAL,
            "at_least" => cov::OPT_AT_LEAST,
            "auto_bin_max" => cov::OPT_AUTO_BIN_MAX,
            "per_instance" => cov::OPT_PER_INSTANCE,
            _ => return,
        };
        let Some(e) = opt_rhs(o) else { return };
        if e.expr_type().is_none_or(|t| t.is_error()) {
            return;
        }
        let v = self.cov_arg_expr(e);
        let s = self.cov_konst(scope);
        let k = self.cov_konst(key);
        let void = self.b.types().void();
        self.cov_call_op(op::OPT, "", &[hv, s, k, v], void);
    }

    fn cov_decl_coverpoint(
        &mut self,
        hv: ValueId,
        idx: u128,
        cp: Symbol<'d>,
        file: &str,
        pos: &Pos,
    ) {
        let (line, col) = pos.of(cp);
        let (w, signed) = self.cov_cp_type(cp);
        let name = if cp.name().is_empty() {
            format!("__Vcoverpoint{idx}")
        } else {
            cp.name().to_string()
        };
        let void = self.b.types().void();
        let cpi = self.cov_konst(idx);
        let wv = self.cov_konst(u128::from(w));
        let sv = self.cov_konst(u128::from(signed));
        self.cov_call_op(
            op::CP,
            &format!("{name}{SEP}{file}{SEP}{line}{SEP}{col}"),
            &[hv, wv, sv],
            void,
        );
        for o in cp.cover_cross_options() {
            self.cov_option(hv, idx, o);
        }
        let mut any_bins = false;
        for b in cp.members().filter(|m| m.kind() == YK::CoverageBin) {
            if b.coverage_bin_kind() == CoverageBinKind::Bins {
                any_bins = true;
            }
            self.cov_decl_bin(hv, cpi, b, w, signed, file, pos);
        }
        if !any_bins {
            // Automatic bins.
            let t = cp.coverpoint_coverage_expr().and_then(|e| e.expr_type());
            if let Some(t) = t.filter(|t| t.canonical().is_enum()) {
                self.cov_enum_bins(hv, cpi, &t, w);
            } else {
                let z = self.cov_konst(0);
                self.cov_call_op(
                    op::BIN,
                    &format!("auto{SEP}n{SEP}n{SEP}{file}{SEP}{line}{SEP}{col}"),
                    &[hv, cpi, z, z],
                    void,
                );
            }
        }
    }

    fn cov_enum_bins(&mut self, hv: ValueId, cpi: ValueId, t: &Type<'d>, w: u32) {
        let void = self.b.types().void();
        let _ = w;
        for m in t.canonical().enum_members() {
            let Some(v) = m
                .enum_member_value()
                .and_then(|s| s.parse::<i128>().ok().map(|x| x as u128))
            else {
                continue;
            };
            let vv = self.cov_konst(v);
            self.cov_call_op(op::ENUMBIN, &m.name(), &[hv, cpi, vv], void);
        }
    }

    /// `$` bounds: the domain extremes of the coverpoint.
    fn cov_bound(&mut self, e: Expression<'d>, lo_side: bool, w: u32, signed: bool) -> ValueId {
        if e.kind() == EK::UnboundedLiteral {
            let w = w.clamp(1, 127);
            let v: i128 = match (signed, lo_side) {
                (true, true) => -(1i128 << (w - 1)),
                (true, false) => (1i128 << (w - 1)) - 1,
                (false, true) => 0,
                (false, false) => (1i128 << w) - 1,
            };
            return self.cov_konst(v as u128);
        }
        self.cov_math_expr(e)
    }

    fn cov_decl_bin(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        b: Symbol<'d>,
        w: u32,
        signed: bool,
        file: &str,
        pos: &Pos,
    ) {
        let void = self.b.types().void();
        let (bline, bcol) = pos.of(b);
        let kind = match b.coverage_bin_kind() {
            CoverageBinKind::Bins => "n",
            CoverageBinKind::IgnoreBins => "i",
            CoverageBinKind::IllegalBins => "x",
        };
        let is_array = b.coverage_bin_is_array();
        let mut flags = 0u128;
        if b.coverage_bin_is_wildcard() {
            flags |= cov::BIN_WILDCARD;
        }
        if b.coverage_bin_is_default() {
            flags |= cov::BIN_DEFAULT;
        }
        let ntrans = b.coverage_bin_trans_sets().count();
        if ntrans > 0 {
            flags |= cov::BIN_TRANS;
        }
        let count = match (is_array, b.coverage_bin_number_of_bins_expr()) {
            (true, Some(e)) => self.cov_arg_expr(e),
            _ => self.cov_konst(0),
        };
        let fl = self.cov_konst(flags);
        let shape = if is_array { "a" } else { "s" };
        self.cov_call_op(
            op::BIN,
            &format!("{}{SEP}{kind}{SEP}{shape}{SEP}{file}{SEP}{bline}{SEP}{bcol}", b.name()),
            &[hv, cpi, count, fl],
            void,
        );
        let wild = flags & cov::BIN_WILDCARD != 0;
        for v in b.coverage_bin_values() {
            self.cov_bin_value(hv, cpi, v, w, signed, wild);
        }
        for set in b.coverage_bin_trans_sets() {
            self.cov_call_op(op::TSEQ, "", &[hv, cpi], void);
            for r in set.ranges() {
                let rk = match r.repeat_kind() {
                    RepeatKind::None => 0,
                    RepeatKind::Consecutive => 1,
                    RepeatKind::Nonconsecutive => 2,
                    RepeatKind::GoTo => 3,
                };
                let from = r
                    .repeat_from()
                    .and_then(const_planes)
                    .map_or(1, |(v, _, _)| v);
                let to = r.repeat_to().and_then(const_planes).map_or(from, |(v, _, _)| v);
                let rkv = self.cov_konst(rk);
                let fv = self.cov_konst(from);
                let tv = self.cov_konst(to);
                self.cov_call_op(op::TITEM, "", &[hv, cpi, rkv, fv, tv], void);
                for it in r.items() {
                    self.cov_bin_value(hv, cpi, it, w, signed, false);
                }
            }
        }
    }

    /// One value or `[lo:hi]` range of a bin.
    fn cov_bin_value(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        v: Expression<'d>,
        w: u32,
        signed: bool,
        wild: bool,
    ) {
        let void = self.b.types().void();
        if v.expr_type().is_none_or(|t| t.is_error()) {
            return;
        }
        if v.kind() == EK::ValueRange {
            let ops = v.operands();
            let [l, r] = ops[..] else {
                self.unsup(v.source_range(), "covergroup range form");
                return;
            };
            let lo = self.cov_bound(l, true, w, signed);
            let hi = self.cov_bound(r, false, w, signed);
            self.cov_call_op(op::RANGE, "", &[hv, cpi, lo, hi], void);
            return;
        }
        if wild && let Some((val, unk, _)) = const_planes(v) {
            let mask = if w >= 128 { u128::MAX } else { (1u128 << w) - 1 } & !unk;
            let a = self.cov_konst(val & mask);
            let m = self.cov_konst(mask);
            self.cov_call_op(op::WILD, "", &[hv, cpi, a, m], void);
            return;
        }
        let x = self.cov_math_expr(v);
        self.cov_call_op(op::RANGE, "", &[hv, cpi, x, x], void);
    }

    fn cov_decl_cross(
        &mut self,
        hv: ValueId,
        idx: u128,
        x: Symbol<'d>,
        cps: &std::collections::HashMap<sv_lang::SymbolId, u128>,
        file: &str,
        pos: &Pos,
    ) -> bool {
        let void = self.b.types().void();
        let all: Vec<_> = x.cover_cross_targets().collect();
        let targets: Vec<u128> = all
            .iter()
            .filter_map(|t| cps.get(&t.id()).copied())
            .collect();
        // A cross item that is no declared coverpoint (an implicit one) drops the whole cross.
        if targets.len() != all.len() || targets.is_empty() {
            return false;
        }
        let mut args = vec![hv];
        args.push(self.cov_konst(targets.len() as u128));
        for t in &targets {
            args.push(self.cov_konst(*t));
        }
        let (line, col) = pos.of(x);
        self.cov_call_op(
            op::CROSS,
            &format!("{}{SEP}{file}{SEP}{line}{SEP}{col}", x.name()),
            &args,
            void,
        );
        for o in x.cover_cross_options() {
            self.cov_option(hv, cov::SCOPE_CROSS + idx, o);
        }
        true
    }

    /// A call of a built-in covergroup method: `sample`, `get_inst_coverage`, ...
    pub(crate) fn cov_method(
        &mut self,
        e: Expression<'d>,
        sub: Symbol<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let parent = sub.parent()?;
        if parent.kind() != YK::CovergroupBody {
            return None;
        }
        let sp = e.source_range();
        let recv = e.call_this_class();
        let Some(recv) = recv else {
            self.unsup(sp, "covergroup method call without a receiver");
            return Some(self.poison(ty));
        };
        let cgty = recv.expr_type()?.canonical();
        let cg = cgty.as_symbol();
        let h = self.expr(recv);
        let hv = self.cov_u128_of(h);
        let void = self.b.types().void();
        self.set_loc(sp);
        let name = sub.name();
        Some(match &*name {
            "sample" => {
                self.cov_sample(cg, hv, e);
                self.cov_call_op(op::NOP, "", &[], void)
            }
            "get_inst_coverage" => {
                let real = self.b.types().real();
                let r = self.cov_call_op(op::INST_COV, "", &[hv], real);
                self.convert(r, ty)
            }
            "get_coverage" => {
                let real = self.b.types().real();
                let (merge, tw) = self.cov_type_options(body_of(cg)?);
                let m = self.cov_konst(merge);
                let w = self.cov_konst(tw);
                let r = self.cov_call_op(op::TYPE_COV, &cg.hierarchical_path(), &[m, w], real);
                self.convert(r, ty)
            }
            "start" | "stop" => {
                let opc = if name == "start" { op::START } else { op::STOP };
                self.cov_call_op(opc, "", &[hv], void)
            }
            "set_inst_name" => {
                let nm = e
                    .operands()
                    .last()
                    .and_then(|a| a.constant_value())
                    .and_then(|c| c.as_str().map(str::to_string))
                    .unwrap_or_default();
                self.cov_call_op(op::SETNAME, &nm, &[hv], void)
            }
            _ => {
                self.unsup(sp, &format!("covergroup method '{name}'"));
                self.poison(ty)
            }
        })
    }

    /// `cg.sample(args)`: evaluate the coverpoints and hand the values to the runtime.
    fn cov_sample(&mut self, cg: Symbol<'d>, hv: ValueId, e: Expression<'d>) {
        let Some(body) = body_of(cg) else { return };
        // Sample arguments (`with function sample(int x)`) are locals of the coverpoint
        // expressions.
        if let Some(sample) = body.members().find(|m| m.name() == "sample") {
            let formals: Vec<Symbol<'d>> = sample.subroutine_arguments().collect();
            let mut actuals = e.operands();
            if actuals.len() > formals.len() {
                actuals.remove(0);
            }
            let mut pairs = Vec::new();
            for (f, a) in formals.iter().zip(actuals.iter()) {
                let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                    continue;
                };
                let Ok(lty) = self.lty(&ft) else { continue };
                let v = self.expr(*a);
                let v = self.fit(v, lty);
                pairs.push((*f, v, lty));
            }
            for (f, v, lty) in pairs {
                let l = self.b.local(f.name(), lty);
                self.b.write(carc_ir::Place::Local(l), v, carc_ir::WriteKind::Blocking);
                self.locals.insert(f.id(), (l, lty));
                // The covergroup's own copy of the argument symbol (a member of the type).
                for g in cg.members().filter(|m| m.kind() == YK::FormalArgument) {
                    if g.name() == f.name() {
                        self.locals.insert(g.id(), (l, lty));
                    }
                }
            }
        }
        let mut args = vec![hv];
        for m in body
            .members()
            .filter(|m| m.kind() == YK::Coverpoint && cov_cp_ok(*m))
        {
            let Some(ce) = m.coverpoint_coverage_expr() else {
                args.push(self.cov_konst(0));
                args.push(self.cov_konst(0));
                continue;
            };
            let v = self.cov_arg_expr(ce);
            let en = match m.coverpoint_iff_expr() {
                Some(i) => {
                    let c = self.expr(i);
                    let b1 = self.b.types().bits(1, false, false);
                    let c = self.fit(c, b1);
                    self.cov_u128_of(c)
                }
                None => self.cov_konst(1),
            };
            args.push(v);
            args.push(en);
        }
        let i32t = self.b.types().bits(32, false, false);
        let illegal = self.cov_call_op(op::SAMPLE, "", &args, i32t);
        let _ = illegal;
    }
}
