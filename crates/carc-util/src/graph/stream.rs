// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3GraphStream.h (Verilator 5.053 rev 1838b6ed0)
//!
//! `GraphStream` keeps its ready set in a `std::set` ordered by (`lessThan`, original
//! position) and resumes from "the next item after the previously returned one".  The
//! set is a sorted `Vec` here; the saved iterator is the previously returned holder,
//! located again by binary search (the order is total because of the position tie-break).

use super::{EdgeData, Graph, GraphWay, VertexData, VertexId};
use std::collections::HashMap;

#[derive(Copy, Clone)]
struct VxHolder {
    vx: VertexId,
    pos: u32,
    num_blocking_edges: u32,
}

/// `lessThan` tie-breaker (`T_Compare`).
pub type LessThan<V, E> = dyn Fn(&Graph<V, E>, VertexId, VertexId) -> bool;

/// `GraphStream<T_Compare>`
pub struct GraphStream<V: VertexData, E: EdgeData> {
    less_than: Box<LessThan<V, E>>,
    ready: Vec<VxHolder>,
    waiting: HashMap<VertexId, VxHolder>,
    last: Option<VxHolder>,
    way: GraphWay,
}

impl<V: VertexData, E: EdgeData> GraphStream<V, E> {
    /// `GraphStream(graphp, way, lessThan)`
    pub fn new(g: &Graph<V, E>, way: GraphWay, less_than: Box<LessThan<V, E>>) -> Self {
        let mut s = GraphStream {
            less_than,
            ready: Vec::new(),
            waiting: HashMap::new(),
            last: None,
            way,
        };
        let mut pos = 0u32;
        for vtx in g.vertices() {
            let (empty, dep_count) = match way {
                GraphWay::Forward => (g.in_empty(vtx), g.in_size(vtx)),
                GraphWay::Reverse => (g.out_empty(vtx), g.out_size(vtx)),
            };
            if empty {
                let h = VxHolder {
                    vx: vtx,
                    pos,
                    num_blocking_edges: 0,
                };
                pos += 1;
                s.insert_ready(g, h);
            } else {
                let h = VxHolder {
                    vx: vtx,
                    pos,
                    num_blocking_edges: dep_count as u32,
                };
                pos += 1;
                s.waiting.insert(vtx, h);
            }
        }
        s
    }

    /// `VxHolderCmp::operator()`
    fn holder_less(&self, g: &Graph<V, E>, a: &VxHolder, b: &VxHolder) -> bool {
        if (self.less_than)(g, a.vx, b.vx) {
            return true;
        }
        if (self.less_than)(g, b.vx, a.vx) {
            return false;
        }
        a.pos < b.pos
    }

    /// Index where `h` is (or would be inserted) in the ready set.
    fn lower_bound(&self, g: &Graph<V, E>, h: &VxHolder) -> usize {
        self.ready.partition_point(|x| self.holder_less(g, x, h))
    }

    fn insert_ready(&mut self, g: &Graph<V, E>, h: VxHolder) {
        let i = self.lower_bound(g, &h);
        self.ready.insert(i, h);
    }

    /// `GraphStream::nextp`
    pub fn nextp(&mut self, g: &Graph<V, E>) -> Option<VertexId> {
        let cur: Option<VxHolder> = match self.last {
            None => self.ready.first().copied(), // First call to nextp()
            Some(last) => {
                // Subsequent call: ++curIt, erase previous, wrap at end.
                let idx = self.lower_bound(g, &last);
                debug_assert!(self.ready[idx].vx == last.vx);
                self.ready.remove(idx);
                if idx < self.ready.len() {
                    Some(self.ready[idx])
                } else {
                    self.ready.first().copied()
                }
            }
        };
        let result = match cur {
            Some(h) => {
                self.unblock_deps(g, h.vx);
                Some(h.vx)
            }
            None => {
                // V3GraphStream.h: UASSERT(m_waitingVertices.empty(), "DGS fed non-DAG")
                assert!(self.waiting.is_empty(), "Internal Error: DGS fed non-DAG");
                None
            }
        };
        self.last = cur;
        result
    }

    fn unblock_deps(&mut self, g: &Graph<V, E>, vertex: VertexId) {
        let way = self.way;
        let mut ec = g.way_front(vertex, way);
        while let Some(e) = ec {
            let relative = g.furtherp(e, way);
            let entry = self.waiting.get_mut(&relative).unwrap_or_else(|| {
                panic!("Internal Error: Found edge into vertex not in waiting list.")
            });
            assert!(
                entry.num_blocking_edges > 0,
                "Internal Error: Underflow of blocking edges"
            );
            entry.num_blocking_edges -= 1;
            if entry.num_blocking_edges == 0 {
                let h = *entry;
                self.waiting.remove(&relative);
                self.insert_ready(g, h);
            }
            ec = g.way_next(e, way);
        }
    }
}

/// `GraphStreamUnordered`: dependency order, arbitrary but deterministic order among the
/// unordered.  Uses vertex `color` as the blocking-edge counter.
pub struct GraphStreamUnordered {
    way: GraphWay,
    next_index: usize,
    next_vertices: Vec<VertexId>,
    ready_vertices: Vec<VertexId>,
}

impl GraphStreamUnordered {
    pub fn new<V: VertexData, E: EdgeData>(g: &mut Graph<V, E>, way: GraphWay) -> Self {
        let mut s = GraphStreamUnordered {
            way,
            next_index: 0,
            next_vertices: Vec::new(),
            ready_vertices: Vec::new(),
        };
        let inv = way.invert();
        let mut vc = g.first_vertex();
        while let Some(v) = vc {
            let n_deps = g.way_size(v, inv) as u32;
            g.set_color(v, n_deps); // color, as user might be used by the client
            if n_deps == 0 {
                s.next_vertices.push(v);
            }
            vc = g.next_vertex(v);
        }
        s
    }

    pub fn nextp<V: VertexData, E: EdgeData>(&mut self, g: &mut Graph<V, E>) -> Option<VertexId> {
        if self.next_index == self.next_vertices.len() {
            if self.ready_vertices.is_empty() {
                return None;
            }
            self.next_index = 0;
            std::mem::swap(&mut self.next_vertices, &mut self.ready_vertices);
            self.ready_vertices.clear();
        }
        let result = self.next_vertices[self.next_index];
        self.next_index += 1;
        let way = self.way;
        let mut ec = g.way_front(result, way);
        while let Some(e) = ec {
            let v = g.furtherp(e, way);
            let c = g.color(v).wrapping_sub(1);
            g.set_color(v, c);
            if c == 0 {
                self.ready_vertices.push(v);
            }
            ec = g.way_next(e, way);
        }
        Some(result)
    }
}
