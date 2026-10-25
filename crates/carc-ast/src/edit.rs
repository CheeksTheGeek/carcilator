// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tree editing, a line-by-line port of the V3Ast.cpp primitives. Each function cites the
//! C++ it ports. The iterator-fixup semantics (`m_iterpp`) are kept: editing the node an
//! `iterate_and_next` loop is sitting on moves that loop's cursor exactly as Verilator does.

use crate::{Arity, Ast, NodeData, NodeId, NodeKind};

/// Which link of `backp` pointed at the unlinked node (`VNRelinker::m_chg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelinkKind {
    /// Nothing recorded.
    None,
    /// `backp->nextp()`
    Next,
    /// `backp->op<n>p()`, n in 1..=4
    Op(u8),
}

/// `VNRelinker` (V3Ast.h): remembers where an unlinked node was so a replacement can be
/// put back. Consumed by [`Relinker::relink`]; dropping one that was never used is a bug
/// (the tree lost a child), caught in debug builds.
#[must_use = "an unlinked node must be relinked or the relinker discarded explicitly"]
#[derive(Debug)]
pub struct Relinker {
    oldp: Option<NodeId>,
    backp: Option<NodeId>,
    iter: u32,
    chg: RelinkKind,
}

impl Relinker {
    /// A relinker that points nowhere (`VNRelinker()`).
    pub fn empty() -> Relinker {
        Relinker {
            oldp: None,
            backp: None,
            iter: 0,
            chg: RelinkKind::None,
        }
    }

    /// The node that was unlinked.
    pub fn oldp(&self) -> Option<NodeId> {
        self.oldp
    }

    /// `relink(newp)`: put `newp` where the old node was.
    pub fn relink(mut self, ast: &mut Ast, newp: NodeId) {
        ast.relink(&mut self, newp);
    }

    /// Give up on relinking (the removed node is being deleted for good).
    pub fn discard(mut self) {
        self.backp = None;
    }
}

impl Drop for Relinker {
    fn drop(&mut self) {
        if self.backp.is_some() && !std::thread::panicking() {
            debug_assert!(false, "Relinker dropped without relink() or discard()");
        }
    }
}

impl Ast {
    /// `addNext<AstNode,AstNode>` (V3Ast.cpp:401-439): append list `newp` after the end of
    /// the list containing `nodep` and return the head (`newp` when `nodep` is `None`).
    pub fn add_next(&mut self, nodep: Option<NodeId>, newp: NodeId) -> NodeId {
        let Some(nodep) = nodep else { return newp };
        // Find end of old list
        let mut oldtailp = nodep;
        if self.h(oldtailp).next.is_some() {
            if let Some(ht) = self.h(oldtailp).headtail {
                oldtailp = ht; // This=beginning of list, jump to end
                debug_assert!(
                    self.h(oldtailp).next.is_none(),
                    "headtail says it shouldn't"
                );
            } else {
                // occasionally passed an addNext in the middle of a list
                while let Some(n) = self.h(oldtailp).next {
                    oldtailp = n;
                }
            }
        }
        // Link it in
        self.hm(oldtailp).next = Some(newp);
        self.hm(newp).back = Some(oldtailp);
        // New tail needs the head
        let newtailp = self.h(newp).headtail.expect("headtail set on new node");
        let headp = self.h(oldtailp).headtail.expect("headtail set on tail");
        self.hm(oldtailp).headtail = None; // May be written again as new head
        self.hm(newp).headtail = None; // May be written again as new tail
        self.hm(newtailp).headtail = Some(headp);
        self.hm(headp).headtail = Some(newtailp);
        self.edit_count_inc(newp);
        nodep
    }

    /// `addNext(AstNode*, AstNode*)` where both may be null (verilog.y idiom).
    pub fn add_next_null(&mut self, nodep: Option<NodeId>, newp: Option<NodeId>) -> Option<NodeId> {
        match newp {
            None => nodep,
            Some(n) => Some(self.add_next(nodep, n)),
        }
    }

    /// `addNextHere` (V3Ast.cpp:441-488): splice `newp` (a node or list) right after `this`.
    pub fn add_next_here(&mut self, this: NodeId, newp: NodeId) {
        assert!(
            self.h(newp).back.is_none(),
            "New node (back) already assigned?"
        );
        self.edit_count_inc(newp);
        let addlastp = self.h(newp).headtail.expect("headtail set on new node");
        assert!(
            self.h(addlastp).next.is_none(),
            "Headtailp tail isn't at the tail"
        );
        // Forward links
        let oldnextp = self.h(this).next;
        self.hm(this).next = Some(newp);
        self.hm(addlastp).next = oldnextp;
        // Backward links
        if let Some(o) = oldnextp {
            self.hm(o).back = Some(addlastp);
        }
        self.hm(newp).back = Some(this);
        // Head/tail
        let oldheadtailp = self.h(this).headtail;
        self.hm(newp).headtail = None;
        self.hm(addlastp).headtail = None;
        if let Some(oht) = oldheadtailp {
            if oht == this {
                // this was one node
                self.hm(this).headtail = Some(addlastp);
                self.hm(addlastp).headtail = Some(oht);
            } else if oldnextp.is_none() {
                // this was tail
                self.hm(this).headtail = None;
                self.hm(oht).headtail = Some(addlastp);
                self.hm(addlastp).headtail = Some(oht);
            } // else is head, inserting into the middle: no other change
        }
    }

    /// `setOp<n>p` (V3Ast.cpp:490-540): put `newp` in the empty slot `n` (1..=4).
    pub fn set_op(&mut self, id: NodeId, n: usize, newp: NodeId) {
        assert!(
            self.h(id).ops[n - 1].is_none(),
            "Adding to non-empty, non-list op{n}"
        );
        assert!(self.h(newp).back.is_none(), "Adding already linked node");
        debug_assert!(
            self.h(newp).next.is_none() || self.op_arity(id, n) == Arity::List,
            "Adding list to non-list op{n}"
        );
        self.hm(id).ops[n - 1] = Some(newp);
        self.edit_count_inc(newp);
        self.hm(newp).back = Some(id);
    }

    /// `addOp<n>p` (V3Ast.cpp:542-580): append to the list in slot `n`.
    pub fn add_op(&mut self, id: NodeId, n: usize, newp: NodeId) {
        assert!(self.h(newp).back.is_none(), "Adding already linked node");
        match self.h(id).ops[n - 1] {
            None => self.set_op(id, n, newp),
            Some(head) => {
                self.add_next(Some(head), newp);
            }
        }
    }

    /// `prependOp<n>p` (V3Ast.cpp:582-620): insert at the front of the list in slot `n`.
    pub fn prepend_op(&mut self, id: NodeId, n: usize, newp: NodeId) {
        assert!(self.h(newp).back.is_none(), "Adding already linked node");
        match self.h(id).ops[n - 1] {
            None => self.set_op(id, n, newp),
            Some(head) => self.add_here_this_as_next(head, newp),
        }
    }

    pub fn set_op1p(&mut self, id: NodeId, newp: NodeId) {
        self.set_op(id, 1, newp)
    }
    pub fn set_op2p(&mut self, id: NodeId, newp: NodeId) {
        self.set_op(id, 2, newp)
    }
    pub fn set_op3p(&mut self, id: NodeId, newp: NodeId) {
        self.set_op(id, 3, newp)
    }
    pub fn set_op4p(&mut self, id: NodeId, newp: NodeId) {
        self.set_op(id, 4, newp)
    }
    pub fn add_op1p(&mut self, id: NodeId, newp: NodeId) {
        self.add_op(id, 1, newp)
    }
    pub fn add_op2p(&mut self, id: NodeId, newp: NodeId) {
        self.add_op(id, 2, newp)
    }
    pub fn add_op3p(&mut self, id: NodeId, newp: NodeId) {
        self.add_op(id, 3, newp)
    }
    pub fn add_op4p(&mut self, id: NodeId, newp: NodeId) {
        self.add_op(id, 4, newp)
    }
    pub fn prepend_op1p(&mut self, id: NodeId, newp: NodeId) {
        self.prepend_op(id, 1, newp)
    }
    pub fn prepend_op2p(&mut self, id: NodeId, newp: NodeId) {
        self.prepend_op(id, 2, newp)
    }
    pub fn prepend_op3p(&mut self, id: NodeId, newp: NodeId) {
        self.prepend_op(id, 3, newp)
    }
    pub fn prepend_op4p(&mut self, id: NodeId, newp: NodeId) {
        self.prepend_op(id, 4, newp)
    }

    /// `replaceWith` (V3Ast.cpp:622): put `newp` where `oldp` is. `oldp` is left unlinked
    /// (the caller deletes it); the iteration cursor, if any, moves to `newp`.
    pub fn replace_with(&mut self, oldp: NodeId, newp: NodeId) {
        let (_, link) = self.unlink_fr_back(oldp);
        link.relink(self, newp);
    }

    /// `replaceWithKeepDType`
    pub fn replace_with_keep_dtype(&mut self, oldp: NodeId, newp: NodeId) {
        self.dtype_from(newp, oldp);
        self.replace_with(oldp, newp);
    }

    fn find_chg(&self, backp: NodeId, oldp: NodeId) -> RelinkKind {
        let b = self.h(backp);
        if b.next == Some(oldp) {
            RelinkKind::Next
        } else if let Some(i) = b.ops.iter().position(|o| *o == Some(oldp)) {
            RelinkKind::Op(i as u8 + 1)
        } else {
            panic!("Unlink of node with back not pointing to it.");
        }
    }

    /// `unlinkFrBackWithNext(linkerp)` (V3Ast.cpp:644-708): remove `oldp` and everything
    /// after it in its list.
    pub fn unlink_fr_back_with_next_relinker(&mut self, oldp: NodeId) -> (NodeId, Relinker) {
        let backp = self
            .h(oldp)
            .back
            .expect("Node has no back, already unlinked?");
        self.edit_count_inc(oldp);
        let link = Relinker {
            oldp: Some(oldp),
            backp: Some(backp),
            iter: self.h(oldp).iter,
            chg: self.find_chg(backp, oldp),
        };
        self.unlink_with_next_body(oldp, backp);
        (oldp, link)
    }

    /// `unlinkFrBackWithNext(nullptr)`
    pub fn unlink_fr_back_with_next(&mut self, oldp: NodeId) -> NodeId {
        let backp = self
            .h(oldp)
            .back
            .expect("Node has no back, already unlinked?");
        self.edit_count_inc(oldp);
        self.find_chg(backp, oldp);
        self.unlink_with_next_body(oldp, backp);
        oldp
    }

    fn unlink_with_next_body(&mut self, oldp: NodeId, backp: NodeId) {
        if self.h(backp).next == Some(oldp) {
            self.hm(backp).next = None;
            // Old list gets truncated; new list becomes a list upon itself
            let mut oldtailp = self.h(backp).headtail;
            if oldtailp.is_none() {
                // In the middle of a list: no way to find head or tail in O(1)
                let mut t = oldp;
                while let Some(n) = self.h(t).next {
                    t = n;
                }
                oldtailp = Some(t);
            }
            let oldtailp = oldtailp.unwrap();
            // Create new head/tail of old list
            let oldheadp = self.h(oldtailp).headtail.expect("tail has headtail");
            let b = self.h(oldp).back.unwrap();
            self.hm(oldheadp).headtail = Some(b);
            self.hm(b).headtail = Some(oldheadp);
            // Create new head/tail of extracted list
            self.hm(oldp).headtail = Some(oldtailp);
            self.hm(oldtailp).headtail = Some(oldp);
        } else {
            let i = self
                .h(backp)
                .ops
                .iter()
                .position(|o| *o == Some(oldp))
                .expect("op link");
            self.hm(backp).ops[i] = None;
        }
        // Relink
        self.hm(oldp).back = None;
        // Iterator fixup
        let it = self.h(oldp).iter;
        if it != 0 {
            self.cursors[it as usize - 1] = None;
            self.hm(oldp).iter = 0;
        }
    }

    /// `unlinkFrBack(linkerp)` (V3Ast.cpp:710-780): remove just `oldp`; the returned
    /// [`Relinker`] puts a replacement in its place. A cursor sitting on `oldp` is parked
    /// (null) until `relink`, which moves it to the new node.
    pub fn unlink_fr_back(&mut self, oldp: NodeId) -> (NodeId, Relinker) {
        let backp = self
            .h(oldp)
            .back
            .expect("Node has no back, already unlinked?");
        let chg = self.find_chg(backp, oldp);
        let mut link = Relinker {
            oldp: Some(oldp),
            backp: Some(backp),
            iter: 0,
            chg,
        };
        let it = self.h(oldp).iter;
        if it != 0 {
            // Assumes we will always relink() if want to keep iterating
            link.iter = it;
            self.cursors[it as usize - 1] = None;
            self.hm(oldp).iter = 0;
        }
        self.unlink_body(oldp, backp);
        (oldp, link)
    }

    /// `unlinkFrBack(nullptr)`: remove just `oldp`; a cursor sitting on it advances to its
    /// old successor.
    pub fn unlink_fr_back_nolink(&mut self, oldp: NodeId) -> NodeId {
        let backp = self
            .h(oldp)
            .back
            .expect("Node has no back, already unlinked?");
        self.find_chg(backp, oldp);
        self.unlink_body(oldp, backp);
        oldp
    }

    fn unlink_body(&mut self, oldp: NodeId, backp: NodeId) {
        self.edit_count_inc(oldp);
        let oldnext = self.h(oldp).next;
        if self.h(backp).next == Some(oldp) {
            // This node gets removed from middle (or tail) of list
            self.hm(backp).next = oldnext;
            if let Some(n) = oldnext {
                self.hm(n).back = Some(backp);
            }
            // If it was a tail, back becomes new tail
            if let Some(ht) = self.h(oldp).headtail {
                self.hm(backp).headtail = Some(ht);
                self.hm(ht).headtail = Some(backp);
            }
        } else {
            let i = self
                .h(backp)
                .ops
                .iter()
                .position(|o| *o == Some(oldp))
                .expect("op link");
            self.hm(backp).ops[i] = oldnext;
            if let Some(newheadp) = oldnext {
                self.hm(newheadp).back = Some(backp);
                let ht = self.h(oldp).headtail;
                self.hm(newheadp).headtail = ht;
                self.hm(ht.expect("head has headtail")).headtail = Some(newheadp);
            }
        }
        // Iterator fixup: only if no linker, point to next in list
        let it = self.h(oldp).iter;
        if it != 0 {
            if let Some(n) = oldnext {
                self.hm(n).iter = it;
            }
            self.cursors[it as usize - 1] = oldnext;
            self.hm(oldp).iter = 0;
        }
        // Relink
        let h = self.hm(oldp);
        h.next = None;
        h.back = None;
        h.headtail = Some(oldp);
    }

    /// `relink` (V3Ast.cpp:782-826): put `newp` where the linker's node was.
    pub fn relink(&mut self, linker: &mut Relinker, newp: NodeId) {
        let backp = linker.backp.expect("Need non-empty linker");
        assert!(self.h(newp).back.is_none(), "New node already linked?");
        self.edit_count_inc(newp);
        match linker.chg {
            RelinkKind::Next => self.add_next_here(backp, newp),
            RelinkKind::Op(i) => self.relink_one_link(backp, i as usize - 1, newp),
            RelinkKind::None => panic!("Relink of node without any link to change."),
        }
        self.hm(newp).back = Some(backp);
        // Iterator fixup: follow links off the NEW node
        if linker.iter != 0 {
            self.hm(newp).iter = linker.iter;
            self.cursors[linker.iter as usize - 1] = Some(newp);
        }
        // Empty the linker so not used twice accidentally
        linker.backp = None;
    }

    /// `relinkOneLink` (V3Ast.cpp:828-853): `newp` (maybe a list) goes before whatever
    /// list was in op slot `slot` (0-based).
    fn relink_one_link(&mut self, backp: NodeId, slot: usize, newp: NodeId) {
        if let Some(point) = self.h(backp).ops[slot] {
            let newlistlastp = self.h(newp).headtail.expect("headtail set on new node");
            assert!(
                !(self.h(newlistlastp).next.is_some() && newlistlastp != newp),
                "Headtailp tail isn't at the tail"
            );
            let oldlistlastp = self.h(point).headtail.expect("old list headtail");
            assert!(
                !(self.h(oldlistlastp).next.is_some() && oldlistlastp != point),
                "Old headtailp tail isn't at the tail"
            );
            // Next links
            self.hm(newlistlastp).next = Some(point);
            self.hm(point).back = Some(newlistlastp);
            // Head/tail
            self.hm(point).headtail = None; // Old head
            self.hm(newlistlastp).headtail = None; // Old tail
            self.hm(newp).headtail = Some(oldlistlastp); // Head points to tail
            self.hm(oldlistlastp).headtail = Some(newp); // Tail points to head
        }
        self.hm(backp).ops[slot] = Some(newp);
    }

    /// `addHereThisAsNext` (V3Ast.cpp:855-907): `{back}->this->{next}` becomes
    /// `{back}->newp->this->{next}`; the whole list `newp` goes before `this`.
    pub fn add_here_this_as_next(&mut self, this: NodeId, newp: NodeId) {
        assert!(self.h(newp).back.is_none(), "New node already linked?");
        let backp = self
            .h(this)
            .back
            .expect("'this' node has no back, already unlinked?");
        let new_lastp = self
            .h(newp)
            .headtail
            .expect("m_headtailp not set on new node");
        self.edit_count_inc(this);
        // Common linkage
        self.hm(new_lastp).next = Some(this);
        self.hm(this).back = Some(new_lastp);
        self.hm(newp).back = Some(backp);
        self.hm(new_lastp).headtail = None;
        // Linkage dependent on position
        if self.h(backp).next == Some(this) {
            // 'this' not at the head: the new nodes sit in the middle
            self.hm(backp).next = Some(newp);
            self.hm(newp).headtail = None;
        } else {
            // 'this' at the head: newp becomes the head of that list
            let i = self
                .h(backp)
                .ops
                .iter()
                .position(|o| *o == Some(this))
                .expect("Don't know where newp should go");
            self.hm(backp).ops[i] = Some(newp);
            let tailp = self.h(this).headtail.expect("head has headtail");
            self.hm(this).headtail = None;
            self.hm(newp).headtail = Some(tailp);
            self.hm(tailp).headtail = Some(newp);
        }
        // Iterator fixup
        let nli = self.h(new_lastp).iter;
        if nli != 0 {
            self.cursors[nli as usize - 1] = Some(this);
        }
        let ti = self.h(this).iter;
        if ti != 0 {
            self.cursors[ti as usize - 1] = Some(newp);
            self.hm(this).iter = 0;
        }
    }

    // ---- deletion -------------------------------------------------------------

    /// `deleteNode` (V3Ast.cpp:974): free one unlinked node. The slot stays allocated with
    /// kind `Deleted` so stale ids are detectable.
    fn delete_node(&mut self, id: NodeId) {
        assert!(
            self.h(id).back.is_none(),
            "Delete called on node with backlink still set"
        );
        self.edit_count_inc(id);
        let it = self.h(id).iter;
        if it != 0 {
            // A loop was sitting on this node: it must not follow a dead id.
            self.cursors[it as usize - 1] = None;
        }
        let h = self.hm(id);
        h.kind = NodeKind::Deleted;
        h.next = None;
        h.headtail = None;
        h.ops = [None; 4];
        h.dtype = None;
        h.iter = 0;
        h.clonep = None;
        self.data[id.index()] = NodeData::Deleted;
    }

    /// `deleteTreeIter` (V3Ast.cpp:1000): delete a list of nodes, depth first.
    fn delete_tree_iter(&mut self, first: NodeId) {
        let mut cur = Some(first);
        while let Some(n) = cur {
            let nnext = self.h(n).next;
            for i in 0..4 {
                if let Some(c) = self.h(n).ops[i] {
                    self.delete_tree_iter(c);
                }
            }
            let h = self.hm(n);
            h.next = None;
            h.back = None;
            self.delete_node(n);
            cur = nnext;
        }
    }

    /// `deleteTree` (V3Ast.cpp:1016): delete `id`, its following list and all children.
    /// `id` must have been unlinked first.
    pub fn delete_tree(&mut self, id: NodeId) {
        assert!(
            self.h(id).back.is_none(),
            "Delete called on node with backlink still set"
        );
        self.edit_count_inc(id);
        self.delete_tree_iter(id);
    }

    /// `V3Global::pushDeletep`: defer deletion until [`Ast::do_deletes`].
    pub fn push_deletep(&mut self, id: NodeId) {
        self.deletes.push(id);
    }

    /// `V3Global::doDeletes`
    pub fn do_deletes(&mut self) {
        let list = std::mem::take(&mut self.deletes);
        for id in list {
            self.delete_tree(id);
        }
    }
}
