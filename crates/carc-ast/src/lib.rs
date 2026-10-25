// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator AST: Verilator-equivalent node arena generated from nodes.spec.
//!
//! # Task 4 / Task 5 seam
//!
//! Task 4 (this layer) owns everything generated from `nodes.spec`: `NodeKind`,
//! `Group`, `NODE_INFO`, the `<Kind>Data` payload structs and `Visitor`.
//!
//! It also defines the minimum `Ast` the visitor needs, in this file only:
//! * `NodeId`: `NonZeroU32` index + 1 (so `Option<NodeId>` is 4 bytes);
//! * `Ast`: a bare `Vec<NodeKind>` with `new_node(kind)`, `kind(id)` and
//!   `accept(&mut dyn Visitor, id)`;
//! * `Ast::iterate_children`: a **no-op** (nodes have no children until Task 5).
//!
//! Task 5 extends `Ast` in place: it adds the op/next/back links, the file-line
//! parameter to `new_node`, replaces the body of `iterate_children` (with cursor
//! fix-up), and swaps the opaque placeholders of `data.rs` (`V3Number`,
//! `FileLineRef`, ...) for the real types. `Visitor`'s signature
//! (`&mut self, &mut Ast, NodeId`) is final.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod data;
pub mod kind;
pub mod visitor;

use std::num::NonZeroU32;

pub use data::*;
pub use kind::{
    Arity, FieldInfo, GROUP_INFO, Group, GroupInfo, NODE_INFO, NUM_GROUPS, NUM_KINDS, NodeInfo,
    NodeKind, PtrInfo,
};
pub use visitor::{AsVisitorDyn, Visitor};

/// Handle to a node in an [`Ast`] arena (index + 1, never zero).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    /// Handle for arena slot `index`.
    pub fn from_index(index: usize) -> NodeId {
        let v = u32::try_from(index + 1).expect("arena exceeds u32 ids");
        NodeId(NonZeroU32::new(v).expect("index + 1 is non-zero"))
    }

    /// Arena slot of this handle.
    pub fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

/// Minimal node store; Task 5 builds the real arena on this type.
#[derive(Default, Debug)]
pub struct Ast {
    kinds: Vec<NodeKind>,
}

impl Ast {
    /// Empty arena.
    pub fn new() -> Ast {
        Ast::default()
    }

    /// Allocate a node of `kind`.
    pub fn new_node(&mut self, kind: NodeKind) -> NodeId {
        let id = NodeId::from_index(self.kinds.len());
        self.kinds.push(kind);
        id
    }

    /// Kind of `id`.
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.kinds[id.index()]
    }

    /// Number of allocated nodes.
    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    /// Whether no node has been allocated.
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// Visit `id` with `v` (Verilator `nodep->accept(v)`).
    pub fn accept(&mut self, v: &mut dyn Visitor, id: NodeId) {
        let kind = self.kind(id);
        kind.dispatch(v, self, id);
    }

    /// Visit each child of `id` (Verilator `iterateChildren`). No-op until Task 5
    /// adds child links.
    pub fn iterate_children(&mut self, _v: &mut dyn Visitor, _id: NodeId) {}
}
