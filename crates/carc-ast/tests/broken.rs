// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `V3Broken` / `checkTree` style consistency checks.

use carc_ast::{Ast, NodeId, NodeKind};
use carc_util::FileLineId;

fn tree() -> (Ast, NodeId, NodeId, NodeId) {
    let mut ast = Ast::new();
    let fl = FileLineId::NONE;
    let b = ast.new_node(NodeKind::Begin, fl);
    let var = ast.new_node(NodeKind::Var, fl);
    ast.add_op1p(b, var);
    let r = ast.new_node(NodeKind::VarRef, fl);
    ast.var_ref_data_mut(r).varp = Some(var);
    ast.add_op2p(b, r);
    (ast, b, var, r)
}

#[test]
fn broken_accepts_good_tree() {
    let (ast, b, _, _) = tree();
    ast.broken_check().unwrap();
    ast.broken_check_tree(b).unwrap();
}

#[test]
fn broken_detects_dangling_ptr() {
    let (mut ast, _, _, r) = tree();
    ast.var_ref_data_mut(r).varp = Some(NodeId::from_index(9999));
    let e = ast.broken_check().unwrap_err();
    assert!(e.contains("varp"), "{e}");
}

#[test]
fn broken_detects_deleted_target() {
    let (mut ast, _, var, r) = tree();
    let (v, link) = ast.unlink_fr_back(var);
    link.discard();
    ast.delete_tree(v);
    let e = ast.broken_check().unwrap_err();
    assert!(e.contains("varp") && e.contains("Deleted"), "{e}");
    let _ = r;
}

#[test]
fn broken_tree_detects_ptr_outside_tree() {
    let (mut ast, b, _, r) = tree();
    let other = ast.new_node(NodeKind::Var, FileLineId::NONE);
    ast.var_ref_data_mut(r).varp = Some(other);
    ast.broken_check().unwrap();
    let e = ast.broken_check_tree(b).unwrap_err();
    assert!(e.contains("varp"), "{e}");
}

#[test]
fn broken_detects_bad_back() {
    let (mut ast, b, var, _) = tree();
    ast.test_corrupt_back(var, None);
    let e = ast.broken_check_tree(b).unwrap_err();
    assert!(e.contains("back"), "{e}");
}
