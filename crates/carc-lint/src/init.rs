// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CONTASSINIT: a variable with a declaration initializer that is also driven by a continuous
//! assignment; PROCASSINIT: one also written inside an `always` process.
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
use sv_lang::kinds::SymbolKind;
use sv_lang::{DriverKind, ProceduralBlockKind};

use crate::ctx::{Ctx, PH_UNDRIVEN, Seg};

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
            // V3Undriven.cpp:239,741: the first write inside an `always` (any flavour; `initial`
            // and `final` do not count) of a variable that has a declaration initializer.
            if let Some((_, h)) = infos.iter().zip(handles.iter()).find(|(i, _)| {
                i.kind() == DriverKind::Procedural && {
                    let c = i.containing_symbol();
                    c.kind() == SymbolKind::ProceduralBlock
                        && matches!(
                            c.procedural_block_procedure_kind(),
                            ProceduralBlockKind::Always
                                | ProceduralBlockKind::AlwaysComb
                                | ProceduralBlockKind::AlwaysFF
                                | ProceduralBlockKind::AlwaysLatch
                        )
                }
            }) && let (Some(il), Some(wl)) = (
                cx.loc_of(init.source_range().start, init.source_range().end),
                cx.loc_of(h.source_range().start, h.source_range().end),
            ) {
                cx.phase = PH_UNDRIVEN;
                cx.group = 0;
                let name = v.name();
                cx.warn_segs(
                    Code::PROCASSINIT,
                    &il.file.clone(),
                    il.line,
                    il.col,
                    il.len,
                    Some(&sc.inst),
                    &format!("Procedural assignment to declaration with initial value: '{name}'"),
                    vec![
                        Seg::More("... Location of variable initialization".into()),
                        Seg::Context(il.clone()),
                        Seg::Other(wl.clone(), "... Location of variable process write".into()),
                        Seg::More(
                            "... Perhaps should initialize instead using a reset in this process"
                                .into(),
                        ),
                        Seg::Context(wl),
                    ],
                );
            }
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
