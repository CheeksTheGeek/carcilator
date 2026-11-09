// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Checkers (IEEE 1800-2023 clause 17).
//!
//! slang elaborates each checker instance as a scope whose members are the checker's variables,
//! procedures, assertions and nested instances, with the input formals already rewritten to the
//! actual arguments (the rewriting algorithm of 17.3, `F.4.2`). The instance is therefore
//! flattened into the enclosing definition (`defs::flatten`): one copy of every member per
//! instantiation, named `<instance>.<member>`. What slang does not rewrite is handled here:
//!
//! * an **output formal** is a variable of the instance; the instantiation behaves as a continuous
//!   assignment of it to the actual argument (17.3). `Item::CheckerOut` is that assignment;
//! * the **initial value of an output formal** (`output int ctr = 0`) is its variable's initialiser.

use crate::defs::{Item, lvalue_of};
use crate::expr::Cx;
use crate::expr::Lower;
use carc_ir::{Body, BodyBuilder, Idx, Place, ProcKind, Sensitivity, TypeTable, WriteKind};
use sv_lang::Symbol as SSym;
use sv_lang_kinds::SymbolKind as YK;

/// The formals of checker instance `inst` in declaration order, paired with the index of their
/// connection (`checker_instance_connections`).
pub(crate) fn formals<'d>(inst: SSym<'d>) -> Vec<(usize, SSym<'d>)> {
    inst.members()
        .filter(|m| matches!(m.kind(), YK::AssertionPort | YK::FormalArgument))
        .enumerate()
        .collect()
}

/// The items one checker instance adds to its definition: the output assignments.
pub(crate) fn out_items<'d>(inst: SSym<'d>) -> Vec<Item<'d>> {
    let conns: Vec<_> = inst.checker_instance_connections().collect();
    formals(inst)
        .into_iter()
        .filter(|(i, f)| {
            f.kind() == YK::FormalArgument && conns.get(*i).is_some_and(|c| c.actual().is_some())
        })
        .map(|(i, f)| Item::CheckerOut(inst, i, f))
        .collect()
}

/// `actual = formal`, re-evaluated whenever the formal changes.
pub(crate) fn lower_checker_out<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    inst: SSym<'d>,
    conn: usize,
    formal: SSym<'d>,
) -> (ProcKind, Sensitivity, Body) {
    let mut lw = Lower::new(cx, BodyBuilder::new(types));
    let actual = inst
        .checker_instance_connections()
        .nth(conn)
        .and_then(|c| c.actual())
        .and_then(|n| n.as_expression());
    if let (Some(actual), Some(&fv)) = (actual, lw.cx.info().var_of.get(&formal.id())) {
        let lhs = lvalue_of(actual);
        let ty = lw.cx.info().var_ty[fv.index()];
        lw.expr4 = lw.cx.expr4_item();
        if let Some((p, pty)) = lw.place(lhs) {
            let v = lw.b.read(Place::Var(fv), ty);
            let v = lw.fit(v, pty);
            lw.b.write(p, v, WriteKind::Blocking);
        }
        lw.expr4 = false;
    }
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}
