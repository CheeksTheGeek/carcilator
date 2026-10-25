// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3LifePost port against reference Verilator dumps.
//!
//! `AstVarScope::optimizeLifePost` is not printed by the tree dump, so the tests derive it
//! the way V3Delayed.cpp:615 sets it: both halves of every `shadow = orig` / `orig = shadow`
//! pair whose shadow variable is a `__Vdly__<name>` ShadowVar-scheme temporary.

use std::path::{Path, PathBuf};

use carc_ast::{Ast, NodeId, NodeKind, Visitor};
use carc_passes::{Ctx, v3_life_post};
use carc_passtest::{DiffOptions, check_pass, stage};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .join("dump")
}

struct MarkShadow;

impl Visitor for MarkShadow {
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        let lhs = ast.op(nodep, Ast::op_index(NodeKind::Assign, "lhsp").unwrap());
        let rhs = ast.op(nodep, Ast::op_index(NodeKind::Assign, "rhsp").unwrap());
        if let (Some(l), Some(r)) = (lhs, rhs)
            && ast.kind(l) == NodeKind::VarRef
            && ast.kind(r) == NodeKind::VarRef
        {
            let lv = ast.var_ref_data(l).var_scopep.unwrap();
            let rv = ast.var_ref_data(r).var_scopep.unwrap();
            let shadow = |ast: &Ast, v: NodeId| {
                let varp = ast.var_scope_data(v).varp.unwrap();
                ast.name(varp).starts_with("__Vdly__")
            };
            if shadow(ast, lv) || shadow(ast, rv) {
                ast.var_scope_data_mut(lv).optimize_life_post = true;
                ast.var_scope_data_mut(rv).optimize_life_post = true;
            }
        }
        ast.iterate_children(self, nodep);
    }
}

fn run(fix: &str, strict: bool) -> Result<(), String> {
    let dir = fixture(fix);
    let after = stage(&dir, "life_post", 0);
    let before = stage(&dir, "life", 0);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        ast.accept(&mut MarkShadow, root);
        v3_life_post::lifepost_all(ast, root, ctx);
    })
}

#[test]
fn life_post_shadow_pairs() {
    if let Err(e) = run("lifepost", false) {
        panic!("{e}");
    }
}

#[test]
fn life_post_strict_report() {
    let r = run("lifepost", true);
    eprintln!("strict: {} of 1 differ", usize::from(r.is_err()));
    if let Err(e) = r {
        panic!("{e}");
    }
}
