// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cloneTree` (V3Ast.cpp:912-959) and `cloneRelinkTree` (:1233).

use carc_ast::{Ast, NodeKind};
use carc_util::FileLineId;

#[test]
fn clone_remaps_ptrs() {
    let mut ast = Ast::new();
    let fl = FileLineId::NONE;
    let b = ast.new_node(NodeKind::Begin, fl);
    let var = ast.new_node(NodeKind::Var, fl);
    ast.var_data_mut(var).name = "x".into();
    ast.add_op1p(b, var);
    let r = ast.new_node(NodeKind::VarRef, fl);
    ast.var_ref_data_mut(r).varp = Some(var);
    ast.add_op2p(b, r);
    // A ref to something outside the cloned tree keeps pointing at the original.
    let outside = ast.new_node(NodeKind::Var, fl);
    let r2 = ast.new_node(NodeKind::VarRef, fl);
    ast.var_ref_data_mut(r2).varp = Some(outside);
    ast.add_op2p(b, r2);

    let nb = ast.clone_tree(b, false);
    assert_ne!(nb, b);
    assert_eq!(ast.back(nb), None);
    let nvar = ast.op1p(nb).unwrap();
    let nr = ast.op2p(nb).unwrap();
    assert_ne!(nvar, var);
    assert_eq!(ast.var_data(nvar).name, "x");
    assert_eq!(ast.var_ref_data(nr).varp, Some(nvar));
    let nr2 = ast.next(nr).unwrap();
    assert_eq!(ast.var_ref_data(nr2).varp, Some(outside));
    // The original is untouched.
    assert_eq!(ast.var_ref_data(r).varp, Some(var));
    assert_eq!(ast.op_list(b, 2), [r, r2]);
    assert_eq!(ast.op_list(nb, 2), [nr, nr2]);
}

#[test]
fn clone_next_flag() {
    let mut ast = Ast::new();
    let fl = FileLineId::NONE;
    let b = ast.new_node(NodeKind::Begin, fl);
    let a = ast.new_node(NodeKind::Const, fl);
    let c = ast.new_node(NodeKind::Const, fl);
    ast.add_op2p(b, a);
    ast.add_op2p(b, c);
    let one = ast.clone_tree(a, false);
    assert_eq!(ast.next(one), None);
    let both = ast.clone_tree(a, true);
    assert_eq!(ast.op_list_from(both).len(), 2);
}
