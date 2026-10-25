// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CFG utilities: predecessors, reverse post-order and dominators.
//!
//! Dominators use the iterative algorithm of Cooper, Harvey and Kennedy, "A Simple, Fast
//! Dominance Algorithm" (2001).

use carc_ir::*;

/// Control-flow facts about one body. Only blocks reachable from the entry have an RPO number.
pub struct Cfg {
    /// Predecessors (reachable blocks only).
    pub preds: Vec<Vec<BlockId>>,
    /// Reverse post-order of the reachable blocks.
    pub rpo: Vec<BlockId>,
    /// Position in `rpo`, `u32::MAX` if unreachable.
    pub num: Vec<u32>,
    /// Immediate dominator (`None` for the entry and unreachable blocks).
    pub idom: Vec<Option<BlockId>>,
}

impl Cfg {
    /// Analyse `body`.
    pub fn new(body: &Body) -> Cfg {
        let n = body.blocks.len();
        let mut post = Vec::with_capacity(n);
        let mut seen = vec![false; n];
        // Iterative DFS with an explicit successor cursor.
        let mut stack: Vec<(BlockId, Vec<BlockId>, usize)> = Vec::new();
        let succs_of = |b: BlockId| {
            let mut v = Vec::new();
            body.blocks[b].term.for_each_successor(&mut |s| v.push(s));
            v
        };
        seen[body.entry.index()] = true;
        stack.push((body.entry, succs_of(body.entry), 0));
        while let Some((b, succs, i)) = stack.last_mut() {
            if *i < succs.len() {
                let s = succs[*i];
                *i += 1;
                if !seen[s.index()] {
                    seen[s.index()] = true;
                    let ss = succs_of(s);
                    stack.push((s, ss, 0));
                }
            } else {
                post.push(*b);
                stack.pop();
            }
        }
        let rpo: Vec<BlockId> = post.into_iter().rev().collect();
        let mut num = vec![u32::MAX; n];
        for (i, b) in rpo.iter().enumerate() {
            num[b.index()] = i as u32;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &rpo {
            body.blocks[b].term.for_each_successor(&mut |s| {
                if !preds[s.index()].contains(&b) {
                    preds[s.index()].push(b);
                }
            });
        }
        let mut idom: Vec<Option<BlockId>> = vec![None; n];
        let entry = body.entry;
        idom[entry.index()] = Some(entry);
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new: Option<BlockId> = None;
                for &p in &preds[b.index()] {
                    if idom[p.index()].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => p,
                        Some(cur) => intersect(&idom, &num, p, cur),
                    });
                }
                if new != idom[b.index()] {
                    idom[b.index()] = new;
                    changed = true;
                }
            }
        }
        idom[entry.index()] = None;
        Cfg {
            preds,
            rpo,
            num,
            idom,
        }
    }

    /// Is `b` reachable from the entry.
    pub fn reachable(&self, b: BlockId) -> bool {
        self.num[b.index()] != u32::MAX
    }

    /// Does `a` dominate `b` (reflexive).
    pub fn dominates(&self, a: BlockId, mut b: BlockId) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.idom[b.index()] {
                Some(p) => b = p,
                None => return false,
            }
        }
    }

    /// Children in the dominator tree, in RPO order.
    pub fn dom_children(&self) -> Vec<Vec<BlockId>> {
        let mut ch = vec![Vec::new(); self.idom.len()];
        for &b in &self.rpo {
            if let Some(p) = self.idom[b.index()] {
                ch[p.index()].push(b);
            }
        }
        ch
    }
}

fn intersect(idom: &[Option<BlockId>], num: &[u32], mut a: BlockId, mut b: BlockId) -> BlockId {
    while a != b {
        while num[a.index()] > num[b.index()] {
            a = idom[a.index()].expect("processed");
        }
        while num[b.index()] > num[a.index()] {
            b = idom[b.index()].expect("processed");
        }
    }
    a
}

/// Blocks that must keep their identity: fork child entries and the fork `resume` block (the
/// interpreter ends a child when it enters the resume block).
pub fn pinned_blocks(body: &Body) -> Vec<bool> {
    let mut pin = vec![false; body.blocks.len()];
    for b in body.blocks.iter() {
        if let Terminator::Fork {
            branches, resume, ..
        } = &b.term
        {
            for br in branches {
                pin[br.index()] = true;
            }
            pin[resume.index()] = true;
        }
        if let Terminator::ScopeEnter { body: sb, exit, .. } = &b.term {
            pin[sb.index()] = true;
            pin[exit.index()] = true;
        }
    }
    pin
}

/// True if the body contains a `Fork` (children share the parent's locals).
pub fn has_fork(body: &Body) -> bool {
    body.blocks.iter().any(|b| {
        matches!(
            b.term,
            Terminator::Fork { .. } | Terminator::ScopeEnter { .. }
        )
    })
}
