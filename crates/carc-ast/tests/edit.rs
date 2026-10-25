// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Editing semantics of `Ast` (ports of V3Ast.cpp addNext/unlinkFrBack/relink/iterateAndNext).

use carc_ast::{Ast, NodeId, NodeKind, Visitor};
use carc_util::FileLineId;

fn mk(ast: &mut Ast, kind: NodeKind) -> NodeId {
    ast.new_node(kind, FileLineId::NONE)
}

/// Begin with `n` Const statements in op2 (stmtsp).
fn block(ast: &mut Ast, n: usize) -> (NodeId, Vec<NodeId>) {
    let b = mk(ast, NodeKind::Begin);
    let mut v = Vec::new();
    for _ in 0..n {
        let c = mk(ast, NodeKind::Const);
        ast.add_op2p(b, c);
        v.push(c);
    }
    (b, v)
}

struct Replace {
    order: Vec<NodeId>,
    target: NodeId,
    with: NodeId,
}
impl Visitor for Replace {
    fn visit_const(&mut self, ast: &mut Ast, id: NodeId) {
        self.order.push(id);
        if id == self.target {
            ast.replace_with(id, self.with);
            ast.delete_tree(id);
        }
    }
}

#[test]
fn replace_current_during_iteration() {
    let mut ast = Ast::new();
    let (b, v) = block(&mut ast, 3);
    let d = mk(&mut ast, NodeKind::Const);
    let mut r = Replace {
        order: vec![],
        target: v[1],
        with: d,
    };
    ast.iterate_children(&mut r, b);
    // The replacement is visited next, then the remainder of the list.
    assert_eq!(r.order, [v[0], v[1], d, v[2]]);
    assert_eq!(ast.op_list(b, 2), [v[0], d, v[2]]);
    ast.broken_check().unwrap();
}

struct DelNext {
    order: Vec<NodeId>,
    victim: NodeId,
    at: NodeId,
}
impl Visitor for DelNext {
    fn visit_const(&mut self, ast: &mut Ast, id: NodeId) {
        self.order.push(id);
        if id == self.at {
            let v = ast.unlink_fr_back_nolink(self.victim);
            ast.delete_tree(v);
        }
    }
}

#[test]
fn delete_next_during_iteration() {
    let mut ast = Ast::new();
    let (b, v) = block(&mut ast, 3);
    let mut d = DelNext {
        order: vec![],
        victim: v[1],
        at: v[0],
    };
    ast.iterate_children(&mut d, b);
    assert_eq!(d.order, [v[0], v[2]]);
    assert_eq!(ast.op_list(b, 2), [v[0], v[2]]);
    ast.broken_check().unwrap();
}

#[test]
fn delete_current_during_iteration() {
    let mut ast = Ast::new();
    let (b, v) = block(&mut ast, 3);
    let mut d = DelNext {
        order: vec![],
        victim: v[1],
        at: v[1],
    };
    ast.iterate_children(&mut d, b);
    // Cursor moves on to the old next.
    assert_eq!(d.order, [v[0], v[1], v[2]]);
    assert_eq!(ast.op_list(b, 2), [v[0], v[2]]);
    assert_eq!(ast.kind(v[1]), NodeKind::Deleted);
    ast.broken_check().unwrap();
}

#[test]
fn unlink_relink_roundtrip() {
    let mut ast = Ast::new();
    let (b, v) = block(&mut ast, 4);
    for victim in 0..4 {
        let (n, link) = ast.unlink_fr_back(v[victim]);
        assert_eq!(n, v[victim]);
        assert_eq!(ast.back(n), None);
        assert_eq!(ast.op_list(b, 2).len(), 3);
        ast.broken_check().unwrap();
        link.relink(&mut ast, n);
        assert_eq!(ast.op_list(b, 2), v, "victim {victim}");
        ast.broken_check().unwrap();
    }
    // Unlink with the whole tail, then relink it.
    let (n, link) = ast.unlink_fr_back_with_next_relinker(v[1]);
    assert_eq!(ast.op_list(b, 2), [v[0]]);
    assert_eq!(ast.op_list_from(n), [v[1], v[2], v[3]]);
    link.relink(&mut ast, n);
    assert_eq!(ast.op_list(b, 2), v);
    ast.broken_check().unwrap();
}

#[test]
fn add_next_and_prepend_keep_headtail() {
    let mut ast = Ast::new();
    let (b, v) = block(&mut ast, 2);
    let x = mk(&mut ast, NodeKind::Const);
    ast.prepend_op2p(b, x);
    let y = mk(&mut ast, NodeKind::Const);
    ast.add_op2p(b, y);
    assert_eq!(ast.op_list(b, 2), [x, v[0], v[1], y]);
    assert_eq!(ast.above(y), b);
    assert_eq!(ast.above(x), b);
    ast.broken_check().unwrap();
    // add_next_here in the middle
    let z = mk(&mut ast, NodeKind::Const);
    ast.add_next_here(v[0], z);
    assert_eq!(ast.op_list(b, 2), [x, v[0], z, v[1], y]);
    ast.broken_check().unwrap();
}
