//! The must-write dataflow of a body, aware of counted loops.
//!
//! A loop `for (i = c0; i < N; i += s) body` whose bounds are constants runs its body for the
//! known values `c0, c0 + s, ...` of `i`. The bits the body writes on every path of one iteration
//! (with `i` replaced by its value, so `x[i] = ...` is the exact element `x[k]`) are therefore
//! written by the whole loop, and the union over the iterations is added to the loop header.
//! Without this, `for (i = 0; i < 4; i++) x[i] = y[i];` would count as a conditional write of
//! `x` (a dynamic index only has a hull), and an `always_comb` made of such loops as a latch.
//!
//! Only the canonical shape is taken: a header block ending in `iv < bound` / `iv <= bound`
//! (or the mirrored `bound > iv`), exactly one entry edge from outside that ends in a
//! constant initialisation of `iv`, exactly one back edge from a latch that increments `iv` by
//! a positive constant as its only write to `iv`, no other way out of the loop than the header's
//! exit, and no `disable`, suspension or call inside (apart from a call with input-only
//! arguments whose callee never touches the counter, when `must_writes` was given the callees'
//! accesses). Anything else stays an ordinary cycle
//! (which contributes nothing, as before). Not taken from Verilator: `V3Sched.cpp` proves
//! nothing about loops, `V3Unroll.cpp` unrolls them in the tree instead.

use super::*;
use std::cell::Cell;
use std::collections::HashMap;

/// Most iterations of one loop that are evaluated (the cost is `trips * body`).
const MAX_TRIPS: usize = 4096;
/// Most blocks visited by all the per-iteration solves of one body.
const BUDGET: u64 = 4_000_000;

type StoreRow = (
    AccessSet,
    AccessSet,
    Option<AccessSet>,
    Vec<(SlotId, i64)>,
    AccessSet,
);

struct Canon {
    head: BlockId,
    entry: BlockId,
    /// Loop blocks other than the header.
    region: Vec<BlockId>,
    iv: Place,
    init: ValueId,
    bound: ValueId,
    inclusive: bool,
    step: i64,
}

struct Must<'s, 'a> {
    sc: &'s Scan<'a>,
    canon: Vec<Option<Canon>>,
    budget: Cell<u64>,
    /// The budget ran out: a forward result may be missing iterations.
    overflow: Cell<bool>,
    /// The values that use each value as an operand, and the values a terminator uses.
    users: (Vec<Vec<ValueId>>, Vec<bool>),
}

/// What the forward pass found out about reads and writes.
#[derive(Default)]
struct Col {
    bad: AccessBuf,
    /// `bad` with reads narrowed through chains of constant extracts (`Unit::covered` uses it)
    bad_deep: AccessBuf,
    wrote: AccessBuf,
    used: AccessBuf,
}

/// The place a chain of selects starts from.
fn root(p: &Place) -> &Place {
    match p {
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => root(b),
        o => o,
    }
}

fn touches(p: &Place, iv: &Place) -> bool {
    match root(p) {
        Place::Concat(parts) => parts.iter().any(|q| touches(q, iv)),
        r => r == iv,
    }
}

impl<'a> Scan<'a> {
    fn peel(&self, mut v: ValueId) -> ValueId {
        while let Op::SExt(a) | Op::ZExt(a) | Op::Cast(a) | Op::Trunc(a) = &self.body.values[v].op {
            v = *a;
        }
        v
    }

    /// The whole variable `v` reads, when it is a plain variable.
    fn counter_of(&self, v: ValueId) -> Option<&'a Place> {
        match &self.body.values[self.peel(v)].op {
            Op::Read(p @ (Place::Var(_) | Place::Local(_))) => Some(p),
            _ => None,
        }
    }

    fn detect(&self, head: BlockId, preds: &[Vec<BlockId>]) -> Option<Canon> {
        let body = self.body;
        let Terminator::Branch {
            cond, then_, else_, ..
        } = &body.blocks[head].term
        else {
            return None;
        };
        let (entry, exit) = (*then_, *else_);
        if preds[head.index()].len() != 2 || head == body.entry {
            return None;
        }
        let Op::Bin(op, a, b) = &body.values[*cond].op else {
            return None;
        };
        let (iv, bound, inclusive) = match op {
            BinOp::Lt => (self.counter_of(*a)?, *b, false),
            BinOp::Le => (self.counter_of(*a)?, *b, true),
            BinOp::Gt => (self.counter_of(*b)?, *a, false),
            BinOp::Ge => (self.counter_of(*b)?, *a, true),
            _ => return None,
        };
        // blocks reachable from the body without passing the header
        let n = body.blocks.len();
        let mut reach = vec![false; n];
        let mut stack = vec![entry];
        while let Some(x) = stack.pop() {
            if x == head || reach[x.index()] {
                continue;
            }
            reach[x.index()] = true;
            stack.extend(body.blocks[x].term.successors());
        }
        let (mut latch, mut pre) = (None, None);
        for p in &preds[head.index()] {
            let slot = if reach[p.index()] {
                &mut latch
            } else {
                &mut pre
            };
            if slot.replace(*p).is_some() {
                return None;
            }
        }
        let (latch, pre) = (latch?, pre?);
        if reach[exit.index()] || !reach[entry.index()] && entry != latch {
            return None;
        }
        // the loop: everything that reaches the latch inside `reach`
        let mut inl = vec![false; n];
        let mut stack = vec![latch];
        while let Some(x) = stack.pop() {
            if !reach[x.index()] || inl[x.index()] {
                continue;
            }
            inl[x.index()] = true;
            stack.extend(preds[x.index()].iter().copied());
        }
        let region: Vec<BlockId> = (0..n)
            .filter(|i| inl[*i])
            .map(BlockId::new)
            .collect::<Vec<_>>();
        // closed: nothing reachable leaves the loop, apart from the header's exit
        for x in &region {
            let t = &body.blocks[*x].term;
            if !matches!(
                t,
                Terminator::Jump(_) | Terminator::Branch { .. } | Terminator::Switch { .. }
            ) {
                return None;
            }
            if t.successors().iter().any(|s| *s != head && !inl[s.index()]) {
                return None;
            }
        }
        if (0..n).any(|i| reach[i] && !inl[i]) {
            return None;
        }
        // writes to the counter: exactly the step, in the latch; nothing else with effects
        let mut step = None;
        for x in &region {
            for v in &body.blocks[*x].ops {
                match &body.values[*v].op {
                    // a call with input-only arguments whose callee never touches the counter
                    Op::Call { args, .. }
                        if self.callee.is_some_and(|c| {
                            args.iter().all(|a| !matches!(a, Arg::Place(_)))
                                && !c.overlaps(&self.place_set(iv))
                        }) => {}
                    Op::Call { .. } | Op::DpiCall { .. } | Op::Dpi(..) => return None,
                    Op::Disable(_) | Op::ScopeLeave(_) => return None,
                    Op::SysCall(_, args) if args.iter().any(|a| matches!(a, Arg::Place(_))) => {
                        return None;
                    }
                    Op::Write { place, value, kind } if touches(place, iv) => {
                        if *x != latch
                            || step.is_some()
                            || place != iv
                            || !matches!(kind, WriteKind::Blocking)
                        {
                            return None;
                        }
                        step = Some((*v, *value));
                    }
                    _ => {}
                }
            }
        }
        let (step_v, step_val) = step?;
        let Op::Bin(BinOp::Add, x, y) = &self.body.values[self.peel(step_val)].op else {
            return None;
        };
        let s = if self.counter_of(*x) == Some(iv) {
            self.cval(*y, 0)?
        } else if self.counter_of(*y) == Some(iv) {
            self.cval(*x, 0)?
        } else {
            return None;
        };
        if s < 1 {
            return None;
        }
        // nothing after the step reads the counter (it would see the next value)
        let ops = &body.blocks[latch].ops;
        let at = ops.iter().position(|v| *v == step_v)?;
        for v in &ops[at + 1..] {
            if let Op::Read(p) = &body.values[*v].op
                && touches(p, iv)
            {
                return None;
            }
        }
        // the last write to the counter in the preheader initialises it
        let init = body.blocks[pre]
            .ops
            .iter()
            .rev()
            .find_map(|v| match &body.values[*v].op {
                Op::Write { place, value, kind } if touches(place, iv) => {
                    (place == iv && matches!(kind, WriteKind::Blocking)).then_some(*value)
                }
                _ => None,
            })?;
        Some(Canon {
            head,
            entry,
            region: region.into_iter().filter(|x| *x != head).collect(),
            iv: iv.clone(),
            init,
            bound,
            inclusive,
            step: s,
        })
    }
}

impl Must<'_, '_> {
    /// The values the counter takes, or `None` if they are not constants (given the counters
    /// of the enclosing loops) or too many.
    fn trips(&self, c: &Canon) -> Option<(Vec<i64>, i64)> {
        let lo = self.sc.cval(c.init, 0)?;
        let n = self.sc.cval(c.bound, 0)?;
        let lim = 1i64 << 30;
        if lo.abs() >= lim || n.abs() >= lim {
            return None;
        }
        let mut out = Vec::new();
        let mut k = lo;
        while if c.inclusive { k <= n } else { k < n } {
            if out.len() >= MAX_TRIPS {
                return None;
            }
            out.push(k);
            k += c.step;
        }
        Some((out, k))
    }

    /// The bits the loop headed by `head` writes in all its iterations.
    fn loop_writes(&self, head: usize) -> AccessSet {
        let Some(c) = &self.canon[head] else {
            return AccessSet::new();
        };
        let Some((trips, _)) = self.trips(c) else {
            return AccessSet::new();
        };
        let mut w = AccessSet::new();
        for k in trips {
            if self.budget.get() < c.region.len() as u64 {
                return AccessSet::new();
            }
            self.sc.subst.borrow_mut().push((c.iv.clone(), k));
            let s = self.solve(&c.region, c.entry);
            self.sc.subst.borrow_mut().pop();
            w = w.union(&s);
        }
        w
    }

    /// Must-written bits of the paths from `entry` to the end of `region` (blocks whose
    /// successors all lie outside it end a path).
    fn solve(&self, region: &[BlockId], entry: BlockId) -> AccessSet {
        let body = self.sc.body;
        self.budget
            .set(self.budget.get().saturating_sub(region.len() as u64));
        let n = body.blocks.len();
        let mut inr = vec![false; n];
        for b in region {
            inr[b.index()] = true;
        }
        let meet = |a: &AccessSet, b: &AccessSet| a.subtract(&a.subtract(b));
        let mut own: Vec<AccessSet> = vec![AccessSet::new(); n];
        for b in region {
            let mut buf = AccessBuf::default();
            for v in &body.blocks[*b].ops {
                if let Op::Write {
                    place,
                    kind: WriteKind::Blocking,
                    ..
                } = &body.values[*v].op
                {
                    for a in self.sc.place_set(place).iter().filter(|a| a.exact) {
                        buf.push(*a);
                    }
                }
            }
            let mut s = buf.finish();
            if self.canon[b.index()].is_some() {
                s = s.union(&self.loop_writes(b.index()));
            }
            own[b.index()] = s;
        }
        // None = "everything" (not yet constrained).
        let mut out: Vec<Option<AccessSet>> = vec![None; n];
        for _ in 0..(4 * region.len() + 8) {
            let mut changed = false;
            for b in region.iter().rev() {
                let bi = b.index();
                let succs: Vec<BlockId> = self
                    .sc
                    .live_successors(&body.blocks[*b].term)
                    .into_iter()
                    .filter(|s| inr[s.index()])
                    .collect();
                let mut m: Option<AccessSet> = if succs.is_empty() {
                    Some(AccessSet::new())
                } else {
                    None
                };
                for s in succs {
                    if let Some(so) = &out[s.index()] {
                        m = Some(match m {
                            None => so.clone(),
                            Some(m) => meet(&m, so),
                        });
                    }
                }
                let new = m.map(|m| m.union(&own[bi]));
                if new != out[bi] {
                    out[bi] = new;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        out[entry.index()].take().unwrap_or_default()
    }
}

/// See [`super::must_writes`].
fn setup<'s, 'a>(sc: &'s Scan<'a>) -> Must<'s, 'a> {
    let body = sc.body;
    let n = body.blocks.len();
    let mut preds: Vec<Vec<BlockId>> = vec![Vec::new(); n];
    for (bi, b) in body.blocks.iter().enumerate() {
        for s in b.term.successors() {
            preds[s.index()].push(BlockId::new(bi));
        }
    }
    let canon = (0..n).map(|i| sc.detect(BlockId::new(i), &preds)).collect();
    let users = value_users(body);
    Must {
        sc,
        canon,
        budget: Cell::new(BUDGET),
        overflow: Cell::new(false),
        users,
    }
}

/// See [`super::must_writes`].
pub(super) fn run(sc: &Scan<'_>) -> AccessSet {
    let m = setup(sc);
    let all: Vec<BlockId> = (0..sc.body.blocks.len()).map(BlockId::new).collect();
    m.solve(&all, sc.body.entry)
}

/// The stores of counted loops with the loop counter replaced by each value it takes (lane
/// v8-cal3): `for (e = 0; e < 24; e++) hwif.KEY_CTRL[e].x.we = ..` writes the 24 exact fields, not
/// the hull of the whole variable that a run-time index gives. Two always_comb blocks that write
/// other fields of one struct then do not conflict (LRM 9.2.2: one always_comb per variable's
/// longest static prefix). Returns the values of the blocking and non-blocking stores covered
/// (the caller skips their hull) and the bits they write, never exact (a store may be guarded).
/// A loop nest that is not counted, has too many trips or runs out of the budget is left to the
/// hull. Opt-in (`CARC_LOOP_WRITES=1`): with it Caliptra's `soc_ifc_top` comb blocks that write
/// `soc_ifc_reg_hwif_in` in counted loops stop conflicting, become static, and the hello test no
/// longer finishes (docs/spikes/v8-cal3.md section 4).
pub(super) struct LoopWrites {
    pub covered: Vec<bool>,
    pub blocking: AccessSet,
    pub nba: AccessSet,
}

pub(super) fn loop_may_writes(sc: &Scan<'_>) -> Option<LoopWrites> {
    std::env::var_os("CARC_LOOP_WRITES")?;
    let m = setup(sc);
    let body = sc.body;
    if m.canon.iter().all(|c| c.is_none()) {
        return None;
    }
    // `CARC_LOOP_WRITES_ONLY=<n>,<n>..`: only bodies with this many values take part (bisecting)
    let log = std::env::var_os("CARC_LOOP_WRITES_LOG").is_some();
    if log {
        eprintln!("LOOPW body values={}", body.values.len());
    }
    if let Some(only) = std::env::var_os("CARC_LOOP_WRITES_ONLY")
        && !only
            .to_string_lossy()
            .split(',')
            .any(|x| x.trim().parse::<usize>().ok() == Some(body.values.len()))
    {
        return None;
    }
    let n = body.blocks.len();
    // inner[b]: the loop headers whose region holds block b
    let heads: Vec<usize> = (0..n).filter(|i| m.canon[*i].is_some()).collect();
    let mut owner: Vec<Option<usize>> = vec![None; n]; // innermost canonical loop of each block
    let mut size: Vec<usize> = vec![usize::MAX; n];
    for &h in &heads {
        let c = m.canon[h].as_ref()?;
        for b in c.region.iter().chain(std::iter::once(&c.head)) {
            if c.region.len() + 1 < size[b.index()] {
                size[b.index()] = c.region.len() + 1;
                owner[b.index()] = Some(h);
            }
        }
    }
    // the innermost canonical loop strictly around each canonical loop header
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut psize: Vec<usize> = vec![usize::MAX; n];
    for &h in &heads {
        for &o in &heads {
            let Some(c) = m.canon[o].as_ref().filter(|_| o != h) else {
                continue;
            };
            if c.region.iter().any(|b| b.index() == h) && c.region.len() < psize[h] {
                psize[h] = c.region.len();
                parent[h] = Some(o);
            }
        }
    }
    let in_other = |h: usize| parent[h].is_some();
    let mut out = LoopWrites {
        covered: vec![false; body.values.len()],
        blocking: AccessSet::new(),
        nba: AccessSet::new(),
    };
    let mut any = false;
    for &h in heads.iter().filter(|h| !in_other(**h)) {
        let mut buf = (AccessBuf::default(), AccessBuf::default(), Vec::new());
        if m.expand(h, &owner, &parent, &mut buf) {
            let inexact = |s: AccessBuf| {
                AccessSet::from_raw(
                    s.finish()
                        .iter()
                        .map(|a| Access { exact: false, ..*a })
                        .collect(),
                )
            };
            out.blocking = out.blocking.union(&inexact(buf.0));
            out.nba = out.nba.union(&inexact(buf.1));
            for v in buf.2 {
                out.covered[v.index()] = true;
            }
            any = true;
        }
    }
    any.then_some(out)
}

/// `CARC_LOOP_WRITES_VAR=<n>,<n>..`: only stores whose root variable has one of these indices are
/// expanded (bisecting).
fn var_wanted(place: &Place) -> bool {
    let Some(only) = std::env::var_os("CARC_LOOP_WRITES_VAR") else {
        return true;
    };
    let v = match place.root() {
        Some(Place::Var(v) | Place::Hier(_, v)) => v.index(),
        _ => return std::env::var("CARC_LOOP_WRITES_VAR").is_ok_and(|t| t.starts_with('!')),
    };
    let text = only.to_string_lossy();
    let (not, list) = match text.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, &*text),
    };
    list.split(',')
        .any(|x| x.trim().parse::<usize>().ok() == Some(v))
        != not
}

impl Must<'_, '_> {
    /// The stores of the blocks `owner` assigns to loop `head`, for every value of its counter,
    /// recursing into the counted loops nested in it. False when a trip count is not constant
    /// or the budget is gone (nothing recorded is then to be used).
    fn expand(
        &self,
        head: usize,
        owner: &[Option<usize>],
        parent: &[Option<usize>],
        out: &mut (AccessBuf, AccessBuf, Vec<ValueId>),
    ) -> bool {
        let Some(c) = &self.canon[head] else {
            return false;
        };
        let Some((trips, _)) = self.trips(c) else {
            return false;
        };
        let body = self.sc.body;
        let own: Vec<BlockId> = c
            .region
            .iter()
            .copied()
            .filter(|b| owner[b.index()] == Some(head))
            .collect();
        let inner: Vec<usize> = c
            .region
            .iter()
            .map(|b| b.index())
            .filter(|b| self.canon[*b].is_some() && parent[*b] == Some(head))
            .collect();
        for k in trips {
            if self.budget.get() < c.region.len() as u64 {
                return false;
            }
            self.budget
                .set(self.budget.get().saturating_sub(c.region.len() as u64));
            self.sc.subst.borrow_mut().push((c.iv.clone(), k));
            let mut ok = true;
            for b in &own {
                for v in &body.blocks[*b].ops {
                    if let Op::Write { place, kind, .. } = &body.values[*v].op
                        && var_wanted(place)
                    {
                        match kind {
                            WriteKind::Blocking => self.sc.place_into_w(place, &mut out.0),
                            WriteKind::NonBlocking { .. } => {
                                self.sc.place_into_w(place, &mut out.1)
                            }
                            _ => {}
                        }
                    }
                }
            }
            // an inner loop whose own header has no constant bounds under this value of the
            // outer counter is not expanded: the whole nest is left to the hull
            for &i in &inner {
                ok &= self.expand(i, owner, parent, out);
            }
            self.sc.subst.borrow_mut().pop();
            if !ok {
                return false;
            }
        }
        for b in &own {
            for v in &body.blocks[*b].ops {
                if let Op::Write {
                    place,
                    kind: WriteKind::Blocking | WriteKind::NonBlocking { .. },
                    ..
                } = &body.values[*v].op
                    && var_wanted(place)
                {
                    out.2.push(*v);
                }
            }
        }
        true
    }
}

/// See [`super::private_temps`] (the caller has excluded calls and suspension).
pub(super) fn temps(sc: &Scan<'_>, start: BlockId) -> (AccessSet, AccessSet) {
    let m = setup(sc);
    let body = sc.body;
    let all: Vec<BlockId> = (0..body.blocks.len()).map(BlockId::new).collect();
    let mut col = Col::default();
    // the fixed point first with throw-away collectors, then one pass over the settled states
    m.fsolve(&all, start, AccessSet::new(), &mut col, true);
    if m.overflow.get() {
        return (AccessSet::new(), AccessSet::new());
    }
    // only bits the body really uses (reads back after assigning) are temporaries; a variable
    // that is just written is a signal whoever else looks at it
    let w = col.wrote.finish();
    let u = col.used.finish();
    let bad = col.bad.finish();
    let bad_deep = col.bad_deep.finish();
    if std::env::var_os("CARC_TEMPS_DEBUG").is_some() {
        eprintln!("TEMPS wrote {:?}\n used {:?}\n bad {:?}", w, u, bad);
    }
    let temps = w.subtract(&w.subtract(&u)).subtract(&bad);
    // every bit the body writes whose reads (if there are any) are all preceded by a write
    let covered = if std::env::var_os("CARC_NO_COVERED").is_some() {
        temps.clone()
    } else {
        w.subtract(&bad_deep)
    };
    (temps, covered)
}

impl Must<'_, '_> {
    /// The effect of the straight-line ops of `b` on the must-written set `cur`; reads and
    /// writes are recorded in `col`.
    fn walk(&self, b: BlockId, mut cur: AccessSet, col: &mut Col) -> AccessSet {
        let body = self.sc.body;
        for v in &body.blocks[b].ops {
            match &body.values[*v].op {
                Op::Read(p) => {
                    let acc = self.needed(*v, self.sc.place_set(p));
                    let open = acc.subtract(&cur);
                    for a in open.iter() {
                        col.bad.push(*a);
                    }
                    let deep =
                        super::needed_bits_deep(self.sc, &self.users, *v, self.sc.place_set(p));
                    for a in deep.subtract(&cur).iter() {
                        col.bad_deep.push(*a);
                    }
                    for a in acc.subtract(&open).iter() {
                        col.used.push(*a);
                    }
                }
                Op::Write {
                    place,
                    kind: WriteKind::Blocking,
                    ..
                } => {
                    let set = self.sc.place_set(place);
                    let mut buf = AccessBuf::default();
                    for a in set.iter().filter(|a| a.exact) {
                        buf.push(*a);
                        col.wrote.push(*a);
                    }
                    cur = cur.union(&buf.finish());
                    // an inexact store may leave bits unwritten: it makes them non-temporary,
                    // unless they were assigned on every path before it (a store at an unknown
                    // index into bits `x = y;` already wrote keeps them assigned)
                    for a in set.iter().filter(|a| !a.exact) {
                        for r in AccessSet::from_raw(vec![*a]).subtract(&cur).iter() {
                            col.bad.push(*r);
                            col.bad_deep.push(*r);
                        }
                    }
                }
                Op::Write { place, .. } => {
                    for a in self.sc.place_set(place).iter() {
                        col.bad.push(*a);
                        col.bad_deep.push(*a);
                    }
                }
                _ => {}
            }
        }
        cur
    }

    /// See [`needed_bits`].
    fn needed(&self, v: ValueId, acc: AccessSet) -> AccessSet {
        needed_bits(self.sc, &self.users, v, acc)
    }

    /// A counted loop run through: iteration by iteration with the counter fixed, then the
    /// last evaluation of the header that leaves it.
    fn run_loop(
        &self,
        head: BlockId,
        c: &Canon,
        ks: &[i64],
        end: i64,
        mut cur: AccessSet,
        col: &mut Col,
    ) -> AccessSet {
        for k in ks.iter().copied().chain(std::iter::once(end)) {
            if self.budget.get() < c.region.len() as u64 {
                self.overflow.set(true);
                return AccessSet::new();
            }
            self.sc.subst.borrow_mut().push((c.iv.clone(), k));
            cur = self.walk(head, cur, col);
            if k != end {
                cur = self
                    .fsolve(&c.region, c.entry, cur, col, true)
                    .unwrap_or_default();
            }
            self.sc.subst.borrow_mut().pop();
        }
        cur
    }

    /// Forward must-written dataflow over `region` from `entry` (which starts with `cur_in`),
    /// with the counted loops of the region run through. Returns the set holding where the
    /// paths end (blocks without a successor inside the region), or `None` if none does.
    /// `settle` runs the fixed point with throw-away collectors before the pass that records.
    fn fsolve(
        &self,
        region: &[BlockId],
        entry: BlockId,
        cur_in: AccessSet,
        col: &mut Col,
        settle: bool,
    ) -> Option<AccessSet> {
        let body = self.sc.body;
        let n = body.blocks.len();
        self.budget
            .set(self.budget.get().saturating_sub(region.len() as u64));
        let mut inr = vec![false; n];
        for b in region {
            inr[b.index()] = true;
        }
        // loops to run through; one nested in another is left to the outer one
        let mut summ: HashMap<usize, (Vec<i64>, i64)> = HashMap::new();
        let mut skip = vec![false; n];
        for b in region {
            if let Some(c) = &self.canon[b.index()]
                && let Some(t) = self.trips(c)
            {
                summ.insert(b.index(), t);
            }
        }
        for h in summ.keys() {
            for x in &self.canon[*h].as_ref().expect("loop").region {
                skip[x.index()] = true;
            }
        }
        summ.retain(|h, _| !skip[*h]);
        let blocks: Vec<BlockId> = region
            .iter()
            .copied()
            .filter(|b| !skip[b.index()])
            .collect();
        let succs = |b: BlockId| -> Vec<BlockId> {
            let all = match (summ.contains_key(&b.index()), &body.blocks[b].term) {
                (true, Terminator::Branch { else_, .. }) => vec![*else_],
                (_, t) => t.successors(),
            };
            all.into_iter()
                .filter(|s| inr[s.index()] && !skip[s.index()])
                .collect()
        };
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for b in &blocks {
            for s in succs(*b) {
                preds[s.index()].push(b.index());
            }
        }
        let meet = |a: &AccessSet, b: &AccessSet| a.subtract(&a.subtract(b));
        let transfer = |b: BlockId, inp: AccessSet, col: &mut Col| -> AccessSet {
            match summ.get(&b.index()) {
                Some((ks, end)) => {
                    let c = self.canon[b.index()].as_ref().expect("loop");
                    self.run_loop(b, c, ks, *end, inp, col)
                }
                None => self.walk(b, inp, col),
            }
        };
        let input = |b: BlockId, out: &[Option<AccessSet>]| -> Option<AccessSet> {
            if b == entry {
                return Some(cur_in.clone());
            }
            let mut m: Option<AccessSet> = None;
            for p in &preds[b.index()] {
                if let Some(po) = &out[*p] {
                    m = Some(match m {
                        None => po.clone(),
                        Some(m) => meet(&m, po),
                    });
                }
            }
            m
        };
        let mut out: Vec<Option<AccessSet>> = vec![None; n];
        if settle {
            for _ in 0..(4 * blocks.len() + 8) {
                let mut changed = false;
                for b in &blocks {
                    let Some(inp) = input(*b, &out) else { continue };
                    let new = transfer(*b, inp, &mut Col::default());
                    if out[b.index()].as_ref() != Some(&new) {
                        out[b.index()] = Some(new);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        // one more pass over the settled entry sets, recording
        for b in &blocks {
            if let Some(inp) = input(*b, &out) {
                transfer(*b, inp, col);
            }
        }
        let mut res: Option<AccessSet> = None;
        for b in &blocks {
            if succs(*b).is_empty()
                && let Some(o) = &out[b.index()]
            {
                res = Some(match res {
                    None => o.clone(),
                    Some(r) => meet(&r, o),
                });
            }
        }
        res
    }
}

/// See [`super::write_deps`]. A store inside a counted loop makes one entry per iteration, with
/// the counter's value in its place and address (so `x[i] = f(y[i])` depends on `y[k]` only);
/// the counter itself may be a body-local variable then, as it carries no data.
pub(super) fn deps(sc: &Scan<'_>) -> Option<CombDeps> {
    let body = sc.body;
    let m = setup(sc);
    let is_iv = |p: &Place| m.canon.iter().flatten().any(|c| &c.iv == p);
    let mut blk_of = vec![usize::MAX; body.values.len()];
    for (bi, b) in body.blocks.iter().enumerate() {
        for v in &b.ops {
            blk_of[v.index()] = bi;
        }
    }
    // a counter is only read where its loop is
    let in_loop = |p: &Place, v: ValueId| {
        m.canon.iter().flatten().any(|c| {
            &c.iv == p
                && blk_of[v.index()] != usize::MAX
                && (blk_of[v.index()] == c.head.index()
                    || c.region.iter().any(|b| b.index() == blk_of[v.index()]))
        })
    };
    let plain_place = |p: &Place| {
        matches!(
            p.root(),
            Some(Place::Var(_) | Place::Hier(..) | Place::Pkg(..))
        )
    };
    for (id, vd) in body.values.iter_enumerated() {
        let ok = match &vd.op {
            Op::Read(p) => plain_place(p) || matches!(p, Place::Local(_)) && in_loop(p, id),
            Op::Write { place, kind, .. } => {
                (plain_place(place) || matches!(place, Place::Local(_)) && is_iv(place))
                    && matches!(
                        kind,
                        WriteKind::Blocking | WriteKind::NonBlocking { delay: None }
                    )
            }
            Op::Const(_)
            | Op::Un(..)
            | Op::Bin(..)
            | Op::Inside(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..) => true,
            _ => false,
        };
        if !ok {
            return None;
        }
    }
    let mut ctl: Vec<ValueId> = Vec::new();
    for b in body.blocks.iter() {
        match &b.term {
            Terminator::Jump(_)
            | Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Return(_)
            | Terminator::Unreachable => b.term.operands(&mut |v| ctl.push(v)),
            _ => return None,
        }
    }
    let mut control = sc.cone(&ctl);
    let mut stores = Vec::new();
    let all: Vec<BlockId> = (0..body.blocks.len()).map(BlockId::new).collect();
    let mut ok = true;
    let cd = control_deps(body);
    m.stores(&all, &mut stores, &mut control, &mut ok, cd.as_deref());
    if !ok {
        return None;
    }
    let stores = stores
        .into_iter()
        .map(|(writes, reads, ctl, aligned, rest)| {
            // without control dependences every condition of the body decides every store
            let c = ctl.as_ref().unwrap_or(&control);
            WriteDep {
                writes,
                reads: reads.union(c),
                aligned,
                rest: rest.union(c),
            }
        })
        .collect();
    Some(CombDeps { stores, control })
}

impl Must<'_, '_> {
    /// The stores of `blocks`, one entry per store and, inside counted loops, per iteration.
    /// `ok` turns false when a body-local counter's loop cannot be run through.
    fn stores(
        &self,
        blocks: &[BlockId],
        out: &mut Vec<StoreRow>,
        control: &mut AccessSet,
        ok: &mut bool,
        cd: Option<&[Vec<usize>]>,
    ) {
        let mut cache: HashMap<usize, AccessSet> = HashMap::new();
        let (sc, body) = (self.sc, self.sc.body);
        let mut inr = vec![false; body.blocks.len()];
        for b in blocks {
            inr[b.index()] = true;
        }
        let mut summ: HashMap<usize, (Vec<i64>, i64)> = HashMap::new();
        let mut skip = vec![false; body.blocks.len()];
        for b in blocks {
            if let Some(c) = &self.canon[b.index()] {
                match self.trips(c) {
                    Some(t) => {
                        summ.insert(b.index(), t);
                    }
                    None if matches!(c.iv, Place::Local(_)) => *ok = false,
                    None => {}
                }
            }
        }
        for h in summ.keys() {
            for x in &self.canon[*h].as_ref().expect("loop").region {
                skip[x.index()] = true;
            }
        }
        summ.retain(|h, _| !skip[*h]);
        for b in blocks.iter().filter(|b| !skip[b.index()]) {
            for v in &body.blocks[*b].ops {
                let Op::Write { place, value, .. } = &body.values[*v].op else {
                    continue;
                };
                if matches!(place, Place::Local(_)) {
                    continue;
                }
                let mut addr = Vec::new();
                place.values(&mut |v| addr.push(v));
                let addr = sc.cone(&addr);
                *control = control.union(&addr);
                // the conditions that decide whether this block runs (its control dependences)
                let ctl = cd.map(|cd| {
                    cache
                        .entry(b.index())
                        .or_insert_with(|| {
                            let mut roots = Vec::new();
                            for c in &cd[b.index()] {
                                body.blocks[BlockId::new(*c)]
                                    .term
                                    .operands(&mut |v| roots.push(v));
                            }
                            sc.cone(&roots)
                        })
                        .clone()
                });
                let pset = sc.place_set(place);
                // a store of an exact interval whose value is built from concatenations and
                // bitwise operations: one entry per range of bits with its own inputs
                let split = match pset.as_slice() {
                    [a] if a.exact => sc
                        .vwidth(*value)
                        .filter(|w| u64::from(*w) == a.hi - a.lo)
                        .and_then(|_| sc.segs(*value, 0)),
                    _ => None,
                };
                match (split, pset.as_slice()) {
                    (Some(sg), [a]) => {
                        for x in sg {
                            let mut buf = AccessBuf::default();
                            for (slot, off) in &x.al {
                                let (lo, hi) = (*off + i64::from(x.lo), *off + i64::from(x.hi));
                                if lo >= 0 {
                                    buf.push(Access {
                                        slot: *slot,
                                        lo: lo as u64,
                                        hi: hi as u64,
                                        exact: true,
                                    });
                                }
                            }
                            let rest = x.whole.union(&addr);
                            let reads = buf.finish().union(&rest);
                            let aligned: Vec<(SlotId, i64)> =
                                x.al.iter()
                                    .map(|(slot, off)| (*slot, *off - a.lo as i64))
                                    .collect();
                            let writes = AccessSet::from_raw(vec![Access {
                                slot: a.slot,
                                lo: a.lo + u64::from(x.lo),
                                hi: a.lo + u64::from(x.hi),
                                exact: true,
                            }]);
                            out.push((writes, reads, ctl.clone(), aligned, rest));
                        }
                    }
                    _ => {
                        let reads = sc.cone(&[*value]).union(&addr);
                        out.push((pset, reads.clone(), ctl, Vec::new(), reads));
                    }
                }
            }
        }
        for (h, (ks, _)) in &summ {
            let c = self.canon[*h].as_ref().expect("loop");
            for k in ks {
                if self.budget.get() < c.region.len() as u64 {
                    *ok = false;
                    return;
                }
                self.budget
                    .set(self.budget.get().saturating_sub(c.region.len() as u64));
                sc.subst.borrow_mut().push((c.iv.clone(), *k));
                self.stores(&c.region, out, control, ok, cd);
                sc.subst.borrow_mut().pop();
            }
        }
    }
}

/// For each block, the blocks whose branch decides whether it runs: its control dependences
/// (a block depends on a branch when it post-dominates one successor of it and not the branch
/// itself), closed transitively. `None` for a body too large or with a block that cannot reach
/// an exit, where every condition is taken to decide every store.
fn control_deps(body: &Body) -> Option<Vec<Vec<usize>>> {
    let n = body.blocks.len();
    if n > 3000 {
        return None;
    }
    let words = n.div_ceil(64);
    let succs: Vec<Vec<usize>> = body
        .blocks
        .iter()
        .map(|b| b.term.successors().into_iter().map(|s| s.index()).collect())
        .collect();
    // post-dominator sets, from "everything" down
    let full = vec![!0u64; words];
    let mut pd: Vec<Vec<u64>> = vec![full; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev() {
            let mut new = if succs[b].is_empty() {
                vec![0u64; words]
            } else {
                let mut m = pd[succs[b][0]].clone();
                for s in &succs[b][1..] {
                    for (a, x) in m.iter_mut().zip(&pd[*s]) {
                        *a &= *x;
                    }
                }
                m
            };
            new[b / 64] |= 1 << (b % 64);
            if new != pd[b] {
                pd[b] = new;
                changed = true;
            }
        }
    }
    let has = |set: &[u64], i: usize| set[i / 64] >> (i % 64) & 1 == 1;
    // a block that cannot reach an exit keeps the full set
    if n > 1 && (0..n).any(|b| (0..n).all(|i| has(&pd[b], i))) {
        return None;
    }
    let mut direct: Vec<Vec<usize>> = vec![Vec::new(); n];
    for c in 0..n {
        if succs[c].len() < 2 {
            continue;
        }
        for (b, d) in direct.iter_mut().enumerate() {
            let strict_c = b != c && has(&pd[c], b);
            if !strict_c && succs[c].iter().any(|s| has(&pd[*s], b)) {
                d.push(c);
            }
        }
    }
    // transitive closure
    let mut out = direct.clone();
    for b in 0..n {
        let mut seen: Vec<bool> = vec![false; n];
        let mut work: Vec<usize> = direct[b].clone();
        let mut acc = Vec::new();
        while let Some(c) = work.pop() {
            if std::mem::replace(&mut seen[c], true) {
                continue;
            }
            acc.push(c);
            work.extend(direct[c].iter().copied());
        }
        out[b] = acc;
    }
    Some(out)
}

/// The inputs of the bits `lo..hi` of a value: reads that map bit for bit (output bit `b` reads
/// bit `b + off` of the slot) and reads that decide the whole segment.
#[derive(Clone)]
struct Seg {
    lo: u32,
    hi: u32,
    al: Vec<(SlotId, i64)>,
    whole: AccessSet,
}

impl Scan<'_> {
    fn vwidth(&self, v: ValueId) -> Option<u32> {
        let i = self.env.d.types.bits_info(self.body.values[v].ty)?;
        Some(i.width)
    }

    /// Per-bit-range inputs of value `v`, as a partition of `0..width`; `None` when the value
    /// has no useful structure (the caller then uses the whole cone for all bits).
    fn segs(&self, v: ValueId, depth: u8) -> Option<Vec<Seg>> {
        if depth > 24 {
            return None;
        }
        let w = self.vwidth(v)?;
        let whole = |a: AccessSet| {
            vec![Seg {
                lo: 0,
                hi: w,
                al: Vec::new(),
                whole: a,
            }]
        };
        let merge = |l: Vec<Seg>, r: Vec<Seg>| -> Vec<Seg> {
            let mut cuts: Vec<u32> = vec![0, w];
            for x in l.iter().chain(r.iter()) {
                cuts.push(x.lo);
                cuts.push(x.hi);
            }
            cuts.sort_unstable();
            cuts.dedup();
            let mut out = Vec::new();
            for c in cuts.windows(2) {
                let (a, b) = (c[0], c[1]);
                let mut seg = Seg {
                    lo: a,
                    hi: b,
                    al: Vec::new(),
                    whole: AccessSet::new(),
                };
                for x in l.iter().chain(r.iter()) {
                    if x.lo <= a && b <= x.hi {
                        for al in &x.al {
                            if !seg.al.contains(al) {
                                seg.al.push(*al);
                            }
                        }
                        seg.whole = seg.whole.union(&x.whole);
                    }
                }
                out.push(seg);
            }
            out
        };
        match &self.body.values[v].op {
            Op::Const(_) => Some(vec![Seg {
                lo: 0,
                hi: w,
                al: Vec::new(),
                whole: AccessSet::new(),
            }]),
            Op::Read(p) => {
                let set = self.place_set(p);
                match set.as_slice() {
                    [a] if a.exact && a.hi - a.lo == u64::from(w) => Some(vec![Seg {
                        lo: 0,
                        hi: w,
                        al: vec![(a.slot, a.lo as i64)],
                        whole: AccessSet::new(),
                    }]),
                    _ => Some(whole(set)),
                }
            }
            Op::Concat(parts) => {
                let mut out = Vec::new();
                let mut sh = w;
                for pv in parts {
                    let pw = self.vwidth(*pv)?;
                    sh = sh.checked_sub(pw)?;
                    for mut x in self.segs(*pv, depth + 1)? {
                        x.lo += sh;
                        x.hi += sh;
                        for al in &mut x.al {
                            al.1 -= i64::from(sh);
                        }
                        out.push(x);
                    }
                }
                (sh == 0).then_some(out)
            }
            Op::Extract { value, lsb, width } => {
                let c = self.cval(*lsb, 0).filter(|c| *c >= 0)? as u32;
                let iw = self.vwidth(*value)?;
                if c.checked_add(*width)? > iw || *width != w {
                    return None;
                }
                let mut out = Vec::new();
                for mut x in self.segs(*value, depth + 1)? {
                    let (lo, hi) = (x.lo.max(c), x.hi.min(c + w));
                    if lo >= hi {
                        continue;
                    }
                    x.lo = lo - c;
                    x.hi = hi - c;
                    for al in &mut x.al {
                        al.1 += i64::from(c);
                    }
                    out.push(x);
                }
                Some(out)
            }
            Op::Trunc(a) if self.vwidth(*a)? >= w => {
                let mut out = Vec::new();
                for mut x in self.segs(*a, depth + 1)? {
                    if x.lo >= w {
                        continue;
                    }
                    x.hi = x.hi.min(w);
                    out.push(x);
                }
                Some(out)
            }
            Op::ZExt(a) => {
                let aw = self.vwidth(*a)?;
                let mut out = self.segs(*a, depth + 1)?;
                if aw < w {
                    out.push(Seg {
                        lo: aw,
                        hi: w,
                        al: Vec::new(),
                        whole: AccessSet::new(),
                    });
                }
                Some(out)
            }
            Op::Un(UnOp::Not, a) if self.vwidth(*a)? == w => self.segs(*a, depth + 1),
            Op::Bin(BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Xnor, a, b)
                if self.vwidth(*a)? == w && self.vwidth(*b)? == w =>
            {
                Some(merge(self.segs(*a, depth + 1)?, self.segs(*b, depth + 1)?))
            }
            Op::Mux(c, a, b) if self.vwidth(*a)? == w && self.vwidth(*b)? == w => {
                let m = merge(self.segs(*a, depth + 1)?, self.segs(*b, depth + 1)?);
                let cc = self.cone(&[*c]);
                Some(
                    m.into_iter()
                        .map(|mut x| {
                            x.whole = x.whole.union(&cc);
                            x
                        })
                        .collect(),
                )
            }
            _ => Some(whole(self.cone(&[v]))),
        }
    }
}
