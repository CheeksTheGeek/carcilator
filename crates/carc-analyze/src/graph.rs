// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A compact arena graph (CSR) and an iterative Tarjan SCC, safe for chains of 100k nodes.
//!
//! `carc-util`'s graph is a port of `V3Graph` (intrusive edge lists in Verilator's iteration
//! order); the analyses here need none of that, only dense adjacency and no recursion.

/// Compressed sparse row adjacency.
#[derive(Clone, Debug, Default)]
pub struct Csr {
    off: Vec<u32>,
    adj: Vec<u32>,
}

impl Csr {
    /// Build from an edge list over `n` nodes. Duplicate edges are removed.
    pub fn from_edges(n: usize, mut edges: Vec<(u32, u32)>) -> Csr {
        edges.sort_unstable();
        edges.dedup();
        let mut off = vec![0u32; n + 1];
        for &(a, _) in &edges {
            off[a as usize + 1] += 1;
        }
        for i in 0..n {
            off[i + 1] += off[i];
        }
        let adj = edges.into_iter().map(|(_, b)| b).collect();
        Csr { off, adj }
    }

    /// Number of nodes.
    pub fn len(&self) -> usize {
        self.off.len().saturating_sub(1)
    }

    /// True if there are no nodes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of edges.
    pub fn edge_count(&self) -> usize {
        self.adj.len()
    }

    /// Successors of `n`.
    #[inline]
    pub fn succ(&self, n: u32) -> &[u32] {
        &self.adj[self.off[n as usize] as usize..self.off[n as usize + 1] as usize]
    }

    /// The graph with every edge reversed.
    pub fn reversed(&self) -> Csr {
        let mut e = Vec::with_capacity(self.adj.len());
        for n in 0..self.len() as u32 {
            for &m in self.succ(n) {
                e.push((m, n));
            }
        }
        Csr::from_edges(self.len(), e)
    }
}

/// Strongly connected components.
#[derive(Clone, Debug, Default)]
pub struct Scc {
    /// Component of each node. Components are numbered in reverse topological order: every edge
    /// goes from a higher component number to a lower one (or stays inside one).
    pub comp: Vec<u32>,
    /// Number of components.
    pub ncomp: usize,
}

impl Scc {
    /// Group nodes by component: `(offsets, nodes)`, nodes of component `c` are
    /// `nodes[offsets[c]..offsets[c+1]]`, in ascending node order.
    pub fn members(&self) -> (Vec<u32>, Vec<u32>) {
        let mut off = vec![0u32; self.ncomp + 1];
        for &c in &self.comp {
            off[c as usize + 1] += 1;
        }
        for i in 0..self.ncomp {
            off[i + 1] += off[i];
        }
        let mut pos = off.clone();
        let mut nodes = vec![0u32; self.comp.len()];
        for (n, &c) in self.comp.iter().enumerate() {
            nodes[pos[c as usize] as usize] = n as u32;
            pos[c as usize] += 1;
        }
        (off, nodes)
    }
}

/// Tarjan's algorithm without recursion.
pub fn tarjan(g: &Csr) -> Scc {
    let n = g.len();
    const UNSEEN: u32 = u32::MAX;
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0u32; n];
    let mut on = vec![false; n];
    let mut comp = vec![UNSEEN; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut call: Vec<(u32, u32)> = Vec::new();
    let mut next = 0u32;
    let mut ncomp = 0u32;
    for root in 0..n as u32 {
        if index[root as usize] != UNSEEN {
            continue;
        }
        call.push((root, 0));
        index[root as usize] = next;
        low[root as usize] = next;
        next += 1;
        stack.push(root);
        on[root as usize] = true;
        while let Some(&mut (v, ref mut ei)) = call.last_mut() {
            let succ = g.succ(v);
            if (*ei as usize) < succ.len() {
                let w = succ[*ei as usize];
                *ei += 1;
                if index[w as usize] == UNSEEN {
                    index[w as usize] = next;
                    low[w as usize] = next;
                    next += 1;
                    stack.push(w);
                    on[w as usize] = true;
                    call.push((w, 0));
                } else if on[w as usize] {
                    low[v as usize] = low[v as usize].min(index[w as usize]);
                }
            } else {
                if low[v as usize] == index[v as usize] {
                    loop {
                        let w = stack.pop().expect("tarjan stack");
                        on[w as usize] = false;
                        comp[w as usize] = ncomp;
                        if w == v {
                            break;
                        }
                    }
                    ncomp += 1;
                }
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p as usize] = low[p as usize].min(low[v as usize]);
                }
            }
        }
    }
    Scc {
        comp,
        ncomp: ncomp as usize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scc_basic_and_deep_chain() {
        let g = Csr::from_edges(5, vec![(0, 1), (1, 2), (2, 0), (2, 3), (3, 4)]);
        let s = tarjan(&g);
        assert_eq!(s.ncomp, 3);
        assert_eq!(s.comp[0], s.comp[1]);
        assert_eq!(s.comp[1], s.comp[2]);
        assert!(s.comp[2] > s.comp[3] && s.comp[3] > s.comp[4]);
        let n = 300_000u32;
        let g = Csr::from_edges(n as usize, (0..n - 1).map(|i| (i, i + 1)).collect());
        let s = tarjan(&g);
        assert_eq!(s.ncomp, n as usize);
        let r = g.reversed();
        assert_eq!(r.succ(5), &[4]);
    }
}
