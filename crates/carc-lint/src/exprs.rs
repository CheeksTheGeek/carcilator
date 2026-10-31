// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A walk over every expression of the elaborated design, with the instance each belongs to.
//!
//! Verilator's expression-level warnings (V3Const, V3Width) see every expression of the
//! netlist whatever statement holds it; this gathers the roots slang keeps them under:
//! procedural blocks, subroutine bodies, continuous assignments, declaration initializers.

use sv_lang::kinds::{ExpressionKind, StatementKind, SymbolKind};
use sv_lang::{Expression, SemNode, Symbol};

use crate::ctx::Ctx;

/// One expression root and the hierarchical path of its enclosing instance.
pub struct Root<'a> {
    pub node: SemNode<'a>,
    pub inst: String,
    /// The scope's `... note: In instance` name (see `ScopeInfo::scope_note`).
    pub note: Option<String>,
    /// A parameter initializer (not a width-checked assignment context).
    pub in_param: bool,
}

fn collect<'a>(
    scope: Symbol<'a>,
    inst: &str,
    note: &Option<String>,
    out: &mut Vec<Root<'a>>,
    depth: u32,
) {
    for m in scope.members() {
        match m.kind() {
            SymbolKind::ProceduralBlock | SymbolKind::Subroutine => {
                if let Some(b) = m.body() {
                    out.push(Root {
                        node: b.as_sem_node(),
                        inst: inst.to_string(),
                        note: note.clone(),
                        in_param: false,
                    });
                }
            }
            SymbolKind::ContinuousAssign => {
                if let Some(e) = m.continuous_assign_assignment() {
                    out.push(Root {
                        node: e.as_sem_node(),
                        inst: inst.to_string(),
                        note: note.clone(),
                        in_param: false,
                    });
                }
            }
            SymbolKind::Parameter => {
                if let Some(e) = m.initializer() {
                    out.push(Root {
                        node: e.as_sem_node(),
                        inst: inst.to_string(),
                        note: note.clone(),
                        in_param: true,
                    });
                }
            }
            SymbolKind::Variable | SymbolKind::Net => {
                if let Some(e) = m.initializer() {
                    out.push(Root {
                        node: e.as_sem_node(),
                        inst: inst.to_string(),
                        note: note.clone(),
                        in_param: false,
                    });
                }
            }
            SymbolKind::ClassType if depth < 4 => collect(m, inst, note, out, depth + 1),
            _ => {}
        }
    }
}

/// Every expression root of the design (once per instance body).
pub fn roots<'a>(cx: &mut Ctx<'a>) -> Vec<Root<'a>> {
    let mut out = Vec::new();
    for sc in cx.scopes() {
        collect(sc.scope, &sc.inst, &sc.scope_note, &mut out, 0);
    }
    out
}

/// Call `f` on every expression under every root, with the root's instance path.
pub fn for_each_expr<'a>(cx: &mut Ctx<'a>, f: &mut dyn FnMut(&mut Ctx<'a>, Expression<'a>, &str)) {
    for_each_expr_in(cx, false, false, f)
}

/// [`for_each_expr`], optionally including parameter initializers and skipping everything
/// under a timing control (event expressions, which Verilator simplifies before its width pass).
pub fn for_each_expr_in<'a>(
    cx: &mut Ctx<'a>,
    with_params: bool,
    skip_timing: bool,
    f: &mut dyn FnMut(&mut Ctx<'a>, Expression<'a>, &str),
) {
    for r in roots(cx) {
        if r.in_param && !with_params {
            continue;
        }
        let mut found: Vec<Expression<'a>> = Vec::new();
        walk_valid(r.node, &mut found, skip_timing);
        for e in found {
            f(cx, e, &r.inst);
        }
    }
}

/// Collect the expressions under `n`, looking through slang's `Invalid` wrappers: a statement or
/// expression with an error anywhere inside is wrapped, and the elaboration errors carc ignores
/// (unknown system tasks, `$fflush;`) would otherwise hide a whole procedural block.
fn walk_valid<'a>(n: SemNode<'a>, out: &mut Vec<Expression<'a>>, skip_timing: bool) {
    if skip_timing && n.as_timing_control().is_some() {
        return;
    }
    if let Some(s) = n.as_statement() {
        if s.kind() == StatementKind::Invalid {
            if let Some(c) = s.invalid_child() {
                walk_valid(c.as_sem_node(), out, skip_timing);
            }
            return;
        }
    } else if let Some(e) = n.as_expression() {
        if e.kind() == ExpressionKind::Invalid {
            if let Some(c) = e.invalid_child() {
                walk_valid(c.as_sem_node(), out, skip_timing);
            }
            return;
        }
        out.push(e);
    }
    let kids = if let Some(s) = n.as_statement() {
        s.children_with_invalid()
    } else if let Some(e) = n.as_expression() {
        e.children_with_invalid()
    } else {
        crate::sem::kids(n)
    };
    for k in kids {
        walk_valid(k, out, skip_timing);
    }
}

/// `e` with slang's implicit conversions removed: the operand as the source wrote it, which is
/// what Verilator's width pass sees before it adds its own extensions.
pub fn unconverted<'d>(mut e: Expression<'d>) -> Expression<'d> {
    while e.kind() == ExpressionKind::Conversion && e.conversion_is_implicit() == Some(true) {
        match e.conversion_operand() {
            Some(o) => e = o,
            None => break,
        }
    }
    e
}
