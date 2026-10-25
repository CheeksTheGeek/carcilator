// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `cloneTree` (V3Ast.cpp:912-959) and `cloneRelinkTree` (V3Ast.cpp:1233).
//!
//! Cloning copies each node's payload verbatim (`AstNode::clone()`), records
//! `clonep` both ways under a fresh global clone generation (`cloneClearTree`,
//! V3Ast.h:588), then rewrites every `ptr` field and `dtypep` whose target was cloned in
//! this generation to the clone (`cloneRelink()` of each node class). Pointers to nodes
//! outside the cloned tree are left alone.

use crate::{Ast, NodeId};

impl Ast {
    /// `clonep()`: the clone made by the most recent `clone_tree`, if `id` was part of it.
    pub fn clonep(&self, id: NodeId) -> Option<NodeId> {
        let h = self.h(id);
        if h.clone_cnt == self.clone_gbl {
            h.clonep
        } else {
            None
        }
    }

    /// `clonep(nodep)` setter (V3Ast.h:583).
    fn set_clonep(&mut self, id: NodeId, to: NodeId) {
        let gbl = self.clone_gbl;
        let h = self.hm(id);
        h.clonep = Some(to);
        h.clone_cnt = gbl;
    }

    /// `AstNode::clone()`: copy of the node alone (payload and dtype copied, no links).
    fn clone_node(&mut self, id: NodeId) -> NodeId {
        let src = self.h(id);
        let (kind, fl, dtype) = (src.kind, src.fileline, src.dtype);
        let new = self.new_node(kind, fl);
        self.hm(new).dtype = dtype;
        self.data[new.index()] = self.data[id.index()].clone();
        new
    }

    /// `cloneTreeIter` (V3Ast.cpp:912): clone one node and its children.
    fn clone_tree_iter(&mut self, id: NodeId) -> NodeId {
        let newp = self.clone_node(id);
        for i in 0..4 {
            if let Some(head) = self.h(id).ops[i] {
                let nh = self.clone_tree_iter_list(head);
                // newp->opNp(list): raw link, the list keeps its own headtail
                self.hm(newp).ops[i] = Some(nh);
                self.hm(nh).back = Some(newp);
            }
        }
        self.hm(newp).iter = 0;
        self.set_clonep(newp, id);
        self.set_clonep(id, newp);
        newp
    }

    /// `cloneTreeIterList` (V3Ast.cpp:930): clone a list, setting headtail.
    fn clone_tree_iter_list(&mut self, first: NodeId) -> NodeId {
        let mut newhead: Option<NodeId> = None;
        let mut newtail: Option<NodeId> = None;
        let mut old = Some(first);
        while let Some(o) = old {
            let newp = self.clone_tree_iter(o);
            self.hm(newp).headtail = None;
            self.hm(newp).back = newtail;
            if let Some(t) = newtail {
                self.hm(t).next = Some(newp);
            }
            if newhead.is_none() {
                newhead = Some(newp);
            }
            newtail = Some(newp);
            old = self.h(o).next;
        }
        let (h, t) = (newhead.unwrap(), newtail.unwrap());
        self.hm(h).headtail = Some(t);
        self.hm(t).headtail = Some(h);
        h
    }

    /// `cloneTree(cloneNextLink)` (V3Ast.cpp:944-959): deep copy of `id` (and its
    /// following nodes when `clone_next`). The copy is unlinked.
    pub fn clone_tree(&mut self, id: NodeId, clone_next: bool) -> NodeId {
        // cloneClearTree
        self.clone_gbl = self.clone_gbl.checked_add(1).expect("Rollover");
        let newp = if clone_next && self.h(id).next.is_some() {
            self.clone_tree_iter_list(id)
        } else {
            let n = self.clone_tree_iter(id);
            self.hm(n).next = None;
            self.hm(n).headtail = Some(n);
            n
        };
        self.hm(newp).back = None;
        self.clone_relink_tree(newp);
        newp
    }

    /// `cloneRelinkTree` (V3Ast.cpp:1233): retarget dtypes and `ptr` fields at clones.
    fn clone_relink_tree(&mut self, first: NodeId) {
        let gbl = self.clone_gbl;
        let mut cur = Some(first);
        while let Some(n) = cur {
            if let Some(d) = self.h(n).dtype {
                let h = self.h(d);
                if h.clone_cnt == gbl
                    && let Some(c) = h.clonep
                {
                    self.hm(n).dtype = Some(c);
                }
            }
            // cloneRelink(): every ptr field
            let hdr = &self.hdr;
            self.data[n.index()].for_each_ptr_mut(&mut |t| {
                let h = &hdr[t.index()];
                if h.clone_cnt == gbl
                    && let Some(c) = h.clonep
                {
                    *t = c;
                }
            });
            // AstConsArray::cloneRelink (V3AstNodes.cpp:1343): the copied map must point at the
            // cloned items, which are in the same order
            if self.kind(n) == crate::NodeKind::ConsArray {
                let mut itemp = self.op2p(n);
                let keys: Vec<u64> = self.cons_array_data(n).itemps.keys().copied().collect();
                for k in keys {
                    let it = itemp.expect("Cloned items out of order");
                    assert_eq!(
                        self.cons_array_item_data(it).index,
                        k,
                        "Cloned items out of order"
                    );
                    self.cons_array_data_mut(n).itemps.insert(k, it);
                    itemp = self.next(it);
                }
            }
            for i in 0..4 {
                if let Some(c) = self.h(n).ops[i] {
                    self.clone_relink_tree(c);
                }
            }
            cur = self.h(n).next;
        }
    }
}
