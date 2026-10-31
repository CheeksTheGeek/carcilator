// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A walk over every expression of the elaborated design, with the instance each belongs to.
//!
//! Verilator's expression-level warnings (V3Const, V3Width) see every expression of the
//! netlist whatever statement holds it; this gathers the roots slang keeps them under:
//! procedural blocks, subroutine bodies, continuous assignments, declaration initializers.

use sv_lang::kinds::{ExpressionKind, SymbolKind};
use sv_lang::{Expression, SemNode, Symbol};

use crate::ctx::Ctx;
use crate::sem::walk;

/// One expression root and the hierarchical path of its enclosing instance.
pub struct Root<'a> {
    pub node: SemNode<'a>,
    pub inst: String,
}

fn collect<'a>(scope: Symbol<'a>, inst: &str, out: &mut Vec<Root<'a>>, depth: u32) {
    for m in scope.members() {
        match m.kind() {
            SymbolKind::ProceduralBlock | SymbolKind::Subroutine => {
                if let Some(b) = m.body() {
                    out.push(Root {
                        node: b.as_sem_node(),
                        inst: inst.to_string(),
                    });
                }
            }
            SymbolKind::ContinuousAssign => {
                if let Some(e) = m.continuous_assign_assignment() {
                    out.push(Root {
                        node: e.as_sem_node(),
                        inst: inst.to_string(),
                    });
                }
            }
            SymbolKind::Variable | SymbolKind::Net => {
                if let Some(e) = m.initializer() {
                    out.push(Root {
                        node: e.as_sem_node(),
                        inst: inst.to_string(),
                    });
                }
            }
            SymbolKind::ClassType if depth < 4 => collect(m, inst, out, depth + 1),
            _ => {}
        }
    }
}

/// Every expression root of the design (once per instance body).
pub fn roots<'a>(cx: &mut Ctx<'a>) -> Vec<Root<'a>> {
    let mut out = Vec::new();
    for sc in cx.scopes() {
        collect(sc.scope, &sc.inst, &mut out, 0);
    }
    out
}

/// Call `f` on every expression under every root, with the root's instance path.
pub fn for_each_expr<'a>(cx: &mut Ctx<'a>, f: &mut dyn FnMut(&mut Ctx<'a>, Expression<'a>, &str)) {
    for r in roots(cx) {
        let mut found: Vec<Expression<'a>> = Vec::new();
        walk(r.node, &mut |n: SemNode<'a>| {
            if let Some(e) = n.as_expression() {
                found.push(e);
            }
            true
        });
        for e in found {
            f(cx, e, &r.inst);
        }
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
