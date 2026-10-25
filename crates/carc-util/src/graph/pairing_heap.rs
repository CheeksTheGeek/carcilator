// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3PairingHeap.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Pairing heap (max-heap) with increase-key and delete.  Fully deterministic: the order
//! in which equal keys are retrieved depends only on the operations performed.
//!
//! The C++ nodes are intrusive and keep a raw `m_ownerpp` back pointer to whichever `Link`
//! points at them.  Here nodes live in a [`HeapNodes`] arena (so a node can move between
//! heaps that share one arena, as the C++ allows) and the owner pointer is an [`Owner`]
//! naming the link slot: the heap root, or the `next`/`kids` link of another node.

/// Key with the `increase(update)` operation used by `PairingHeap::increaseKey`.
pub trait HeapKey: PartialOrd + Default {
    type Update;
    fn increase(&mut self, update: Self::Update);
}

/// Index of a node in a [`HeapNodes`] arena.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(pub u32);

/// Which link points at a node (`Node::m_ownerpp`).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Owner {
    None,
    Root,
    Next(NodeId),
    Kids(NodeId),
}

struct Node<K> {
    next: Option<NodeId>, // Next in list of sibling heaps
    kids: Option<NodeId>, // Head of list of child heaps
    owner: Owner,
    key: K,
}

/// Arena holding the nodes of any number of [`PairingHeap`]s.
pub struct HeapNodes<K: HeapKey> {
    nodes: Vec<Node<K>>,
}

impl<K: HeapKey> Default for HeapNodes<K> {
    fn default() -> Self {
        HeapNodes { nodes: Vec::new() }
    }
}

impl<K: HeapKey> HeapNodes<K> {
    pub fn new() -> Self {
        Self::default()
    }
    /// `Node::Node()`: a fresh unlinked node with a default key.
    pub fn new_node(&mut self) -> NodeId {
        self.nodes.push(Node {
            next: None,
            kids: None,
            owner: Owner::None,
            key: K::default(),
        });
        NodeId((self.nodes.len() - 1) as u32)
    }
    /// `Node::key()`
    pub fn key(&self, n: NodeId) -> &K {
        &self.n(n).key
    }
    /// Set the key of an unlinked node (done by `insert(node, key)`).
    pub fn set_key(&mut self, n: NodeId, key: K) {
        self.nm(n).key = key;
    }
    /// `Node::yank`: forget this node's links so it can be inserted into another heap.
    pub fn yank(&mut self, n: NodeId) {
        let nm = self.nm(n);
        nm.next = None;
        nm.kids = None;
        nm.owner = Owner::None;
    }

    fn n(&self, n: NodeId) -> &Node<K> {
        &self.nodes[n.0 as usize]
    }
    fn nm(&mut self, n: NodeId) -> &mut Node<K> {
        &mut self.nodes[n.0 as usize]
    }
    /// `Node::operator>`: `that.key < key`
    fn gt(&self, a: NodeId, b: NodeId) -> bool {
        self.n(b).key < self.n(a).key
    }

    // Link ops for Next/Kids slots (`Link::link` / `Link::unlink`)
    fn slot_get(&self, s: Owner) -> Option<NodeId> {
        match s {
            Owner::Next(p) => self.n(p).next,
            Owner::Kids(p) => self.n(p).kids,
            _ => unreachable!("not a node slot"),
        }
    }
    fn slot_set(&mut self, s: Owner, v: Option<NodeId>) {
        match s {
            Owner::Next(p) => self.nm(p).next = v,
            Owner::Kids(p) => self.nm(p).kids = v,
            _ => unreachable!("not a node slot"),
        }
    }
    /// `Link::link(targetp)`
    fn link(&mut self, s: Owner, target: Option<NodeId>) {
        self.slot_set(s, target);
        if let Some(t) = target {
            self.nm(t).owner = s;
        }
    }
    /// `Link::unlink()`
    fn unlink(&mut self, s: Owner) -> Option<NodeId> {
        let r = self.slot_get(s);
        if let Some(t) = r {
            self.nm(t).owner = Owner::None;
        }
        self.slot_set(s, None);
        r
    }

    /// Meld (merge) two heaps rooted at the given nodes, return the root of the new heap
    fn merge(&mut self, ap: NodeId, bp: NodeId) -> NodeId {
        if self.gt(ap, bp) {
            // bp goes under ap
            let k = self.unlink(Owner::Kids(ap));
            self.link(Owner::Next(bp), k);
            self.link(Owner::Kids(ap), Some(bp));
            return ap;
        } // else ap goes under bp
        let k = self.unlink(Owner::Kids(bp));
        self.link(Owner::Next(ap), k);
        self.link(Owner::Kids(bp), Some(ap));
        bp
    }

    /// Reduces the list of nodes starting at the given node into a single node
    fn reduce(&mut self, mut nodep: NodeId) -> NodeId {
        // If there is only one node in the list, then there is nothing to do
        if self.n(nodep).next.is_none() {
            return nodep;
        }
        // The result node
        let mut resultp: Option<NodeId> = None;
        // Pairwise merge the child nodes
        let mut cur = Some(nodep);
        while let Some(np) = cur {
            nodep = np;
            // Pop off the first nodes
            let ap = nodep;
            // If we have an odd number of nodes, prepend the unpaired one onto the result list
            if self.n(nodep).next.is_none() {
                self.link(Owner::Next(ap), resultp);
                resultp = Some(ap);
                break;
            }
            // Pop off the second nodes
            let bp = self.unlink(Owner::Next(nodep)).expect("second node");
            // Keep hold of the rest of the list
            cur = self.unlink(Owner::Next(bp));
            // Merge the current pair
            let mergedp = self.merge(ap, bp);
            // Prepend the merged pair to the result list
            self.link(Owner::Next(mergedp), resultp);
            resultp = Some(mergedp);
        }
        let mut resultp = resultp.expect("result");
        // Now merge-reduce the merged pairs
        while self.n(resultp).next.is_some() {
            // Pop first two results
            let ap = resultp;
            let bp = self.unlink(Owner::Next(resultp)).expect("second");
            // Keep hold of the rest of the list
            let rest = self.unlink(Owner::Next(bp));
            // Merge the current pair
            let mergedp = self.merge(ap, bp);
            // Prepend the merged pair to the result list
            self.link(Owner::Next(mergedp), rest);
            resultp = mergedp;
        }
        resultp
    }
}

/// `PairingHeap<T_Key>`: just the root pointer.
#[derive(Default)]
pub struct PairingHeap {
    root: Option<NodeId>,
}

impl PairingHeap {
    pub fn new() -> Self {
        PairingHeap { root: None }
    }

    pub fn empty(&self) -> bool {
        self.root.is_none()
    }

    fn set_slot<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>, s: Owner, v: Option<NodeId>) {
        match s {
            Owner::Root => self.root = v,
            Owner::None => unreachable!("node has no owner"),
            _ => nodes.slot_set(s, v),
        }
    }

    /// `Node::replaceWith`: make `newp` take the place of `n` in the tree
    fn replace_with<K: HeapKey>(
        &mut self,
        nodes: &mut HeapNodes<K>,
        n: NodeId,
        newp: Option<NodeId>,
    ) {
        let owner = nodes.n(n).owner;
        self.set_slot(nodes, owner, newp); // The owner pointer needs to point to the new node
        if let Some(np) = newp {
            nodes.nm(np).owner = owner; // The new node needs to point to its owner
        }
        nodes.nm(n).owner = Owner::None; // This node has no owner anymore
    }

    /// `insert(nodep, key)`
    pub fn insert_with_key<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>, n: NodeId, key: K) {
        nodes.set_key(n, key);
        self.insert(nodes, n);
    }

    /// `insert(nodep)`: key already set in the node
    pub fn insert<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>, n: NodeId) {
        // Just stick it at the front of the root list
        let old = self.root.take();
        nodes.link(Owner::Next(n), old);
        self.root = Some(n);
        nodes.nm(n).owner = Owner::Root;
    }

    /// Remove given node only from the heap it is contained in
    pub fn remove<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>, n: NodeId) {
        if nodes.n(n).next.is_none() {
            // If the node does not have siblings, replace it with its children (might be empty).
            let k = nodes.unlink(Owner::Kids(n));
            self.replace_with(nodes, n, k);
        } else if nodes.n(n).kids.is_none() {
            // If it has siblings but no children, replace it with the siblings.
            let s = nodes.unlink(Owner::Next(n));
            self.replace_with(nodes, n, s);
        } else {
            // If it has both siblings and children, reduce the children and splice that
            // reduced heap in place of this node
            let kids = nodes.unlink(Owner::Kids(n)).expect("kids");
            let reduced = nodes.reduce(kids);
            let s = nodes.unlink(Owner::Next(n));
            nodes.link(Owner::Next(reduced), s);
            self.replace_with(nodes, n, Some(reduced));
        }
    }

    /// Returns the largest element in the heap
    pub fn max<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>) -> Option<NodeId> {
        // Heap might be empty
        let root = self.root?;
        // If the root have siblings reduce them
        if nodes.n(root).next.is_some() {
            nodes.nm(root).owner = Owner::None;
            let r = nodes.reduce(root);
            self.root = Some(r);
            nodes.nm(r).owner = Owner::Root;
        }
        // The root element is the largest
        self.root
    }

    /// Returns the second-largest element in the heap.
    /// Only valid to call if `max` returned a valid element.
    pub fn second_max<K: HeapKey>(&mut self, nodes: &mut HeapNodes<K>) -> Option<NodeId> {
        let root = self.root.expect("'max' would have returned nullptr");
        assert!(nodes.n(root).next.is_none(), "'max' would have reduced");
        // If there are no children, there is no second element
        let kid = nodes.n(root).kids?;
        // If there are multiple children, reduce them
        if nodes.n(kid).next.is_some() {
            let k = nodes.unlink(Owner::Kids(root)).expect("kids");
            let r = nodes.reduce(k);
            nodes.link(Owner::Kids(root), Some(r));
        }
        // Return the now singular child, which is the second-largest element
        nodes.n(root).kids
    }

    /// Increase the key of the given node to the given new value
    pub fn increase_key<K: HeapKey>(
        &mut self,
        nodes: &mut HeapNodes<K>,
        n: NodeId,
        value: K::Update,
    ) {
        // Update the key
        nodes.nm(n).key.increase(value);
        // Increasing the key of the root is easy
        if Some(n) == self.root {
            return;
        }
        // Otherwise we do have a little work to do
        if nodes.n(n).kids.is_none() {
            // If the node has no children, replace it with its siblings (might be null)
            let s = nodes.unlink(Owner::Next(n));
            self.replace_with(nodes, n, s);
        } else if nodes.n(n).next.is_none() {
            // If the node has no siblings, replace it with its children
            let k = nodes.unlink(Owner::Kids(n));
            self.replace_with(nodes, n, k);
        } else {
            // The node has both children and siblings. Splice the first child in the place of the
            // node, and extract the rest of the children with the node
            let kidsp = nodes.unlink(Owner::Kids(n)).expect("kids");
            let kid_next = nodes.unlink(Owner::Next(kidsp));
            nodes.link(Owner::Kids(n), kid_next);
            let s = nodes.unlink(Owner::Next(n));
            nodes.link(Owner::Next(kidsp), s);
            self.replace_with(nodes, n, Some(kidsp));
        }
        // Just stick the increased node at the front of the root list
        let old = self.root.take();
        nodes.link(Owner::Next(n), old);
        self.root = Some(n);
        nodes.nm(n).owner = Owner::Root;
    }
}
