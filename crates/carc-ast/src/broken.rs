// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Consistency checks: `AstNode::checkTreeIter` (V3Ast.cpp:1289-1372) plus the pointer
//! validation of `V3Broken` (a `ptr` or dtype link must name a live node; with a root,
//! one that is still inside the tree).

use crate::{Arity, Ast, NODE_INFO, NodeId};
use std::collections::HashSet;

impl Ast {
    /// Check every live node. `Err` carries the first problem found.
    pub fn broken_check(&self) -> Result<(), String> {
        for n in self.live_nodes() {
            self.check_node(n, None)?;
        }
        Ok(())
    }

    /// Check the tree under `root` (its ops, and its following list); `ptr` links and
    /// dtypes of those nodes must point to live nodes inside the tree, mirroring
    /// `V3Broken::brokenAll`'s "pointer to a node not in the tree" test.
    pub fn broken_check_tree(&self, root: NodeId) -> Result<(), String> {
        let mut reach = HashSet::new();
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            if !self.is_live(n) {
                return Err(format!(
                    "node {} in tree is Deleted or out of range",
                    n.index()
                ));
            }
            if !reach.insert(n) {
                return Err(format!("{}: cycle in tree", self.describe(n)));
            }
            stack.extend(self.h(n).next);
            stack.extend(self.h(n).ops.iter().flatten());
        }
        let mut order: Vec<NodeId> = reach.iter().copied().collect();
        order.sort();
        for n in order {
            self.check_node(n, Some(&reach))?;
        }
        Ok(())
    }

    fn describe(&self, n: NodeId) -> String {
        format!("{}#{}", NODE_INFO[self.h(n).kind as usize].name, n.index())
    }

    fn check_target(
        &self,
        n: NodeId,
        what: &str,
        t: NodeId,
        reach: Option<&HashSet<NodeId>>,
    ) -> Result<(), String> {
        if t.index() >= self.hdr.len() {
            return Err(format!(
                "{}: {what} points outside the arena",
                self.describe(n)
            ));
        }
        if !self.is_live(t) {
            return Err(format!(
                "{}: {what} points to a Deleted node",
                self.describe(n)
            ));
        }
        if let Some(r) = reach
            && !r.contains(&t)
        {
            return Err(format!(
                "{}: {what} points to {} which is not in the tree",
                self.describe(n),
                self.describe(t)
            ));
        }
        Ok(())
    }

    /// One node of `checkTreeIter` and the pointer checks.
    fn check_node(&self, n: NodeId, reach: Option<&HashSet<NodeId>>) -> Result<(), String> {
        let hn = self.h(n);
        let info = &NODE_INFO[hn.kind as usize];
        let me = self.describe(n);
        // Back pointer must be something that links here.
        if let Some(b) = hn.back {
            if !self.is_live(b) {
                return Err(format!("{me}: back points to a Deleted or missing node"));
            }
            let hb = self.h(b);
            if hb.next != Some(n) && !hb.ops.contains(&Some(n)) {
                return Err(format!(
                    "{me}: back node inconsistent (parent does not link to it)"
                ));
            }
        }
        if let Some(nx) = hn.next {
            if !self.is_live(nx) || self.h(nx).back != Some(n) {
                return Err(format!("{me}: next node's back does not point here"));
            }
        } else if hn.back.is_none() && hn.headtail != Some(n) {
            return Err(format!("{me}: lone node must have headtail == itself"));
        }
        for i in 0..4 {
            let opname = info.op_names[i];
            let slot = hn.ops[i];
            match info.op_arity[i] {
                Arity::Unused => {
                    if slot.is_some() {
                        return Err(format!("{me} must not use {opname}()"));
                    }
                }
                Arity::Required | Arity::Optional => {
                    let Some(c) = slot else {
                        if info.op_arity[i] == Arity::Required {
                            return Err(format!("{me} must have non-nullptr {opname}()"));
                        }
                        continue;
                    };
                    if !self.is_live(c) {
                        return Err(format!("{me}: {opname}() is a Deleted node"));
                    }
                    if self.h(c).next.is_some() {
                        return Err(format!(
                            "{me}::{opname}() cannot have a non-nullptr nextp()"
                        ));
                    }
                    if self.h(c).back != Some(n) {
                        return Err(format!("{me}: back node inconsistent in {opname}()"));
                    }
                }
                Arity::List => {
                    let Some(head) = slot else { continue };
                    let mut backp = n;
                    let mut opp = Some(head);
                    let mut tail = head;
                    while let Some(o) = opp {
                        if !self.is_live(o) {
                            return Err(format!("{me}: {opname}() list holds a Deleted node"));
                        }
                        if self.h(o).back != Some(backp) {
                            return Err(format!(
                                "{me}: back node inconsistent in {opname}() list at {}",
                                self.describe(o)
                            ));
                        }
                        if o != head && self.h(o).next.is_some() && self.h(o).headtail.is_some() {
                            return Err(format!(
                                "{}: Headtailp should be null in middle of lists",
                                self.describe(o)
                            ));
                        }
                        backp = o;
                        tail = o;
                        opp = self.h(o).next;
                    }
                    if self.h(head).headtail != Some(tail) {
                        return Err(format!("{me}: Tail in headtailp is inconsistent"));
                    }
                    if self.h(tail).headtail != Some(head) {
                        return Err(format!("{me}: Head in headtailp is inconsistent"));
                    }
                }
            }
        }
        // dtype and ptr links
        if let Some(d) = hn.dtype {
            self.check_target(n, "dtypep", d, reach)?;
        }
        let mut res = Ok(());
        self.data[n.index()].for_each_ptr(&mut |name, t| {
            if res.is_ok() {
                res = self.check_target(n, name, t, reach);
            }
        });
        res
    }
}
