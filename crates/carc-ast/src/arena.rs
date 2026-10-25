// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The node arena. Ports the link layout of `AstNode` (V3Ast.h:`m_nextp`, `m_backp`,
//! `m_headtailp`, `m_op1p..m_op4p`, `m_dtypep`, `m_fileline`, `m_iterpp`, `m_cloneCnt`,
//! `m_clonep`, `m_editCount`) as a struct-of-arrays store addressed by [`NodeId`].
//!
//! Pointers become `Option<NodeId>`; the iterator-fixup pointer `m_iterpp` (a `AstNode**`
//! into a C++ stack frame) becomes an index into [`Ast::cursors`], a stack of the
//! `niterp` variables of the active `iterateAndNext` loops.

use crate::user::UserSlot;
use crate::{Arity, NODE_INFO, NodeData, NodeId, NodeKind, Visitor};
use carc_util::FileLineId;
use std::sync::Arc;

/// Per-node link header (everything of `AstNode` except the typed payload).
#[derive(Clone, Debug)]
pub struct NodeHdr {
    pub(crate) kind: NodeKind,
    /// `m_nextp`
    pub(crate) next: Option<NodeId>,
    /// `m_backp`
    pub(crate) back: Option<NodeId>,
    /// `m_headtailp`: head->tail, tail->head, single node -> itself, middle -> None.
    pub(crate) headtail: Option<NodeId>,
    /// `m_op1p..m_op4p`
    pub(crate) ops: [Option<NodeId>; 4],
    /// `m_dtypep`
    pub(crate) dtype: Option<NodeId>,
    /// `m_fileline`
    pub(crate) fileline: FileLineId,
    /// `m_iterpp`: 1 + index into `Ast::cursors`, 0 = none.
    pub(crate) iter: u32,
    /// `m_cloneCnt` / `m_clonep`
    pub(crate) clone_cnt: u32,
    pub(crate) clonep: Option<NodeId>,
    /// `m_editCount`
    pub(crate) edit_count: u32,
}

/// Node store with Verilator's tree-editing semantics (see edit.rs).
#[derive(Debug, Default)]
pub struct Ast {
    pub(crate) hdr: Vec<NodeHdr>,
    pub(crate) data: Vec<NodeData>,
    /// `niterp` variables of the active `iterate_and_next` loops (innermost last).
    pub(crate) cursors: Vec<Option<NodeId>>,
    /// `s_editCntGbl` / `s_editCntLast`
    pub(crate) edit_count: u32,
    pub(crate) edit_count_last: u32,
    /// `s_cloneCntGbl`
    pub(crate) clone_gbl: u32,
    /// `user1..user4` in-use state.
    pub(crate) user: [Arc<UserSlot>; 4],
    /// `V3Global::pushDeletep` queue.
    pub(crate) deletes: Vec<NodeId>,
    /// `userN` values as `AstNode::dump` prints them (`u1=..u4=`), see [`crate::DumpUser`].
    pub(crate) dump_users: std::collections::HashMap<NodeId, [Option<crate::DumpUser>; 4]>,
    /// Pointer labels (`(ABC)`) a loaded tree dump gave its nodes. `V3Global::m_ptrToId`
    /// is process-wide in Verilator, so the labels of one stage file depend on every
    /// earlier dump; [`Ast::dump_tree_file`] reuses these instead of numbering afresh.
    pub(crate) dump_labels: std::collections::HashMap<NodeId, String>,
    /// Keys of loaded `detailed` basic dtypes whose raw `m_widthMin` is ambiguous in a dump
    /// (sized: raw 0 or raw == width print identically). A lookup that misses may reuse the
    /// other spelling of such an entry (see `DTypeTable::find_create_same`).
    pub(crate) ambiguous_dtype_keys: std::collections::HashSet<crate::VBasicTypeKey>,
}

impl Ast {
    /// Empty arena.
    pub fn new() -> Ast {
        Ast::default()
    }

    /// Allocate a node of `kind` (Verilator `new AstX{fl}`): a one-node list, no
    /// children, no dtype.
    pub fn new_node(&mut self, kind: NodeKind, fl: FileLineId) -> NodeId {
        assert!(kind != NodeKind::Deleted, "cannot create a Deleted node");
        let id = NodeId::from_index(self.hdr.len());
        self.edit_count += 1;
        self.hdr.push(NodeHdr {
            kind,
            next: None,
            back: None,
            headtail: Some(id),
            ops: [None; 4],
            dtype: None,
            fileline: fl,
            iter: 0,
            clone_cnt: 0,
            clonep: None,
            edit_count: self.edit_count,
        });
        self.data.push(NodeData::new(kind));
        id
    }

    pub(crate) fn h(&self, id: NodeId) -> &NodeHdr {
        &self.hdr[id.index()]
    }

    pub(crate) fn hm(&mut self, id: NodeId) -> &mut NodeHdr {
        &mut self.hdr[id.index()]
    }

    /// `editCountInc()`
    pub(crate) fn edit_count_inc(&mut self, id: NodeId) {
        self.edit_count += 1;
        self.hdr[id.index()].edit_count = self.edit_count;
    }

    /// Kind of `id` (`NodeKind::Deleted` for a freed slot).
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.h(id).kind
    }

    /// Number of arena slots ever allocated (including deleted ones).
    pub fn len(&self) -> usize {
        self.hdr.len()
    }

    /// Whether no node has been allocated.
    pub fn is_empty(&self) -> bool {
        self.hdr.is_empty()
    }

    /// Whether `id` is a valid, not deleted slot.
    pub fn is_live(&self, id: NodeId) -> bool {
        self.hdr
            .get(id.index())
            .is_some_and(|h| h.kind != NodeKind::Deleted)
    }

    /// All live node ids in allocation order.
    pub fn live_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        (0..self.hdr.len())
            .map(NodeId::from_index)
            .filter(|&i| self.hdr[i.index()].kind != NodeKind::Deleted)
    }

    /// `fileline()`
    pub fn fileline(&self, id: NodeId) -> FileLineId {
        self.h(id).fileline
    }

    /// `fileline(FileLine*)`
    pub fn set_fileline(&mut self, id: NodeId, fl: FileLineId) {
        self.hm(id).fileline = fl;
    }

    /// `dtypep()`
    pub fn dtype(&self, id: NodeId) -> Option<NodeId> {
        self.h(id).dtype
    }

    /// `dtypep(AstNodeDType*)`
    pub fn set_dtype(&mut self, id: NodeId, dtype: Option<NodeId>) {
        self.hm(id).dtype = dtype;
    }

    /// `dtypeFrom(fromp)`: copy the dtype of `from` to `id`.
    pub fn dtype_from(&mut self, id: NodeId, from: NodeId) {
        let d = self.h(from).dtype;
        self.hm(id).dtype = d;
    }

    /// `nextp()`
    pub fn next(&self, id: NodeId) -> Option<NodeId> {
        self.h(id).next
    }

    /// `backp()`
    pub fn back(&self, id: NodeId) -> Option<NodeId> {
        self.h(id).back
    }

    /// `m_headtailp` (only meaningful at the head or tail of a list).
    pub fn headtail(&self, id: NodeId) -> Option<NodeId> {
        self.h(id).headtail
    }

    /// `editCount()`
    pub fn edit_count(&self, id: NodeId) -> u32 {
        self.h(id).edit_count
    }

    /// `editCountGbl()`
    pub fn edit_count_global(&self) -> u32 {
        self.edit_count
    }

    /// `editCountLast()`
    pub fn edit_count_last(&self) -> u32 {
        self.edit_count_last
    }

    /// `editCountSetLast()`
    pub fn edit_count_set_last(&mut self) {
        self.edit_count_last = self.edit_count;
    }

    /// Op slot `n` (1..=4), i.e. `op1p()..op4p()`.
    pub fn op(&self, id: NodeId, n: usize) -> Option<NodeId> {
        self.h(id).ops[n - 1]
    }

    pub fn op1p(&self, id: NodeId) -> Option<NodeId> {
        self.op(id, 1)
    }
    pub fn op2p(&self, id: NodeId) -> Option<NodeId> {
        self.op(id, 2)
    }
    pub fn op3p(&self, id: NodeId) -> Option<NodeId> {
        self.op(id, 3)
    }
    pub fn op4p(&self, id: NodeId) -> Option<NodeId> {
        self.op(id, 4)
    }

    /// Slot number (1..=4) of the accessor `name` of `kind` (e.g. `"stmtsp"`), after
    /// derived-class aliases. `None` if the kind has no such accessor.
    pub fn op_index(kind: NodeKind, name: &str) -> Option<usize> {
        NODE_INFO[kind as usize]
            .op_names
            .iter()
            .position(|n| *n == name)
            .map(|i| i + 1)
    }

    /// The nodes of the list starting at `first`, following `nextp()`.
    pub fn op_list_from(&self, first: NodeId) -> Vec<NodeId> {
        let mut v = Vec::new();
        let mut cur = Some(first);
        while let Some(n) = cur {
            v.push(n);
            cur = self.h(n).next;
        }
        v
    }

    /// The list in op slot `n` of `id` (empty if the slot is empty).
    pub fn op_list(&self, id: NodeId, n: usize) -> Vec<NodeId> {
        self.op(id, n)
            .map(|f| self.op_list_from(f))
            .unwrap_or_default()
    }

    /// `firstAbovep()`: the parent/previous node when `id` is first in its list.
    pub fn first_above(&self, id: NodeId) -> Option<NodeId> {
        match self.h(id).back {
            Some(b) if self.h(b).next != Some(id) => Some(b),
            _ => None,
        }
    }

    /// `abovep()` (V3Ast.cpp:139): the parent of the list `id` is in. Only allowed on the
    /// first or last node of a list.
    pub fn above(&self, id: NodeId) -> NodeId {
        let first = self.first_above(id).is_some();
        assert!(
            self.h(id).next.is_none() || first,
            "above() not allowed when in midlist"
        );
        let firstp = if first {
            id
        } else {
            self.h(id).headtail.expect("tail has headtail")
        };
        self.h(firstp).back.expect("above(): list has no parent")
    }

    /// `abovep()` returning `None` for a root.
    pub fn above_opt(&self, id: NodeId) -> Option<NodeId> {
        let first = self.first_above(id).is_some();
        assert!(
            self.h(id).next.is_none() || first,
            "above() not allowed when in midlist"
        );
        let firstp = if first { id } else { self.h(id).headtail? };
        self.h(firstp).back
    }

    /// `prevp()`: previous in the list, `None` for the head.
    pub fn prev(&self, id: NodeId) -> Option<NodeId> {
        match self.h(id).back {
            Some(b) if self.h(b).next == Some(id) => Some(b),
            _ => None,
        }
    }

    /// Arity of op slot `n` for `id`'s kind.
    pub(crate) fn op_arity(&self, id: NodeId, n: usize) -> Arity {
        NODE_INFO[self.h(id).kind as usize].op_arity[n - 1]
    }

    /// `iterateChildren` (V3Ast.cpp:1096): visit every node of ops 1..4.
    pub fn iterate_children(&mut self, v: &mut dyn Visitor, id: NodeId) {
        for n in 1..=4 {
            // Re-read each slot: visiting a previous op may have edited this one.
            if let Some(first) = self.h(id).ops[n - 1] {
                self.iterate_and_next(v, first);
            }
        }
    }

    /// `iterateAndNext` (V3Ast.cpp:1121-1154). If `accept` replaces the node being
    /// visited the replacement is visited next; if it unlinks it, iteration continues
    /// at its old successor.
    pub fn iterate_and_next(&mut self, v: &mut dyn Visitor, first: NodeId) {
        let mut nodep = Some(first);
        while let Some(n) = nodep {
            let slot = self.cursors.len();
            self.cursors.push(Some(n));
            self.hm(n).iter = (slot + 1) as u32;
            self.accept(v, n);
            let niterp = self.cursors[slot];
            self.cursors.truncate(slot);
            // Perhaps node deleted inside accept
            let Some(ni) = niterp else { return };
            self.hm(ni).iter = 0;
            nodep = if ni != n { Some(ni) } else { self.h(ni).next };
        }
    }

    /// Visit `id` with `v` (Verilator `nodep->accept(v)`).
    pub fn accept(&mut self, v: &mut dyn Visitor, id: NodeId) {
        let kind = self.kind(id);
        kind.dispatch(v, self, id);
    }

    /// Test hook: overwrite `m_backp` to build an inconsistent tree.
    #[doc(hidden)]
    pub fn test_corrupt_back(&mut self, id: NodeId, back: Option<NodeId>) {
        self.hm(id).back = back;
    }
}
