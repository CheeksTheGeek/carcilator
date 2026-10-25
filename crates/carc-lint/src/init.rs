// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CONTASSINIT: a variable with a declaration initializer that is also driven by a continuous
//! assignment.
//!
//! Verilator: V3Undriven.cpp:254 `UndrivenVarEntry::reportViolations`. The error is reported at
//! the initializer, with the location of the continuous assignment as a second context. It runs in
//! the V3Undriven pass, before V3Scope, so the `In instance` note is the first instance's path
//! even for the top module.
//!
//! Departures: only declaration initializers are considered (Verilator also pairs an `initial`
//! assignment with a continuous one when the variable has no declaration initializer), and
//! `initStaticp` is taken to be the declaration initializer expression.

use carc_util::Code;
use sv_lang::DriverKind;
use sv_lang::kinds::SymbolKind;

use crate::ctx::{Ctx, Loc, PH_UNDRIVEN, Seg};

pub fn run(cx: &mut Ctx<'_>) {
    let Some(analysis) = cx.analysis else { return };
    for sc in cx.scopes() {
        for v in sc.scope.members() {
            if v.kind() != SymbolKind::Variable {
                continue;
            }
            let Some(init) = v.initializer() else {
                continue;
            };
            let infos: Vec<_> = analysis.drivers(v).collect();
            let handles: Vec<_> = analysis.driver_handles(v).collect();
            let Some(cont) = infos.iter().zip(handles.iter()).find(|(i, _)| {
                i.kind() == DriverKind::Continuous
                    && !i.is_input_port()
                    && i.containing_symbol().kind() == SymbolKind::ContinuousAssign
            }) else {
                continue;
            };
            let (Some(il), Some(cl)) = (
                cx.loc_of(init.source_range().start, init.source_range().end),
                cx.loc_of(cont.1.source_range().start, cont.1.source_range().end),
            ) else {
                continue;
            };
            cx.phase = PH_UNDRIVEN;
            cx.group = 0;
            let name = v.name();
            cx.warn_segs(
                Code::E_CONTASSINIT,
                &il.file.clone(),
                il.line,
                il.col,
                il.len,
                Some(&sc.inst),
                &format!("Continuous assignment to variable with initial value: '{name}'"),
                vec![
                    Seg::More("... Location of variable initialization".into()),
                    Seg::Context(il.clone()),
                    Seg::Other(cl.clone(), "... Location of continuous assignment".into()),
                    Seg::Context(cl),
                ],
            );
        }
    }
}
