// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit-level boolean functions of a combinational body.
//!
//! [`sym_unit`] evaluates a loop-free body of two-state bit-vector operations symbolically: every
//! bit the body assigns becomes a node of a shared DAG over the bits it reads (`Var(slot, bit)`),
//! with the control flow merged by path conditions. The scheduler uses it to decide whether a
//! structural combinational cycle is logically acyclic (see `carc-schedule` `proof.rs`): that
//! needs the *function* a body computes, not only which bits it reads.
//!
//! Anything outside the supported set (four-state types, arithmetic, loops, calls, locals, non
//! constant selects, `inside`, ...) gives `None`: the caller then treats the unit as opaque.

use super::*;
use std::collections::HashMap;

/// A node of a [`Dag`].
pub type N = u32;

/// The constant-false node.
pub const FALSE: N = 0;
/// The constant-true node.
pub const TRUE: N = 1;

/// One node: a boolean function of the nodes it names.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Nd {
    /// A constant.
    Const(bool),
    /// Bit `bit` of storage `slot` as it was when the body started.
    Var(SlotId, u64),
    /// Negation.
    Not(N),
    /// Conjunction.
    And(N, N),
    /// Disjunction.
    Or(N, N),
    /// Exclusive or.
    Xor(N, N),
    /// `cond ? then : else`.
    Mux(N, N, N),
}

/// A hash-consed boolean DAG; children have smaller indices than their parents.
#[derive(Clone, Debug)]
pub struct Dag {
    /// The nodes; `FALSE` and `TRUE` are the first two.
    pub nodes: Vec<Nd>,
    map: HashMap<Nd, N>,
}

impl Default for Dag {
    fn default() -> Self {
        Self::new()
    }
}

impl Dag {
    /// A DAG holding the two constants.
    pub fn new() -> Self {
        let mut d = Dag {
            nodes: Vec::new(),
            map: HashMap::new(),
        };
        d.mk(Nd::Const(false));
        d.mk(Nd::Const(true));
        d
    }

    fn mk(&mut self, n: Nd) -> N {
        if let Some(i) = self.map.get(&n) {
            return *i;
        }
        let i = self.nodes.len() as N;
        self.nodes.push(n);
        self.map.insert(n, i);
        i
    }

    /// A variable bit.
    pub fn var(&mut self, s: SlotId, bit: u64) -> N {
        self.mk(Nd::Var(s, bit))
    }

    /// A constant.
    pub fn cst(&self, b: bool) -> N {
        if b { TRUE } else { FALSE }
    }

    /// `!a`.
    pub fn not(&mut self, a: N) -> N {
        match self.nodes[a as usize] {
            Nd::Const(b) => self.cst(!b),
            Nd::Not(x) => x,
            _ => self.mk(Nd::Not(a)),
        }
    }

    /// `a & b`.
    pub fn and(&mut self, a: N, b: N) -> N {
        if a == FALSE || b == FALSE {
            return FALSE;
        }
        if a == TRUE {
            return b;
        }
        if b == TRUE || a == b {
            return a;
        }
        if self.nodes[a as usize] == Nd::Not(b) || self.nodes[b as usize] == Nd::Not(a) {
            return FALSE;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        self.mk(Nd::And(a, b))
    }

    /// `a | b`.
    pub fn or(&mut self, a: N, b: N) -> N {
        if a == TRUE || b == TRUE {
            return TRUE;
        }
        if a == FALSE {
            return b;
        }
        if b == FALSE || a == b {
            return a;
        }
        if self.nodes[a as usize] == Nd::Not(b) || self.nodes[b as usize] == Nd::Not(a) {
            return TRUE;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        self.mk(Nd::Or(a, b))
    }

    /// `a ^ b`.
    pub fn xor(&mut self, a: N, b: N) -> N {
        if a == b {
            return FALSE;
        }
        if a == FALSE {
            return b;
        }
        if b == FALSE {
            return a;
        }
        if a == TRUE {
            return self.not(b);
        }
        if b == TRUE {
            return self.not(a);
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        self.mk(Nd::Xor(a, b))
    }

    /// `c ? t : e`.
    pub fn mux(&mut self, c: N, t: N, e: N) -> N {
        if c == TRUE || t == e {
            return t;
        }
        if c == FALSE {
            return e;
        }
        if t == TRUE && e == FALSE {
            return c;
        }
        if t == FALSE && e == TRUE {
            return self.not(c);
        }
        if e == FALSE {
            return self.and(c, t);
        }
        if t == FALSE {
            let nc = self.not(c);
            return self.and(nc, e);
        }
        if t == TRUE {
            return self.or(c, e);
        }
        if e == TRUE {
            let nc = self.not(c);
            return self.or(nc, t);
        }
        self.mk(Nd::Mux(c, t, e))
    }

    /// Does any bit of `v` hold? (`|v`.)
    pub fn any(&mut self, v: &[N]) -> N {
        let mut r = FALSE;
        for b in v {
            r = self.or(r, *b);
        }
        r
    }
}

/// What a body assigns, as functions of what it reads.
#[derive(Clone, Debug)]
pub struct SymUnit {
    /// The expressions.
    pub dag: Dag,
    /// Every bit the body may assign, with its final value (a bit not assigned on every path
    /// keeps its previous value on the others: its function contains `Var` of itself). Sorted by
    /// `(slot, bit)`.
    pub outs: Vec<((SlotId, u64), N)>,
}

/// Limit on the DAG size of one body.
const MAX_NODES: usize = 200_000;

type Overlay = HashMap<(SlotId, u64), N>;

struct Edge {
    cond: N,
    ov: Overlay,
}

/// The symbolic form of `body`, or `None` when it uses anything outside two-state bit-vector
/// operations over constant-select places with acyclic control flow.
pub fn sym_unit(env: Env<'_>, ctx: Ctx, body: &Body) -> Option<SymUnit> {
    let sc = Scan::new(env, ctx, body);
    let n = body.blocks.len();
    // reverse post order, rejecting back edges
    let mut order: Vec<usize> = Vec::new();
    let mut state = vec![0u8; n];
    let mut stack: Vec<(usize, Vec<BlockId>)> = Vec::new();
    stack.push((body.entry.index(), body.successors(body.entry)));
    state[body.entry.index()] = 1;
    while let Some((b, succ)) = stack.last_mut() {
        if let Some(s) = succ.pop() {
            match state[s.index()] {
                0 => {
                    state[s.index()] = 1;
                    let ss = body.successors(s);
                    stack.push((s.index(), ss));
                }
                1 => return None,
                _ => {}
            }
        } else {
            state[*b] = 2;
            order.push(*b);
            stack.pop();
        }
    }
    order.reverse();
    for b in &order {
        match &body.blocks[BlockId::new(*b)].term {
            Terminator::Jump(_)
            | Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Return(None)
            | Terminator::Unreachable => {}
            _ => return None,
        }
    }
    let mut dag = Dag::new();
    let mut vals: Vec<Option<Vec<N>>> = vec![None; body.values.len()];
    let mut incoming: Vec<Vec<Edge>> = (0..n).map(|_| Vec::new()).collect();
    incoming[body.entry.index()].push(Edge {
        cond: TRUE,
        ov: Overlay::new(),
    });
    let mut exits: Vec<Edge> = Vec::new();
    for &b in &order {
        let edges = std::mem::take(&mut incoming[b]);
        let (pc, mut ov) = merge(&mut dag, edges);
        if pc == FALSE {
            continue;
        }
        let blk = &body.blocks[BlockId::new(b)];
        for &v in &blk.ops {
            let vd = &body.values[v];
            if let Op::Write { place, value, kind } = &vd.op {
                if !matches!(kind, WriteKind::Blocking) {
                    return None;
                }
                let mut locs = Vec::new();
                write_locs(&sc, place, &mut locs)?;
                let bits = vals[value.index()].as_ref()?;
                if bits.len() as u64 != locs.iter().map(|l| l.size).sum::<u64>() {
                    return None;
                }
                // `{a, b} = v`: the first element takes the most significant bits
                let mut at = 0usize;
                for loc in locs.iter().rev() {
                    for i in 0..loc.size {
                        ov.insert((loc.slot, loc.lo + i), bits[at]);
                        at += 1;
                    }
                }
                continue;
            }
            let r = eval_op(&sc, &mut dag, &vals, &ov, v)?;
            vals[v.index()] = Some(r);
            if dag.nodes.len() > MAX_NODES {
                return None;
            }
        }
        match &blk.term {
            Terminator::Jump(t) => incoming[t.index()].push(Edge { cond: pc, ov }),
            Terminator::Branch {
                cond, then_, else_, ..
            } => {
                let c = vals[cond.index()].as_ref()?;
                let c = dag.any(c);
                let ct = dag.and(pc, c);
                let nc = dag.not(c);
                let ce = dag.and(pc, nc);
                incoming[then_.index()].push(Edge {
                    cond: ct,
                    ov: ov.clone(),
                });
                incoming[else_.index()].push(Edge { cond: ce, ov });
            }
            Terminator::Switch {
                value,
                cases,
                default,
                mode,
                ..
            } => {
                if *mode != CaseMode::Case {
                    return None;
                }
                let sv = vals[value.index()].clone()?;
                let mut taken = FALSE;
                for (lab, tgt) in cases {
                    let mut m = FALSE;
                    for it in &lab.items {
                        let CaseItem::Value(iv) = it else { return None };
                        let iv = vals[iv.index()].as_ref()?;
                        if iv.len() != sv.len() {
                            return None;
                        }
                        let mut eq = TRUE;
                        for (a, b) in sv.iter().zip(iv) {
                            let x = dag.xor(*a, *b);
                            let nx = dag.not(x);
                            eq = dag.and(eq, nx);
                        }
                        m = dag.or(m, eq);
                    }
                    let nt = dag.not(taken);
                    let fresh = dag.and(m, nt);
                    let c = dag.and(pc, fresh);
                    incoming[tgt.index()].push(Edge {
                        cond: c,
                        ov: ov.clone(),
                    });
                    taken = dag.or(taken, m);
                }
                let nt = dag.not(taken);
                let c = dag.and(pc, nt);
                incoming[default.index()].push(Edge { cond: c, ov });
            }
            Terminator::Return(None) => exits.push(Edge { cond: pc, ov }),
            Terminator::Unreachable => {}
            _ => return None,
        }
    }
    let (_, fin) = merge(&mut dag, exits);
    let mut outs: Vec<((SlotId, u64), N)> = Vec::new();
    for (k, x) in fin {
        if dag.nodes[x as usize] != Nd::Var(k.0, k.1) {
            outs.push((k, x));
        }
    }
    outs.sort_unstable_by_key(|(k, _)| *k);
    Some(SymUnit { dag, outs })
}

/// Combine the states reaching a block: exactly one incoming edge is taken per activation, so
/// the merged value of a bit is a chain of selects on the edge conditions.
fn merge(dag: &mut Dag, mut edges: Vec<Edge>) -> (N, Overlay) {
    match edges.len() {
        0 => return (FALSE, Overlay::new()),
        1 => {
            let e = edges.pop().expect("one edge");
            return (e.cond, e.ov);
        }
        _ => {}
    }
    let mut keys: Vec<(SlotId, u64)> = edges.iter().flat_map(|e| e.ov.keys().copied()).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut pc = FALSE;
    for e in &edges {
        pc = dag.or(pc, e.cond);
    }
    let mut out = Overlay::new();
    for k in keys {
        let mut it = edges.iter().rev();
        let last = it.next().expect("edges");
        let mut v = match last.ov.get(&k) {
            Some(x) => *x,
            None => dag.var(k.0, k.1),
        };
        for e in it {
            let x = match e.ov.get(&k) {
                Some(x) => *x,
                None => dag.var(k.0, k.1),
            };
            v = dag.mux(e.cond, x, v);
        }
        out.insert(k, v);
    }
    (pc, out)
}

/// The exact locations of a store target, most significant first (an lvalue concatenation has
/// several).
fn write_locs(sc: &Scan<'_>, p: &Place, out: &mut Vec<Loc>) -> Option<()> {
    if let Place::Concat(parts) = p {
        for q in parts {
            write_locs(sc, q, out)?;
        }
        return Some(());
    }
    out.push(one_loc(sc, p)?);
    Some(())
}

fn one_loc(sc: &Scan<'_>, p: &Place) -> Option<Loc> {
    if !matches!(p.root(), Some(Place::Var(_) | Place::Hier(..))) || !sc.place_plain(p) {
        return None;
    }
    let mut v = Vec::new();
    sc.locs(p, &mut v);
    match v.as_slice() {
        [l] if l.exact && !matches!(l.ty, LTy::Opaque) => Some(*l),
        _ => None,
    }
}

fn width_of(sc: &Scan<'_>, v: ValueId) -> Option<u32> {
    let vd = sc.body.values.get(v)?;
    let bi = sc.env.d.types.bits_info(vd.ty)?;
    (!bi.four_state).then_some(bi.width)
}

fn eval_op(
    sc: &Scan<'_>,
    dag: &mut Dag,
    vals: &[Option<Vec<N>>],
    ov: &Overlay,
    v: ValueId,
) -> Option<Vec<N>> {
    let vd = &sc.body.values[v];
    let get = |x: &ValueId| vals[x.index()].as_ref();
    // the result is two-state `w` bits wide
    let w = match &vd.op {
        Op::Const(Const::Bits(c)) => {
            if c.has_unknown() {
                return None;
            }
            let mut r = Vec::with_capacity(c.width as usize);
            for i in 0..c.width as usize {
                r.push(dag.cst(c.value[i / 64] >> (i % 64) & 1 == 1));
            }
            return Some(r);
        }
        _ => width_of(sc, v)? as usize,
    };
    let r: Vec<N> = match &vd.op {
        Op::Read(p) => {
            let loc = one_loc(sc, p)?;
            if loc.size != w as u64 {
                return None;
            }
            (0..w as u64)
                .map(|i| match ov.get(&(loc.slot, loc.lo + i)) {
                    Some(x) => *x,
                    None => dag.var(loc.slot, loc.lo + i),
                })
                .collect()
        }
        Op::Un(op, a) => {
            let a = get(a)?.clone();
            match op {
                UnOp::Not => {
                    if a.len() != w {
                        return None;
                    }
                    a.iter().map(|x| dag.not(*x)).collect()
                }
                UnOp::LogNot => {
                    let x = dag.any(&a);
                    vec![dag.not(x)]
                }
                UnOp::RedOr => vec![dag.any(&a)],
                UnOp::RedNor => {
                    let x = dag.any(&a);
                    vec![dag.not(x)]
                }
                UnOp::RedAnd | UnOp::RedNand => {
                    let mut r = TRUE;
                    for b in &a {
                        r = dag.and(r, *b);
                    }
                    vec![if *op == UnOp::RedNand { dag.not(r) } else { r }]
                }
                UnOp::RedXor | UnOp::RedXnor => {
                    let mut r = FALSE;
                    for b in &a {
                        r = dag.xor(r, *b);
                    }
                    vec![if *op == UnOp::RedXnor { dag.not(r) } else { r }]
                }
                _ => return None,
            }
        }
        Op::Bin(op, a, b) => {
            let (a, b) = (get(a)?.clone(), get(b)?.clone());
            match op {
                BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Xnor => {
                    if a.len() != w || b.len() != w {
                        return None;
                    }
                    a.iter()
                        .zip(&b)
                        .map(|(x, y)| match op {
                            BinOp::And => dag.and(*x, *y),
                            BinOp::Or => dag.or(*x, *y),
                            BinOp::Xor => dag.xor(*x, *y),
                            _ => {
                                let t = dag.xor(*x, *y);
                                dag.not(t)
                            }
                        })
                        .collect()
                }
                BinOp::LogAnd | BinOp::LogOr => {
                    let (x, y) = (dag.any(&a), dag.any(&b));
                    vec![if *op == BinOp::LogAnd {
                        dag.and(x, y)
                    } else {
                        dag.or(x, y)
                    }]
                }
                BinOp::Eq | BinOp::Ne | BinOp::CaseEq | BinOp::CaseNe => {
                    if a.len() != b.len() {
                        return None;
                    }
                    let mut eq = TRUE;
                    for (x, y) in a.iter().zip(&b) {
                        let d = dag.xor(*x, *y);
                        let nd = dag.not(d);
                        eq = dag.and(eq, nd);
                    }
                    vec![if matches!(op, BinOp::Ne | BinOp::CaseNe) {
                        dag.not(eq)
                    } else {
                        eq
                    }]
                }
                _ => return None,
            }
        }
        Op::Concat(parts) => {
            let mut r = Vec::new();
            for p in parts.iter().rev() {
                r.extend(get(p)?.iter().copied());
            }
            r
        }
        Op::Replicate(a, n) => {
            let a = get(a)?;
            let mut r = Vec::new();
            for _ in 0..*n {
                r.extend(a.iter().copied());
            }
            r
        }
        Op::Extract { value, lsb, width } => {
            let a = get(value)?;
            let c = sc.cval(*lsb, 0)?;
            if c < 0 {
                return None;
            }
            (0..*width as usize)
                .map(|i| a.get(c as usize + i).copied().unwrap_or(FALSE))
                .collect()
        }
        Op::ZExt(a) => {
            let mut r = get(a)?.clone();
            if r.len() > w {
                return None;
            }
            r.resize(w, FALSE);
            r
        }
        Op::SExt(a) => {
            let mut r = get(a)?.clone();
            if r.len() > w || r.is_empty() {
                return None;
            }
            let s = *r.last().expect("non-empty");
            r.resize(w, s);
            r
        }
        Op::Trunc(a) => {
            let r = get(a)?;
            if r.len() < w {
                return None;
            }
            r[..w].to_vec()
        }
        Op::Cast(a) => {
            let r = get(a)?;
            if r.len() != w {
                return None;
            }
            r.clone()
        }
        Op::Mux(c, a, b) => {
            let c = dag.any(&get(c)?.clone());
            let (a, b) = (get(a)?.clone(), get(b)?.clone());
            if a.len() != w || b.len() != w {
                return None;
            }
            a.iter().zip(&b).map(|(x, y)| dag.mux(c, *x, *y)).collect()
        }
        _ => return None,
    };
    (r.len() == w).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_simplifies_boolean_identities() {
        let mut d = Dag::new();
        let x = d.var(SlotId::new(0), 0);
        let y = d.var(SlotId::new(0), 1);
        let nx = d.not(x);
        assert_eq!(d.not(nx), x);
        assert_eq!(d.and(x, nx), FALSE);
        assert_eq!(d.or(x, nx), TRUE);
        assert_eq!(d.xor(x, x), FALSE);
        assert_eq!(d.and(x, TRUE), x);
        assert_eq!(d.or(x, FALSE), x);
        assert_eq!(d.mux(TRUE, x, y), x);
        assert_eq!(d.mux(y, x, x), x);
        assert_eq!(d.mux(y, TRUE, FALSE), y);
        // the same function is the same node
        assert_eq!(d.and(x, y), d.and(y, x));
        let m = d.mux(y, x, nx);
        assert!(matches!(d.nodes[m as usize], Nd::Mux(..)));
    }
}
