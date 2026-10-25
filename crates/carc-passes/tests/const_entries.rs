// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Unit tests for the node-level `V3Const::constify*Edit` entry points and per-TREEOP-family
//! folds on single expressions taken from a reference dump (`arith`, pre-`const` stage).

use std::path::Path;

use carc_ast::{Ast, NodeId, NodeKind};
use carc_passes::{Ctx, v3_const};

fn load(name: &str) -> (Ast, NodeId, Ctx) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/const/arith/dump")
        .join(name);
    let mut ctx = Ctx::for_test();
    ctx.globals.assert_dtypes_resolved = true;
    let text = std::fs::read_to_string(p).unwrap();
    let (ast, root) = carc_ast::load::load_tree(&text, &mut ctx.diag.files).unwrap();
    (ast, root, ctx)
}

fn find(ast: &Ast, n: NodeId, kind: NodeKind) -> Option<NodeId> {
    if ast.kind(n) == kind {
        return Some(n);
    }
    for i in 1..=4 {
        let mut c = ast.op(n, i);
        while let Some(x) = c {
            if let Some(f) = find(ast, x, kind) {
                return Some(f);
            }
            c = ast.next(x);
        }
    }
    None
}

fn sub_of_consts(ast: &Ast, root: NodeId) -> NodeId {
    find(ast, root, NodeKind::Sub).expect("SUB of constants in fixture")
}

fn check_folds(f: fn(&mut Ast, NodeId, &mut Ctx) -> NodeId) {
    let (mut ast, root, mut ctx) = load("Varith_024_wraptop.tree");
    let sub = sub_of_consts(&ast, root);
    let r = f(&mut ast, sub, &mut ctx);
    assert_eq!(
        ast.kind(r),
        NodeKind::Const,
        "5 - 2 must fold to a constant"
    );
    assert_eq!(ast.const_data(r).num.to_uint(), 3);
}

#[test]
fn constify_params_edit_folds_expression() {
    check_folds(v3_const::constify_params_edit);
}

#[test]
fn constify_params_no_warn_edit_folds_expression() {
    check_folds(v3_const::constify_params_no_warn_edit);
}

#[test]
fn constify_generate_params_edit_folds_expression() {
    check_folds(v3_const::constify_generate_params_edit);
}

#[test]
fn constify_edit_folds_expression() {
    check_folds(v3_const::constify_edit);
}

#[test]
fn constify_expensive_edit_folds_expression() {
    check_folds(v3_const::constify_expensive_edit);
}
