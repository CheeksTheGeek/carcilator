// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Graph.h / V3Graph.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Arena-based directed graph.  Vertices and edges live in slot vectors and are
//! addressed by [`VertexId`] / [`EdgeId`] (ids are never reused until [`Graph::clear`]).
//! The vertex list and each vertex's in/out edge list are intrusive doubly linked lists,
//! exactly like Verilator's `V3List`, so insertion order (`linkBack`), `relinkFromp`
//! and the "unlinkable" iteration all behave identically and algorithms visit
//! vertices/edges in Verilator's order.
//!
//! The C++ virtual overrides (`name`, `dotColor`, `rankAdder`, `clone`, ...) are
//! provided by the payload traits [`VertexData`] and [`EdgeData`]; the graph
//! level overrides (`loopsMessageCb`, `loopsVertexCb`, `dotRankDir`) are fields
//! of [`Graph`].
//!
//! Sibling modules port the remaining graph library: `alg` (V3GraphAlg.cpp),
//! `acyc` (V3GraphAcyc.cpp), `path_checker` (V3GraphPathChecker), `stream`
//! (V3GraphStream.h), `pairing_heap` (V3PairingHeap.h) and `stable_sort`
//! (libstdc++ `std::stable_sort`, needed because Verilator's comparators are not
//! strict weak orderings, so the exact algorithm decides the result).
//! `V3List.h` is subsumed by the intrusive lists here.

use crate::fileline::FileLineId;
use std::rc::Rc;

pub mod acyc;
pub mod alg;
pub mod pairing_heap;
pub mod path_checker;
pub mod stable_sort;
pub mod stream;

/// Index of a vertex in a [`Graph`].
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct VertexId(pub u32);
/// Index of an edge in a [`Graph`].
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct EdgeId(pub u32);

impl VertexId {
    /// Encode as a `userp` value (0 means null).
    pub fn to_userp(self) -> u64 {
        u64::from(self.0) + 1
    }
    /// Decode a `userp` value (0 means null).
    pub fn from_userp(p: u64) -> Option<VertexId> {
        if p == 0 {
            None
        } else {
            Some(VertexId((p - 1) as u32))
        }
    }
}
impl EdgeId {
    /// Encode as a `userp` value (0 means null).
    pub fn to_userp(self) -> u64 {
        u64::from(self.0) + 1
    }
    /// Decode a `userp` value (0 means null).
    pub fn from_userp(p: u64) -> Option<EdgeId> {
        if p == 0 {
            None
        } else {
            Some(EdgeId((p - 1) as u32))
        }
    }
}

/// `GraphWay` (V3Graph.h:50).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum GraphWay {
    Forward = 0,
    Reverse = 1,
}
impl GraphWay {
    pub const NUM_WAYS: usize = 2;
    pub fn invert(self) -> GraphWay {
        match self {
            GraphWay::Forward => GraphWay::Reverse,
            GraphWay::Reverse => GraphWay::Forward,
        }
    }
    pub fn forward(self) -> bool {
        self == GraphWay::Forward
    }
    pub fn reverse(self) -> bool {
        self == GraphWay::Reverse
    }
    pub fn ascii(self) -> &'static str {
        match self {
            GraphWay::Forward => "FORWARD",
            GraphWay::Reverse => "REVERSE",
        }
    }
}

/// `V3EdgeFuncP`: returns true for the edges an algorithm should honor.
pub type EdgeFn<V, E> = fn(&Graph<V, E>, EdgeId) -> bool;

/// Virtual-method surface of `V3GraphVertex` subclasses.
pub trait VertexData {
    fn name(&self) -> String {
        String::new()
    }
    fn dot_color(&self) -> String {
        "black".into()
    }
    fn dot_shape(&self) -> String {
        String::new()
    }
    fn dot_style(&self) -> String {
        String::new()
    }
    fn dot_name(&self) -> String {
        String::new()
    }
    fn dot_rank(&self) -> String {
        String::new()
    }
    fn rank_adder(&self) -> u32 {
        1
    }
    /// `fileline()`; `None` for unknown.
    fn fileline(&self) -> Option<FileLineId> {
        None
    }
}

/// Virtual-method surface of `V3GraphEdge` subclasses.
pub trait EdgeData {
    fn dot_label(&self) -> String {
        String::new()
    }
    fn dot_color(&self, cutable: bool) -> String {
        if cutable { "yellowGreen" } else { "red" }.into()
    }
    fn dot_style(&self, cutable: bool) -> String {
        if cutable { "dashed" } else { "" }.into()
    }
}

impl VertexData for () {}
impl EdgeData for () {}

#[derive(Copy, Clone, Default)]
pub(crate) struct EdgeList {
    head: Option<EdgeId>,
    tail: Option<EdgeId>,
    len: usize,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Side {
    Out,
    In,
}

pub(crate) struct VSlot<V> {
    data: V,
    fanout: f64,
    color: u32,
    rank: u32,
    /// Union of `uint32_t m_user` (low 32 bits) and `void* m_userp` (whole word).
    user: u64,
    prev: Option<VertexId>,
    next: Option<VertexId>,
    outs: EdgeList,
    ins: EdgeList,
}

pub(crate) struct ESlot<E> {
    data: E,
    from: VertexId,
    to: VertexId,
    weight: i32,
    cutable: bool,
    /// Union of `void* m_userp` and `uint64_t m_user`.
    user: u64,
    o_prev: Option<EdgeId>,
    o_next: Option<EdgeId>,
    i_prev: Option<EdgeId>,
    i_next: Option<EdgeId>,
}

/// `loopsMessageCb` override.
pub type LoopsMessageCb<V, E> = dyn Fn(&mut Graph<V, E>, VertexId, EdgeFn<V, E>);
/// `loopsVertexCb` override.
pub type LoopsVertexCb<V, E> = dyn Fn(&Graph<V, E>, VertexId) -> String;

/// `V3Graph`.
pub struct Graph<V: VertexData, E: EdgeData> {
    vslots: Vec<Option<VSlot<V>>>,
    eslots: Vec<Option<ESlot<E>>>,
    vhead: Option<VertexId>,
    vtail: Option<VertexId>,
    vlen: usize,
    /// `dotRankDir()` (default "TB").
    pub dot_rank_dir: String,
    /// `loopsMessageCb()` override; the default is `v3fatalSrc("Loops detected in graph...")`.
    pub loops_message_cb: Option<Rc<LoopsMessageCb<V, E>>>,
    /// `loopsVertexCb()` override; the default returns "" (non-debug build behaviour).
    pub loops_vertex_cb: Option<Rc<LoopsVertexCb<V, E>>>,
}

impl<V: VertexData, E: EdgeData> Default for Graph<V, E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: VertexData, E: EdgeData> Graph<V, E> {
    /// `V3Graph::V3Graph()`
    pub fn new() -> Self {
        Graph {
            vslots: Vec::new(),
            eslots: Vec::new(),
            vhead: None,
            vtail: None,
            vlen: 0,
            dot_rank_dir: "TB".into(),
            loops_message_cb: None,
            loops_vertex_cb: None,
        }
    }

    // ------------------------------------------------------------------
    // slot access
    pub(crate) fn vs(&self, v: VertexId) -> &VSlot<V> {
        self.vslots[v.0 as usize].as_ref().expect("dead VertexId")
    }
    pub(crate) fn vs_mut(&mut self, v: VertexId) -> &mut VSlot<V> {
        self.vslots[v.0 as usize].as_mut().expect("dead VertexId")
    }
    pub(crate) fn es(&self, e: EdgeId) -> &ESlot<E> {
        self.eslots[e.0 as usize].as_ref().expect("dead EdgeId")
    }
    pub(crate) fn es_mut(&mut self, e: EdgeId) -> &mut ESlot<E> {
        self.eslots[e.0 as usize].as_mut().expect("dead EdgeId")
    }

    /// Number of vertex slots ever allocated (ids are `< vertex_slots()`); handy for
    /// side tables indexed by `VertexId.0`.
    pub fn vertex_slots(&self) -> usize {
        self.vslots.len()
    }
    /// Number of edge slots ever allocated.
    pub fn edge_slots(&self) -> usize {
        self.eslots.len()
    }
    pub fn vertex_alive(&self, v: VertexId) -> bool {
        self.vslots.get(v.0 as usize).is_some_and(|s| s.is_some())
    }
    pub fn edge_alive(&self, e: EdgeId) -> bool {
        self.eslots.get(e.0 as usize).is_some_and(|s| s.is_some())
    }

    // ------------------------------------------------------------------
    // construction

    /// `V3GraphVertex::V3GraphVertex(graphp)`: new vertex, `linkBack` into the vertex list.
    pub fn add_vertex(&mut self, data: V) -> VertexId {
        self.add_vertex_with(data, 0.0, 0, 0)
    }

    /// Clone-constructor form (`V3GraphVertex(graphp, old)`): copies fanout/color/rank.
    pub(crate) fn add_vertex_with(
        &mut self,
        data: V,
        fanout: f64,
        color: u32,
        rank: u32,
    ) -> VertexId {
        let id = VertexId(self.vslots.len() as u32);
        let prev = self.vtail;
        self.vslots.push(Some(VSlot {
            data,
            fanout,
            color,
            rank,
            user: 0,
            prev,
            next: None,
            outs: EdgeList::default(),
            ins: EdgeList::default(),
        }));
        match prev {
            Some(t) => self.vs_mut(t).next = Some(id),
            None => self.vhead = Some(id),
        }
        self.vtail = Some(id);
        self.vlen += 1;
        id
    }

    /// `V3GraphEdge::V3GraphEdge(graphp, fromp, top, weight, cutable)`.
    pub fn add_edge(
        &mut self,
        from: VertexId,
        to: VertexId,
        weight: i32,
        cutable: bool,
        data: E,
    ) -> EdgeId {
        let id = EdgeId(self.eslots.len() as u32);
        self.eslots.push(Some(ESlot {
            data,
            from,
            to,
            weight,
            cutable,
            user: 0,
            o_prev: None,
            o_next: None,
            i_prev: None,
            i_next: None,
        }));
        self.link_back(id, Side::Out);
        self.link_back(id, Side::In);
        id
    }

    // ------------------------------------------------------------------
    // intrusive edge lists

    fn owner(&self, e: EdgeId, side: Side) -> VertexId {
        match side {
            Side::Out => self.es(e).from,
            Side::In => self.es(e).to,
        }
    }
    fn lprev(&self, e: EdgeId, side: Side) -> Option<EdgeId> {
        match side {
            Side::Out => self.es(e).o_prev,
            Side::In => self.es(e).i_prev,
        }
    }
    fn lnext(&self, e: EdgeId, side: Side) -> Option<EdgeId> {
        match side {
            Side::Out => self.es(e).o_next,
            Side::In => self.es(e).i_next,
        }
    }
    fn set_lprev(&mut self, e: EdgeId, side: Side, p: Option<EdgeId>) {
        match side {
            Side::Out => self.es_mut(e).o_prev = p,
            Side::In => self.es_mut(e).i_prev = p,
        }
    }
    fn set_lnext(&mut self, e: EdgeId, side: Side, p: Option<EdgeId>) {
        match side {
            Side::Out => self.es_mut(e).o_next = p,
            Side::In => self.es_mut(e).i_next = p,
        }
    }
    fn elist_mut(&mut self, v: VertexId, side: Side) -> &mut EdgeList {
        match side {
            Side::Out => &mut self.vs_mut(v).outs,
            Side::In => &mut self.vs_mut(v).ins,
        }
    }
    fn elist(&self, v: VertexId, side: Side) -> &EdgeList {
        match side {
            Side::Out => &self.vs(v).outs,
            Side::In => &self.vs(v).ins,
        }
    }

    fn link_back(&mut self, e: EdgeId, side: Side) {
        let owner = self.owner(e, side);
        let tail = self.elist(owner, side).tail;
        self.set_lprev(e, side, tail);
        self.set_lnext(e, side, None);
        match tail {
            Some(t) => self.set_lnext(t, side, Some(e)),
            None => self.elist_mut(owner, side).head = Some(e),
        }
        let l = self.elist_mut(owner, side);
        l.tail = Some(e);
        l.len += 1;
    }

    fn unlink_list(&mut self, e: EdgeId, side: Side) {
        let owner = self.owner(e, side);
        let p = self.lprev(e, side);
        let n = self.lnext(e, side);
        match p {
            Some(p) => self.set_lnext(p, side, n),
            None => self.elist_mut(owner, side).head = n,
        }
        match n {
            Some(n) => self.set_lprev(n, side, p),
            None => self.elist_mut(owner, side).tail = p,
        }
        self.set_lprev(e, side, None);
        self.set_lnext(e, side, None);
        self.elist_mut(owner, side).len -= 1;
    }

    // ------------------------------------------------------------------
    // vertex list traversal (`vertices()`)

    pub fn empty(&self) -> bool {
        self.vlen == 0
    }
    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.vlen
    }
    pub fn first_vertex(&self) -> Option<VertexId> {
        self.vhead
    }
    pub fn last_vertex(&self) -> Option<VertexId> {
        self.vtail
    }
    pub fn next_vertex(&self, v: VertexId) -> Option<VertexId> {
        self.vs(v).next
    }
    /// Iterate `vertices()` (read only; lazily advances).
    pub fn vertices(&self) -> VertexIter<'_, V, E> {
        VertexIter {
            g: self,
            cur: self.vhead,
        }
    }
    /// Snapshot of `vertices()`.
    pub fn vertex_ids(&self) -> Vec<VertexId> {
        self.vertices().collect()
    }

    // ------------------------------------------------------------------
    // edge list traversal

    pub fn out_front(&self, v: VertexId) -> Option<EdgeId> {
        self.vs(v).outs.head
    }
    pub fn in_front(&self, v: VertexId) -> Option<EdgeId> {
        self.vs(v).ins.head
    }
    pub fn out_next(&self, e: EdgeId) -> Option<EdgeId> {
        self.es(e).o_next
    }
    pub fn in_next(&self, e: EdgeId) -> Option<EdgeId> {
        self.es(e).i_next
    }
    /// First edge of `v` in direction `way` (`edges<way>()`).
    pub fn way_front(&self, v: VertexId, way: GraphWay) -> Option<EdgeId> {
        match way {
            GraphWay::Forward => self.out_front(v),
            GraphWay::Reverse => self.in_front(v),
        }
    }
    pub fn way_next(&self, e: EdgeId, way: GraphWay) -> Option<EdgeId> {
        match way {
            GraphWay::Forward => self.out_next(e),
            GraphWay::Reverse => self.in_next(e),
        }
    }
    pub fn way_size(&self, v: VertexId, way: GraphWay) -> usize {
        match way {
            GraphWay::Forward => self.vs(v).outs.len,
            GraphWay::Reverse => self.vs(v).ins.len,
        }
    }
    /// `edge.furtherp<way>()`
    pub fn furtherp(&self, e: EdgeId, way: GraphWay) -> VertexId {
        match way {
            GraphWay::Forward => self.to(e),
            GraphWay::Reverse => self.from(e),
        }
    }
    pub fn out_edges(&self, v: VertexId) -> EdgeIter<'_, V, E> {
        EdgeIter {
            g: self,
            cur: self.out_front(v),
            way: GraphWay::Forward,
        }
    }
    pub fn in_edges(&self, v: VertexId) -> EdgeIter<'_, V, E> {
        EdgeIter {
            g: self,
            cur: self.in_front(v),
            way: GraphWay::Reverse,
        }
    }
    pub fn edges(&self, v: VertexId, way: GraphWay) -> EdgeIter<'_, V, E> {
        EdgeIter {
            g: self,
            cur: self.way_front(v, way),
            way,
        }
    }
    pub fn in_empty(&self, v: VertexId) -> bool {
        self.vs(v).ins.len == 0
    }
    pub fn in_size1(&self, v: VertexId) -> bool {
        self.vs(v).ins.len == 1
    }
    pub fn in_size(&self, v: VertexId) -> usize {
        self.vs(v).ins.len
    }
    pub fn out_empty(&self, v: VertexId) -> bool {
        self.vs(v).outs.len == 0
    }
    pub fn out_size1(&self, v: VertexId) -> bool {
        self.vs(v).outs.len == 1
    }
    pub fn out_size(&self, v: VertexId) -> usize {
        self.vs(v).outs.len
    }

    // ------------------------------------------------------------------
    // vertex accessors

    pub fn v(&self, v: VertexId) -> &V {
        &self.vs(v).data
    }
    pub fn v_mut(&mut self, v: VertexId) -> &mut V {
        &mut self.vs_mut(v).data
    }
    pub fn color(&self, v: VertexId) -> u32 {
        self.vs(v).color
    }
    pub fn set_color(&mut self, v: VertexId, c: u32) {
        self.vs_mut(v).color = c;
    }
    pub fn rank(&self, v: VertexId) -> u32 {
        self.vs(v).rank
    }
    pub fn set_rank(&mut self, v: VertexId, r: u32) {
        self.vs_mut(v).rank = r;
    }
    pub fn fanout(&self, v: VertexId) -> f64 {
        self.vs(v).fanout
    }
    pub(crate) fn set_fanout(&mut self, v: VertexId, f: f64) {
        self.vs_mut(v).fanout = f;
    }
    /// `user()` (the 32-bit view of the union).
    pub fn user(&self, v: VertexId) -> u32 {
        self.vs(v).user as u32
    }
    /// `user(uint32_t)`: writes only the low 32 bits of the union, like the C++ member.
    pub fn set_user(&mut self, v: VertexId, x: u32) {
        let s = self.vs_mut(v);
        s.user = (s.user & !0xFFFF_FFFFu64) | u64::from(x);
    }
    /// `userp()` as a raw word (`0` is null); see [`VertexId::to_userp`].
    pub fn userp(&self, v: VertexId) -> u64 {
        self.vs(v).user
    }
    pub fn set_userp(&mut self, v: VertexId, p: u64) {
        self.vs_mut(v).user = p;
    }

    // edge accessors
    pub fn e(&self, e: EdgeId) -> &E {
        &self.es(e).data
    }
    pub fn e_mut(&mut self, e: EdgeId) -> &mut E {
        &mut self.es_mut(e).data
    }
    pub fn from(&self, e: EdgeId) -> VertexId {
        self.es(e).from
    }
    pub fn to(&self, e: EdgeId) -> VertexId {
        self.es(e).to
    }
    pub fn weight(&self, e: EdgeId) -> i32 {
        self.es(e).weight
    }
    pub fn set_weight(&mut self, e: EdgeId, w: i32) {
        self.es_mut(e).weight = w;
    }
    pub fn cutable(&self, e: EdgeId) -> bool {
        self.es(e).cutable
    }
    pub fn set_cutable(&mut self, e: EdgeId, c: bool) {
        self.es_mut(e).cutable = c;
    }
    /// `V3GraphEdge::cut()`: weight 0 is the same as disconnected.
    pub fn cut(&mut self, e: EdgeId) {
        self.es_mut(e).weight = 0;
    }
    /// Edge `user()` (`uint64_t`; shares storage with `userp()`).
    pub fn edge_user(&self, e: EdgeId) -> u64 {
        self.es(e).user
    }
    pub fn set_edge_user(&mut self, e: EdgeId, x: u64) {
        self.es_mut(e).user = x;
    }
    /// Edge `userp()` as a raw word; same storage as [`Self::edge_user`].
    pub fn edge_userp(&self, e: EdgeId) -> u64 {
        self.es(e).user
    }
    pub fn set_edge_userp(&mut self, e: EdgeId, p: u64) {
        self.es_mut(e).user = p;
    }

    /// `V3GraphEdge::followNotCutable`
    pub fn follow_not_cutable(g: &Graph<V, E>, e: EdgeId) -> bool {
        !g.cutable(e)
    }
    /// `V3GraphEdge::followAlwaysTrue`
    pub fn follow_always_true(_g: &Graph<V, E>, _e: EdgeId) -> bool {
        true
    }

    /// `V3GraphEdge::name()`
    pub fn edge_name(&self, e: EdgeId) -> String {
        format!(
            "{}->{}",
            self.v(self.from(e)).name(),
            self.v(self.to(e)).name()
        )
    }
    /// `V3GraphVertex::sortCmp`: lower rank, then lower fanout, goes first.
    pub fn vertex_sort_cmp(&self, a: VertexId, b: VertexId) -> i32 {
        let (sa, sb) = (self.vs(a), self.vs(b));
        if sa.rank < sb.rank {
            return -1;
        }
        if sa.rank > sb.rank {
            return 1;
        }
        if sa.fanout < sb.fanout {
            return -1;
        }
        if sa.fanout > sb.fanout {
            return 1;
        }
        0
    }
    /// `V3GraphEdge::sortCmp` (V3Graph.cpp:150)
    pub fn edge_sort_cmp(&self, a: EdgeId, b: EdgeId) -> i32 {
        if self.weight(a) == 0 || self.weight(b) == 0 {
            return 0;
        }
        self.vertex_sort_cmp(self.to(a), self.to(b))
    }

    // ------------------------------------------------------------------
    // edge mutation

    /// `V3GraphEdge::relinkFromp` (V3Graph.cpp:127)
    pub fn relink_fromp(&mut self, e: EdgeId, new_from: VertexId) {
        self.unlink_list(e, Side::Out);
        self.es_mut(e).from = new_from;
        self.link_back(e, Side::Out);
    }
    /// `V3GraphEdge::relinkTop` (V3Graph.cpp:133)
    pub fn relink_top(&mut self, e: EdgeId, new_top: VertexId) {
        self.unlink_list(e, Side::In);
        self.es_mut(e).to = new_top;
        self.link_back(e, Side::In);
    }
    /// `V3GraphEdge::unlinkDelete` (V3Graph.cpp:139)
    pub fn unlink_delete_edge(&mut self, e: EdgeId) {
        self.unlink_list(e, Side::Out);
        self.unlink_list(e, Side::In);
        self.eslots[e.0 as usize] = None;
    }

    /// `V3GraphVertex::unlinkEdges` (V3Graph.cpp:55)
    pub fn unlink_edges(&mut self, v: VertexId) {
        while let Some(e) = self.out_front(v) {
            self.unlink_delete_edge(e);
        }
        while let Some(e) = self.in_front(v) {
            self.unlink_delete_edge(e);
        }
    }

    /// `V3GraphVertex::unlinkDelete` (V3Graph.cpp:60)
    pub fn unlink_delete_vertex(&mut self, v: VertexId) {
        self.unlink_edges(v);
        self.unlink_vertex_list(v);
        self.vslots[v.0 as usize] = None;
    }

    fn unlink_vertex_list(&mut self, v: VertexId) {
        let (p, n) = {
            let s = self.vs(v);
            (s.prev, s.next)
        };
        match p {
            Some(p) => self.vs_mut(p).next = n,
            None => self.vhead = n,
        }
        match n {
            Some(n) => self.vs_mut(n).prev = p,
            None => self.vtail = p,
        }
        let s = self.vs_mut(v);
        s.prev = None;
        s.next = None;
        self.vlen -= 1;
    }

    pub(crate) fn relink_vertex_back(&mut self, v: VertexId) {
        self.unlink_vertex_list(v);
        let tail = self.vtail;
        {
            let s = self.vs_mut(v);
            s.prev = tail;
            s.next = None;
        }
        match tail {
            Some(t) => self.vs_mut(t).next = Some(v),
            None => self.vhead = Some(v),
        }
        self.vtail = Some(v);
        self.vlen += 1;
    }

    /// `V3GraphVertex::rerouteEdges` (V3Graph.cpp:69): edges are routed around this vertex.
    /// `mk` makes the payload of each new edge.
    pub fn reroute_edges(&mut self, v: VertexId, mut mk: impl FnMut() -> E) {
        // Range-for over live lists: the new edges are appended to *other* vertices' lists
        // (or to these very lists if v has a self loop, which a live iteration would
        // visit), so read `next` after the body like the C++ iterator does.
        let mut ie = self.in_front(v);
        while let Some(iedge) = ie {
            let mut oe = self.out_front(v);
            while let Some(oedge) = oe {
                let (from, to) = (self.from(iedge), self.to(oedge));
                let w = self.weight(iedge).min(self.weight(oedge));
                let c = self.cutable(iedge) && self.cutable(oedge);
                self.add_edge(from, to, w, c, mk());
                oe = self.out_next(oedge);
            }
            ie = self.in_next(iedge);
        }
        self.unlink_edges(v);
    }

    /// `V3Graph::clear` (V3Graph.cpp:164)
    pub fn clear(&mut self) {
        self.vslots.clear();
        self.eslots.clear();
        self.vhead = None;
        self.vtail = None;
        self.vlen = 0;
    }

    /// `V3Graph::userClearVertices` (V3Graph.cpp:178)
    pub fn user_clear_vertices(&mut self) {
        let mut cur = self.vhead;
        while let Some(v) = cur {
            self.vs_mut(v).user = 0;
            cur = self.vs(v).next;
        }
    }

    /// `V3Graph::userClearEdges` (V3Graph.cpp:191)
    pub fn user_clear_edges(&mut self) {
        let mut cur = self.vhead;
        while let Some(v) = cur {
            let mut ec = self.out_front(v);
            while let Some(e) = ec {
                self.es_mut(e).user = 0;
                ec = self.out_next(e);
            }
            cur = self.vs(v).next;
        }
    }

    // ------------------------------------------------------------------
    // callbacks

    /// `V3Graph::loopsMessageCb` dispatch (default: fatal internal error).
    pub(crate) fn call_loops_message_cb(&mut self, v: VertexId, f: EdgeFn<V, E>) {
        if let Some(cb) = self.loops_message_cb.clone() {
            cb(self, v, f);
        } else {
            // V3Graph.cpp:204: vertexp->v3fatalSrc("Loops detected in graph: " << vertexp << "\n" << reportLoops(...))
            let head = self.fmt_vertex(v);
            let loops = self.report_loops(f, v);
            panic!("Internal Error: Loops detected in graph: {head}\n{loops}");
        }
    }

    /// `V3Graph::loopsVertexCb` dispatch (default: "" outside debug builds).
    pub(crate) fn call_loops_vertex_cb(&self, v: VertexId) -> String {
        match &self.loops_vertex_cb {
            Some(cb) => cb(self, v),
            None => String::new(),
        }
    }

    /// `operator<<(ostream&, V3GraphVertex*)` (V3Graph.cpp:101)
    pub fn fmt_vertex(&self, v: VertexId) -> String {
        let s = self.vs(v);
        let mut out = format!("  VERTEX={}", s.data.name());
        if s.rank != 0 {
            out += &format!(" r{}", s.rank);
        }
        if s.fanout != 0.0 {
            out += &format!(" f{}", fmt_g(s.fanout));
        }
        if s.color != 0 {
            out += &format!(" c{}", s.color);
        }
        out
    }

    // ------------------------------------------------------------------
    // dumping

    /// `V3Graph::dump` (V3Graph.cpp:216)
    pub fn dump(&self) -> String {
        let mut os = String::from(" Graph:\n");
        for v in self.vertices() {
            os += &format!("\tNode: {}", self.v(v).name());
            if self.color(v) != 0 {
                os += &format!("  color={}", self.color(v));
            }
            os.push('\n');
            for e in self.in_edges(v) {
                self.dump_edge(&mut os, v, e);
            }
            for e in self.out_edges(v) {
                self.dump_edge(&mut os, v, e);
            }
        }
        os
    }

    /// `V3Graph::dumpEdge` (V3Graph.cpp:230)
    pub fn dump_edge(&self, os: &mut String, vertex: VertexId, edge: EdgeId) {
        if self.weight(edge) != 0 && (self.from(edge) == vertex || self.to(edge) == vertex) {
            os.push_str("\t\t");
            if self.from(edge) == vertex {
                os.push_str(&format!("-> {}", self.v(self.to(edge)).name()));
            }
            if self.to(edge) == vertex {
                os.push_str(&format!("<- {}", self.v(self.from(edge)).name()));
            }
            if self.cutable(edge) {
                os.push_str("  [CUTABLE]");
            }
            os.push('\n');
        }
    }

    /// `V3Graph::dumpEdges` (V3Graph.cpp:240)
    pub fn dump_edges(&self, os: &mut String, vertex: VertexId) {
        for e in self.in_edges(vertex) {
            self.dump_edge(os, vertex, e);
        }
        for e in self.out_edges(vertex) {
            self.dump_edge(os, vertex, e);
        }
    }

    /// `V3Graph::dumpDotFile` (V3Graph.cpp:254), returning the file text instead of writing
    /// it (the trailing `cout << "dot -Tpdf ..."` hint is the caller's business).
    ///
    /// Divergence: the C++ prints the `ranks` set in `unordered_set` iteration order, which
    /// is unspecified; here the rank names are printed in first-seen order.
    pub fn dump_dot_file(&self, filename: &str, color_as_subgraph: bool) -> String {
        let mut o = String::new();
        o += "digraph v3graph {\n";
        o += &format!("\tgraph\t[label=\"{filename}\",\n");
        o += "\t\t labelloc=t, labeljust=l,\n";
        o += "\t\t //size=\"7.5,10\",\n";
        o += &format!("\t\t rankdir={}];\n", self.dot_rank_dir);

        let mut ranks: Vec<String> = Vec::new();
        let mut rank_sets: Vec<(String, VertexId)> = Vec::new();
        // multimap<string, vertex>: ordered by key, insertion order within a key
        let mut subgraphs: Vec<(String, VertexId)> = Vec::new();
        for v in self.vertices() {
            let sg = if color_as_subgraph && self.color(v) != 0 {
                self.color(v).to_string()
            } else {
                String::new()
            };
            subgraphs.push((sg, v));
            let dr = self.v(v).dot_rank();
            if !dr.is_empty() {
                if !ranks.contains(&dr) {
                    ranks.push(dr.clone());
                }
                rank_sets.push((dr, v));
            }
        }
        subgraphs.sort_by(|a, b| a.0.cmp(&b.0)); // stable

        let mut num_map: std::collections::HashMap<VertexId, i32> =
            std::collections::HashMap::new();
        let mut n = 0i32;
        let mut subgr = String::new();
        #[allow(clippy::explicit_counter_loop)]
        for (vsg, v) in &subgraphs {
            num_map.insert(*v, n);
            if &subgr != vsg {
                if !subgr.is_empty() {
                    o += "\t};\n";
                }
                subgr = vsg.clone();
                if !subgr.is_empty() {
                    o += &format!("\tsubgraph cluster_{subgr} {{\n");
                    o += &format!("\tlabel=\"{subgr}\"\n");
                }
            }
            if !subgr.is_empty() {
                o += "\t";
            }
            let name = self.v(*v).name();
            o += &format!(
                "\tn{}{}\t[fontsize=8 label=\"{}",
                self.v(*v).dot_name(),
                n,
                if name.is_empty() {
                    "\\N".to_string()
                } else {
                    name
                }
            );
            n += 1;
            if self.rank(*v) != 0 {
                o += &format!(" r{}", self.rank(*v));
            }
            if self.fanout(*v) != 0.0 {
                o += &format!(" f{}", fmt_g(self.fanout(*v)));
            }
            if self.color(*v) != 0 {
                o += &format!("\\n c{}", self.color(*v));
            }
            o += "\"";
            o += &format!(", color={}", self.v(*v).dot_color());
            if !self.v(*v).dot_style().is_empty() {
                o += &format!(", style={}", self.v(*v).dot_style());
            }
            if !self.v(*v).dot_shape().is_empty() {
                o += &format!(", shape={}", self.v(*v).dot_shape());
            }
            o += "];\n";
        }
        if !subgr.is_empty() {
            o += "\t};\n";
        }

        for v in self.vertices() {
            for e in self.out_edges(v) {
                if self.weight(e) != 0 {
                    let fv = num_map[&self.from(e)];
                    let tv = num_map[&self.to(e)];
                    let cut = self.cutable(e);
                    o += &format!(
                        "\tn{}{} -> n{}{} [fontsize=8 label=\"{}\" weight={} color={}",
                        self.v(self.from(e)).dot_name(),
                        fv,
                        self.v(self.to(e)).dot_name(),
                        tv,
                        self.e(e).dot_label(),
                        self.weight(e),
                        self.e(e).dot_color(cut)
                    );
                    let st = self.e(e).dot_style(cut);
                    if !st.is_empty() {
                        o += &format!(" style={st}");
                    }
                    o += "];\n";
                }
            }
        }

        for dr in &ranks {
            o += "\t{ rank=";
            if dr != "sink" && dr != "source" && dr != "min" && dr != "max" {
                o += "same";
            } else {
                o += dr;
            }
            o += "; ";
            let mut first = true;
            for (k, v) in &rank_sets {
                if k == dr {
                    if !first {
                        o += ", ";
                    }
                    first = false;
                    o += &format!("n{}", num_map[v]);
                }
            }
            o += " }\n";
        }
        o += "}\n";
        o
    }
}

/// Lazy iterator over the vertex list.
pub struct VertexIter<'a, V: VertexData, E: EdgeData> {
    g: &'a Graph<V, E>,
    cur: Option<VertexId>,
}
impl<V: VertexData, E: EdgeData> Iterator for VertexIter<'_, V, E> {
    type Item = VertexId;
    fn next(&mut self) -> Option<VertexId> {
        let c = self.cur?;
        self.cur = self.g.next_vertex(c);
        Some(c)
    }
}

/// Lazy iterator over one of a vertex's edge lists.
pub struct EdgeIter<'a, V: VertexData, E: EdgeData> {
    g: &'a Graph<V, E>,
    cur: Option<EdgeId>,
    way: GraphWay,
}
impl<V: VertexData, E: EdgeData> Iterator for EdgeIter<'_, V, E> {
    type Item = EdgeId;
    fn next(&mut self) -> Option<EdgeId> {
        let c = self.cur?;
        self.cur = self.g.way_next(c, self.way);
        Some(c)
    }
}

/// C++ `ostream << double` (`%g`, precision 6).
pub fn fmt_g(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "nan".into()
        } else if x > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    let exp = format!("{:.5e}", x); // d.ddddde[-]x
    let (mant, e) = exp.split_once('e').expect("exp form");
    let e: i32 = e.parse().expect("exp");
    if !(-4..6).contains(&e) {
        let m = trim_zeros(mant);
        let sign = if e < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", e.abs())
    } else {
        let prec = (5 - e) as usize;
        trim_zeros(&format!("{x:.prec$}"))
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}
