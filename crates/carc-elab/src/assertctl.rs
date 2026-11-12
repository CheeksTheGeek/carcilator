// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Assertion control (IEEE 1800-2023 20.11): `$assertcontrol` and its shorthands, and the
//! checks assertions make of the control state (`V3Assert.cpp` `AssertVisitor::visit(AstAssertCtl)`,
//! `assertOnCond`, `assertPassOnCond`, `assertFailOnCond`; the parser's fixed arguments are in
//! `verilog.y` `yD_ASSERTON` and neighbours). Levels and scope lists select the assertions a control
//! reaches (IEEE 1800-2023 20.11: `carcilator_rt::assertctl` scoped rules, `Design::assert_scoped`);
//! under `--no-lrm-sysio` they are parsed and ignored, as in Verilator: control is global.

use crate::expr::Lower;
use carc_ir::{Arg, AssertQuery, SysFn, ValueId};
use sv_lang::{Expression, SourceSpan};

/// `VAssertType`: concurrent, simple immediate, observed deferred, final deferred.
pub(crate) const CONCURRENT: u8 = 1;
pub(crate) const SIMPLE_IMMEDIATE: u8 = 2;
pub(crate) const OBSERVED_DEFERRED: u8 = 4;
pub(crate) const FINAL_DEFERRED: u8 = 8;
/// `VAssertDirectiveType`.
pub(crate) const ASSERT: u8 = 1;
pub(crate) const ASSUME: u8 = 4;
/// `ALL_ASSERT_TYPES`, and `UNIQUE | UNIQUE0 | PRIORITY`, which Verilator does not control.
const ALL_TYPES: i64 = 255;
const CASE_TYPES: i64 = 32 | 64 | 128;

impl<'d> Lower<'_, '_, 'd, '_> {
    /// A call of `$assertcontrol` (`ctl`, assertion types, directive types, levels, scopes) or
    /// one of the shorthands, which fix the control type and the masks.
    pub(crate) fn assert_ctl(
        &mut self,
        name: &str,
        sp: SourceSpan,
        args: &[Expression<'d>],
    ) -> ValueId {
        let void = self.b.types().void();
        let i32t = self.b.types().bits(32, true, false);
        let fixed = match name {
            "$asserton" => Some((3, 15)),
            "$assertoff" => Some((4, 15)),
            "$assertkill" => Some((5, 15)),
            "$assertpasson" => Some((6, 31)),
            "$assertpassoff" => Some((7, 31)),
            "$assertfailon" => Some((8, 31)),
            "$assertfailoff" => Some((9, 31)),
            "$assertnonvacuouson" => Some((10, 31)),
            "$assertvacuousoff" => Some((11, 31)),
            _ => None,
        };
        let given = |i: usize| {
            args.get(i)
                .copied()
                .filter(|a| a.kind() != sv_lang_kinds::ExpressionKind::EmptyArgument)
        };
        // `levels` and the scopes or assertions the control is limited to: operands 0 and 1.. of the
        // shorthands, 3 and 4.. of `$assertcontrol`.
        let first_scope = if fixed.is_some() { 1 } else { 4 };
        // (Verilator ignores them: control is global; `--no-lrm-sysio` keeps that.)
        let targets: Vec<String> = args
            .iter()
            .skip(first_scope)
            .filter(|_| self.cx.mode.lrm_sysio)
            .filter_map(|t| t.referenced_symbol().map(|s| s.hierarchical_path()))
            .collect();
        let levels = if fixed.is_some() { given(0) } else { given(3) };
        let (ctl, types, directives) = match fixed {
            Some((c, t)) => (self.b.sint(32, c), self.b.sint(32, t), 7u8),
            None => {
                let Some(c) = given(0) else {
                    self.unsup(sp, "$assertcontrol without a control type");
                    return self.b.uint(1, 0);
                };
                if let Some(k) = Self::const_i64(c)
                    && !(1..=11).contains(&k)
                {
                    self.unsup(
                        sp,
                        &format!(
                            "Bad $assertcontrol control_type '{k}' (IEEE 1800-2023 Table 20-5)"
                        ),
                    );
                    return self.b.uint(1, 0);
                }
                let t = match given(1) {
                    None => None,
                    Some(t) => match Self::const_i64(t) {
                        Some(k) if k != ALL_TYPES && k & CASE_TYPES != 0 => {
                            self.unsup(sp, "assert control assertion_type");
                            return self.b.uint(1, 0);
                        }
                        _ => Some(t),
                    },
                };
                let d = match given(2) {
                    None => 7,
                    Some(d) => match Self::const_i64(d) {
                        Some(k) => k as u8,
                        None => {
                            self.unsup(sp, "non-const assert directive type expression");
                            return self.b.uint(1, 0);
                        }
                    },
                };
                let cv = self.expr(c);
                let cv = self.convert(cv, i32t);
                let tv = match t {
                    Some(t) => {
                        let v = self.expr(t);
                        self.convert(v, i32t)
                    }
                    None => self.b.sint(32, ALL_TYPES),
                };
                (cv, tv, d)
            }
        };
        self.set_loc(sp);
        let mut operands = vec![Arg::Val(ctl), Arg::Val(types)];
        if !targets.is_empty() {
            // a scope list: the levels, then each target's hierarchical path as a string
            let lv = match levels {
                Some(l) => {
                    let v = self.expr(l);
                    self.convert(v, i32t)
                }
                None => self.b.sint(32, 0),
            };
            operands.push(Arg::Val(lv));
            let st = self.b.types().string();
            for t in targets {
                let v = self.b.konst(st, carc_ir::Const::Str(t));
                operands.push(Arg::Val(v));
            }
        }
        self.b.emit(
            void,
            carc_ir::Op::SysCall(SysFn::AssertCtl { directives }, operands),
        )
    }

    /// The control bit an assertion of `types`/`directives` consults (`assertCtlGet`).
    pub(crate) fn assert_ctl_get(
        &mut self,
        query: AssertQuery,
        types: u8,
        directives: u8,
    ) -> ValueId {
        if self.cx.mode.no_assert {
            let w = if query == AssertQuery::Kill { 32 } else { 1 };
            return self.b.uint(w, 0);
        }
        // The kill query is a counter (`assertCtlGet` returns uint32_t).
        let w = if query == AssertQuery::Kill { 32 } else { 1 };
        let bt = self.b.types().bits(w, false, false);
        self.b.emit(
            bt,
            carc_ir::Op::SysCall(
                SysFn::AssertCtlGet {
                    query,
                    types,
                    directives,
                    label: self.assert_label.clone().unwrap_or_default(),
                },
                Vec::new(),
            ),
        )
    }
}
