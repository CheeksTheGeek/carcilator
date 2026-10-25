// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `user1()..user4()` scratch slots (V3Ast.h `VNUser`, `VNUser1InUse`).

use carc_ast::{Ast, NodeKind};
use carc_util::FileLineId;

#[test]
#[should_panic(expected = "user1")]
fn user_inuse_collision_panics() {
    let ast = Ast::new();
    let _a = ast.user_in_use::<1, u32>();
    let _b = ast.user_in_use::<1, u32>();
}

#[test]
fn user_slot_released_on_drop() {
    let ast = Ast::new();
    drop(ast.user_in_use::<2, u32>());
    let _again = ast.user_in_use::<2, u32>();
    // Different slots coexist.
    let _other = ast.user_in_use::<3, bool>();
}

#[test]
fn user_clear_is_generation_bump() {
    let mut ast = Ast::new();
    let n = ast.new_node(NodeKind::Const, FileLineId::NONE);
    let mut u = ast.user_in_use::<1, u32>();
    let g0 = ast.user_generation(1);
    assert_eq!(u.get(n), 0);
    *u.get_mut(n) = 7;
    assert_eq!(u.get(n), 7);
    u.clear();
    assert_eq!(ast.user_generation(1), g0 + 1);
    assert_eq!(
        u.get(n),
        0,
        "clear forgets every value without touching the nodes"
    );
    *u.get_mut(n) = 9;
    drop(u);
    // A fresh acquisition never sees old values.
    let u2 = ast.user_in_use::<1, u32>();
    assert_eq!(u2.get(n), 0);
}
