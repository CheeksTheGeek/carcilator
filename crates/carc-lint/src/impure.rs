// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IMPURE: a function or task kept out of line that touches state outside itself.
//!
//! Verilator: V3Task.cpp:1994 (`TaskVisitor::visit(AstNodeFTask)`), with the impure reason
//! computed by `TaskStateVisitor` (:60 `visit(AstVarRef)`, :175 `propagateImpureReason`). The first
//! variable reference in the body whose variable does not belong to the task makes it impure; a
//! pure task that calls an impure one inherits the callee's reference. Only tasks marked
//! `/* verilator no_inline_task */` are considered out of line (Verilator also keeps DPI imports,
//! recursive tasks and tasks called with non-variable `ref` arguments out of line). A reference to
//! a variable of the task's own interface instance is not external (:1795 `isIfaceLocalImpure`).
//!
//! Names follow V3Inline: a task of an inlined module is `<path>.<name>`, relative to the nearest
//! non-inlined (interface) ancestor, while a task of an interface instance is just `<name>`.
//!
//! Departures: out-of-line detection by pragma only; recursion is not detected (a recursive
//! task is skipped by the visited guard); reference order inside an assignment visits the right
//! side first like `AstNodeAssign`, other node kinds use slang's child order.

use std::collections::HashMap;

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, SymbolKind};
use sv_lang::{SemNode, Symbol, SymbolId};

use crate::ctx::{Ctx, Loc, PH_ORDER, Seg};
use crate::sem::kids;

type Reason<'a> = Option<(Symbol<'a>, Loc)>;

fn is_local(var: Symbol<'_>, task: Symbol<'_>) -> bool {
    let mut p = var.parent();
    while let Some(s) = p {
        if s.id() == task.id() {
            return true;
        }
        if matches!(
            s.kind(),
            SymbolKind::InstanceBody | SymbolKind::CompilationUnit | SymbolKind::Package
        ) {
            return false;
        }
        p = s.parent();
    }
    false
}

fn find<'a>(
    cx: &Ctx<'a>,
    task: Symbol<'a>,
    n: SemNode<'a>,
    calls: &mut Vec<Symbol<'a>>,
) -> Reason<'a> {
    if let Some(e) = n.as_expression() {
        if let Some(c) = e.call_subroutine() {
            calls.push(c);
        }
        if e.kind() == ExpressionKind::NamedValue
            && let Some(v) = e.referenced_symbol()
            && matches!(v.kind(), SymbolKind::Variable | SymbolKind::Net)
            && !is_local(v, task)
        {
            let r = e.source_range();
            if let Some(l) = cx.loc_of(r.start, r.end) {
                return Some((v, l));
            }
        }
    }
    let mut ks = kids(n);
    if n.as_expression()
        .is_some_and(|e| e.kind() == ExpressionKind::Assignment)
    {
        ks.reverse();
    }
    for k in ks {
        if let Some(r) = find(cx, task, k, calls) {
            return Some(r);
        }
    }
    None
}

fn impure<'a>(
    cx: &Ctx<'a>,
    task: Symbol<'a>,
    memo: &mut HashMap<SymbolId, Reason<'a>>,
    busy: &mut Vec<SymbolId>,
) -> Reason<'a> {
    let key = task.id();
    if let Some(r) = memo.get(&key) {
        return r.clone();
    }
    if busy.contains(&key) {
        return None;
    }
    busy.push(key.clone());
    let mut calls = Vec::new();
    let own = task
        .body()
        .and_then(|b| find(cx, task, b.as_sem_node(), &mut calls));
    let r = own.or_else(|| {
        calls
            .into_iter()
            .filter(|c| c.kind() == SymbolKind::Subroutine && c.id() != task.id())
            .find_map(|c| impure(cx, c, memo, busy))
    });
    busy.pop();
    memo.insert(key, r.clone());
    r
}

/// `inst` relative to the nearest non-inlined ancestor `note`.
fn rel_prefix(inst: &str, note: Option<&str>) -> String {
    match note {
        None => inst.to_string(),
        Some(n) => inst
            .strip_prefix(n)
            .unwrap_or("")
            .trim_start_matches('.')
            .to_string(),
    }
}

pub fn run(cx: &mut Ctx<'_>) {
    let mut memo = HashMap::new();
    for sc in cx.scopes() {
        for t in sc.scope.members() {
            if t.kind() != SymbolKind::Subroutine {
                continue;
            }
            let Some(text) = cx.syntax_text(t) else {
                continue;
            };
            if !text.contains("no_inline_task") {
                continue;
            }
            let Some((var, rloc)) = impure(cx, t, &mut memo, &mut Vec::new()) else {
                continue;
            };
            // A variable of the task's own interface instance is not external.
            if sc.scope_note.is_some()
                && var.parent().is_some_and(|p| p.id() == sc.scope.id())
                && sc.scope.parent().is_some()
                && sc.inst == sc.scope_note.clone().unwrap_or_default()
            {
                continue;
            }
            let Some(tloc) = cx.decl_loc(t) else { continue };
            let prefix = rel_prefix(&sc.inst, sc.scope_note.as_deref());
            let q = |name: &str, same_scope: bool| {
                if prefix.is_empty() || !same_scope {
                    format!("'{name}'")
                } else {
                    format!("'{prefix}.{name}'")
                }
            };
            let same = var.parent().is_some_and(|p| p.id() == sc.scope.id());
            cx.phase = PH_ORDER;
            cx.group = 0;
            cx.warn_segs(
                Code::IMPURE,
                &tloc.file.clone(),
                tloc.line,
                tloc.col,
                tloc.len,
                sc.scope_note.as_deref(),
                &format!(
                    "Unsupported: External variable referenced by non-inlined function/task: {}",
                    q(t.name(), true)
                ),
                vec![
                    Seg::Context(tloc.clone()),
                    Seg::Other(
                        rloc.clone(),
                        format!(
                            "... Location of the external reference: {}",
                            q(var.name(), same)
                        ),
                    ),
                    Seg::Context(rloc),
                ],
            );
        }
    }
}
