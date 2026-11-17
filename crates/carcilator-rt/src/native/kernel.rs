// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The event kernel of a natively generated model: threads, waiters, and the active / inactive /
//! NBA regions plus the timed queue.
//!
//! It mirrors `carc-interp`'s default (event-driven) scheduler step for step (`sched.rs`:
//! `run_inner`, `settle`, `notify`/`check_waiter`, `wake`, `subscribe`), because the generated
//! model must produce the interpreter's observable behaviour. The differences are all
//! representation: generated functions replace the op loop; processes keep their resume point
//! and live SSA values in a generated frame (they are plain data in the world `W`); a pending
//! non-blocking write is a boxed closure instead of an interpreter `PendingWrite`.
//!
//! Verilator reference for the structure: `include/verilated.cpp` `VerilatedEvalLoop` and
//! `V3Sched.cpp` (act/nba regions). Departure: Verilator orders by a static schedule; this is the
//! dynamic partition (the scheduled part is generated code, see `carc-codegen-native`).
//!
//! Regions beyond Active/Inactive/NBA are additive and cost nothing when unused: Observed and
//! Reactive queues drained after the NBA region (assertions, clocking blocks), a Preponed list
//! run at the start of each time step (`$sampled` shadows) and the Postponed region at its end
//! (`$strobe`, `$monitor`, Postponed processes). A Reactive thread's non-blocking writes and
//! `#0` waits use the ordinary NBA/Inactive regions (the interpreter has a separate Re-NBA and
//! Re-Inactive; the clocking blocks it is used for only write blocking).
//!
//! Not modelled (the generator refuses designs that need them): program blocks, `force`,
//! event `iff` guards.

use super::bitvec::{Bit, BitVec};
use super::dynv::{Step, Value};
use crate::context::Context;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

/// Event-control edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    /// Any change of the value.
    Change,
    /// Rising edge of bit 0 (`posedge`).
    Pos,
    /// Falling edge of bit 0 (`negedge`).
    Neg,
}

/// One watched piece of a variable.
#[derive(Clone, Debug)]
pub struct Term {
    /// The variable's cell.
    pub cell: u32,
    /// Offset of the watched bits.
    pub lsb: i64,
    /// Width of the watched bits (0 watches the whole cell).
    pub width: u32,
    /// The edge.
    pub edge: Edge,
    /// Value at the last check (unused when `fast`).
    pub last: BitVec,
    /// A whole two-state variable of at most 128 bits, tracked as a plain integer in `lv`
    /// (no `BitVec` is built for it).
    pub fast: bool,
    /// Value at the last check of a `fast` term (the value plane of an `n4` term).
    pub lv: u128,
    /// A narrow (1 to 64 bit) four-state select of a bit vector: `lv` and `lu` hold its value and
    /// unknown planes at the last check and `last` is not kept up to date (no `BitVec` is built
    /// or compared per notification).
    pub n4: bool,
    /// The unknown plane of an `n4` term at the last check.
    pub lu: u64,
    /// Width of the select of an `n4` term.
    pub nw: u32,
    /// Value at the last check of a whole non-bit variable (a real, string, array or
    /// composite), compared as a [`Value`] like `carc-interp`'s `subscribe_cells`.
    pub lval: Option<Value>,
    /// A bit-vector member of a non-bit variable (a struct field, an array element) watched
    /// through these steps; `last` holds its value at the last check.
    pub steps: Option<Vec<super::dynv::Step>>,
    /// A watched part of a composite variable or of a heap object (a class field, an array
    /// element): how to read the watched value out of the notified one.
    pub get: Option<Getter>,
    /// The `iff` guard of the term (LRM 9.4.2.3): the address of a generated
    /// `fn(&mut W, &mut Kernel<W>) -> BitVec` (the model's own `W`), evaluated when the term's
    /// event occurs; the term fires only when it returns 1.
    pub guard: Option<*const ()>,
    /// An event term (`@(e)` on a named event kept as a value): a trigger, not a change of a
    /// value, so the initialisation fire of `--legacy-change-init` does not apply to it.
    pub ev: bool,
}

/// The read function of a location term.
type GetFn = dyn Fn(Option<&Value>) -> Value;

/// Reads the watched value of a [`Term`]: given the whole notified value of a variable cell, or
/// `None` for a heap notification ([`Kernel::notify_heap`]).
#[derive(Clone)]
pub struct Getter(std::rc::Rc<GetFn>);

impl Getter {
    pub fn new(f: impl Fn(Option<&Value>) -> Value + 'static) -> Self {
        Getter(std::rc::Rc::new(f))
    }
}

impl std::fmt::Debug for Getter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Getter")
    }
}

/// The terms of one wait; one or two is the common case and needs no allocation.
pub type Terms = smallvec::SmallVec<[Term; 2]>;

/// A watched whole variable, `last` taken from its current value.
pub fn term_cell(cell: u32, edge: Edge, now: &BitVec) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: now.clone(),
        fast: false,
        lv: u128::from(now.val_plane().first().copied().unwrap_or(0)),
        n4: now.width() > 0 && now.width() <= 64,
        lu: now.unk_plane().first().copied().unwrap_or(0),
        nw: now.width(),
        lval: None,
        steps: None,
        get: None,
        guard: None,
        ev: false,
    }
}

/// A watched whole four-state variable of `width` (1 to 64) bits held as one packed two-plane field
/// (value plane below, unknown plane above): [`term_cell`] without building a `BitVec`. The term is
/// a narrow (`n4`) one, whose remembered value lives in `lv` and `lu`; `last` is a placeholder.
#[inline]
pub fn term_q(cell: u32, edge: Edge, width: u32, packed: u128) -> Term {
    let m = if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: BitVec::placeholder(),
        fast: false,
        lv: u128::from((packed as u64) & m),
        n4: true,
        lu: ((packed >> width) as u64) & m,
        nw: width,
        lval: None,
        steps: None,
        get: None,
        guard: None,
        ev: false,
    }
}

/// A watched whole two-state variable of at most 128 bits, currently `now`.
pub fn term_u(cell: u32, edge: Edge, now: u128) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: BitVec::placeholder(),
        fast: true,
        lv: now,
        n4: false,
        lu: 0,
        nw: 0,
        lval: None,
        steps: None,
        get: None,
        guard: None,
        ev: false,
    }
}

/// [`term_u`] for the event terms of the event-driven threads: the same term
/// under a name the generated-code scans (`term_cells`, `prune_notifies`) tell apart from the typed fast path's
/// `term_u`, whose threads never took a start-of-run snapshot.
#[inline]
pub fn term_nu(cell: u32, edge: Edge, now: u128) -> Term {
    term_u(cell, edge, now)
}

/// A watched whole non-bit variable (change of the value only), currently `now`.
pub fn term_val(cell: u32, now: Value) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge: Edge::Change,
        last: BitVec::placeholder(),
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: Some(now),
        steps: None,
        get: None,
        guard: None,
        ev: false,
    }
}

/// A watched named event kept as a whole value (`@(e)`): see [`Term::ev`].
pub fn term_event(cell: u32, now: Value) -> Term {
    Term {
        ev: true,
        ..term_val(cell, now)
    }
}

/// A watched bit-vector member of a non-bit variable (`always @(posedge s.clk)`), reached through
/// `steps`; `edge` applies to its bit 0. `now` is the whole variable.
pub fn term_member(cell: u32, edge: Edge, now: &Value, steps: Vec<super::dynv::Step>) -> Term {
    let last = match super::dynv::get_steps(now, &steps) {
        Some(Value::Bits(b)) => b,
        _ => BitVec::placeholder(),
    };
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last,
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: None,
        steps: Some(steps),
        get: None,
        guard: None,
        ev: false,
    }
}

/// A watched bit range.
pub fn term_bits(cell: u32, edge: Edge, now: &BitVec, lsb: i64, width: u32) -> Term {
    let sel = now.sel(lsb, width);
    Term {
        cell,
        lsb,
        width,
        edge,
        last: sel.clone(),
        fast: false,
        lv: u128::from(sel.val_plane()[0]),
        n4: width > 0
            && width <= 64
            && lsb >= 0
            && lsb as u64 + u64::from(width) <= u64::from(now.width()),
        lu: sel.unk_plane()[0],
        nw: width,
        lval: None,
        steps: None,
        get: None,
        guard: None,
        ev: false,
    }
}

/// A term on the heap cell that fires on every heap store (a condition over objects, which is
/// re-evaluated at each one): its getter returns a fresh value each time.
pub fn term_heap(heap: u32) -> Term {
    let n = std::rc::Rc::new(std::cell::Cell::new(0u64));
    term_loc(
        heap,
        Edge::Change,
        Value::Void,
        Getter::new(move |_| {
            n.set(n.get() + 1);
            Value::Bits(BitVec::from_u64(64, n.get()))
        }),
    )
}

/// A watched location inside a composite variable (`get` reads it from the cell's value) or in
/// the heap (cell [`Kernel::heap_cell`]), currently `now`; `carc-interp`'s `event_terms` with a
/// `Loc` that has steps.
pub fn term_loc(cell: u32, edge: Edge, now: Value, get: Getter) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: BitVec::placeholder(),
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: Some(now),
        steps: None,
        get: Some(get),
        guard: None,
        ev: false,
    }
}

/// A watched element of a natively held unpacked array (two-state, at most 128 bits), currently
/// `now`: the term of `always @(arr[i])` and of an implicit read `arr[3]`. The array has no
/// [`Value`]: its stores call [`Kernel::notify_elem`] with the element and its new value.
pub fn term_nelem(cell: u32, edge: Edge, idx: u32, width: u32, now: u128) -> Term {
    let last = if width <= 64 {
        BitVec::from_u64(width, now as u64)
    } else {
        BitVec::from_planes(width, &[now as u64, (now >> 64) as u64], &[0, 0])
    };
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last,
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: None,
        steps: Some(vec![Step::Elem(idx as usize)]),
        get: None,
        guard: None,
        ev: false,
    }
}

/// [`term_nelem`] for an element of more than 128 bits, currently `now`.
pub fn term_nelem_big(cell: u32, edge: Edge, idx: u32, now: BitVec) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: now,
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: None,
        steps: Some(vec![Step::Elem(idx as usize)]),
        get: None,
        guard: None,
        ev: false,
    }
}

/// A watched natively held unpacked array as a whole (a read at a run-time index, a whole-array
/// read): it fires when any element changes ([`Kernel::notify_elem`] is called for changes only).
pub fn term_narr(cell: u32) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge: Edge::Change,
        last: BitVec::placeholder(),
        fast: false,
        lv: 0,
        n4: false,
        lu: 0,
        nw: 0,
        lval: None,
        steps: Some(Vec::new()),
        get: None,
        guard: None,
        ev: false,
    }
}

/// Bits `[lsb +: width]` (1 to 64, inside the vector) of a limb plane.
#[inline(always)]
fn plane_bits(p: &[u64], lsb: usize, width: u32) -> u64 {
    let (l, sh) = (lsb / 64, (lsb % 64) as u32);
    let mut v = p[l] >> sh;
    if sh > 0 && sh + width > 64 {
        v |= p[l + 1] << (64 - sh);
    }
    if width < 64 {
        v & ((1u64 << width) - 1)
    } else {
        v
    }
}

/// The four-state value of bit 0 of the planes `(v, u)`.
#[inline(always)]
fn plane_bit0(v: u64, u: u64) -> Bit {
    match (v & 1, u & 1) {
        (0, 0) => Bit::Zero,
        (1, 0) => Bit::One,
        (0, _) => Bit::X,
        _ => Bit::Z,
    }
}

/// Does `last` -> `cur` fire `edge` (four-state edge rules of LRM 9.4.2)?
fn bit_edge(edge: Edge, last: &BitVec, cur: &BitVec) -> bool {
    let bit0 = |v: &BitVec| if v.width() > 0 { v.bit(0) } else { Bit::X };
    let (o, n) = (bit0(last), bit0(cur));
    match edge {
        Edge::Change => cur != last,
        Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
        Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
    }
}

/// Would `cur` fire a waiter whose term last saw `old` (the same test `check_waiter` applies)?
fn term_hit(old: &Term, cur: &Term) -> bool {
    if let (Some(o), Some(n)) = (&old.lval, &cur.lval) {
        return o != n;
    }
    if old.fast && cur.fast {
        let (o, n) = (old.lv, cur.lv);
        return match cur.edge {
            Edge::Change => n != o,
            Edge::Pos => (o & 1) == 0 && (n & 1) == 1,
            Edge::Neg => (o & 1) == 1 && (n & 1) == 0,
        };
    }
    // two whole narrow four-state terms: their values are the planes (`term_q` keeps no `last`)
    if old.n4 && cur.n4 && old.width == 0 && cur.width == 0 && old.nw == cur.nw {
        let (ov, ou, nv, nu) = (old.lv as u64, old.lu, cur.lv as u64, cur.lu);
        let (o, n) = (plane_bit0(ov, ou), plane_bit0(nv, nu));
        return match cur.edge {
            Edge::Change => (ov, ou) != (nv, nu),
            Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
            Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
        };
    }
    let bit0 = |v: &BitVec| if v.width() > 0 { v.bit(0) } else { Bit::X };
    let (o, n) = (bit0(&old.last), bit0(&cur.last));
    match cur.edge {
        Edge::Change => cur.last != old.last,
        Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
        Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
    }
}

/// `CARC_NO_EDGE_FILTER=1` (read when the kernel is built): every change of a watched narrow variable looks at the
/// waiter, as before v9-tbkern.
fn edge_filter_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CARC_NO_EDGE_FILTER").is_none())
}

/// `CARC_NO_TICKSTEP=1` (read when the kernel is built): a time step whose only event is a clock generator's toggle takes the
/// general loop (queue the toggle in the Active region, pop it, scan the generators again), as before v9-tick.
fn tick_step_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CARC_NO_TICKSTEP").is_none())
}

/// `CARC_EDGE_UNSAFE=nosync` (unsound, for the reducer): the edge filter does not write the entry's value back to the
/// term it skipped, so a waiter that slept through its opposite edge misses the next one.
fn edge_nosync() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("CARC_EDGE_UNSAFE").is_ok_and(|v| v == "nosync"))
}

/// Identity of the running thread, passed to its function.
#[derive(Clone, Copy, Debug)]
pub struct Tc {
    /// Thread id.
    pub tid: u32,
    /// Instance index.
    pub inst: u32,
}

/// A thread body.
pub type ThreadFn<W> = fn(&mut W, &mut Kernel<W>, Tc);

/// A deferred action (a non-blocking write).
pub type WriteFn<W> = Box<dyn FnOnce(&mut W, &mut Kernel<W>)>;

/// A typed non-blocking write: a plain function (no captures), the value (at most 128 bits) and
/// the signed bit offset it lands at.
pub type WriteT<W> = fn(&mut W, &mut Kernel<W>, u128, i64);

/// A queue entry.
pub enum Item<W> {
    /// Run a thread.
    Run(u32, u32),
    /// Apply a non-blocking write.
    Write(WriteFn<W>),
    /// Apply a typed non-blocking write (`write(w, k, value, lsb)`): no allocation.
    WriteT(WriteT<W>, u128, i64),
    /// A free-running clock generator's toggle (`Kernel::new_tick`).
    Tick(u32),
}

/// `always #d c = ~c;` lowered to a timed event: no thread, frame or subscription.
struct Tick<W> {
    toggle: fn(&mut W, &mut Kernel<W>),
    period: u64,
    /// The first run only arms the timer (the thread's `#d` at time zero).
    armed: bool,
    /// When the next toggle is due and its place in the timed queue's insertion order
    /// (`u64::MAX`: not waiting; the toggle is queued as an item or finishing).
    at: u64,
    seq: u64,
}

/// Per-thread kernel state.
pub struct Thread<W> {
    /// The function.
    pub run: ThreadFn<W>,
    /// Instance index.
    pub inst: u32,
    /// Not finished.
    pub alive: bool,
    /// Already in a queue.
    pub queued: bool,
    /// Bumped on every subscription and firing; a waiter of an older epoch is stale.
    pub epoch: u64,
    /// An `always @(...)` with an explicit sensitivity list: statically triggered, woken last
    /// (the `wake_verilator_order` rule).
    pub static_always: bool,
    /// A combinational process (continuous assignment, port connection, `always @*`): woken into
    /// the comb region, which `settle` drains before the active region (`carc-interp`'s
    /// `regions.comb`). Only the hierarchical emitter sets it.
    pub comb: bool,
    /// The region the thread runs in: [`REGION_ACTIVE`], [`REGION_OBSERVED`] (an assertion or a
    /// clocking block's `#0` sampling) or [`REGION_REACTIVE`] (a clocking block's drive).
    pub region: u8,
    /// An `always_comb` that stays event driven: queued after the continuous assignments and
    /// port connections (`comb`), as `carc-interp`'s `regions.comb_late`.
    pub comb_late: bool,
    /// Subscribed by [`Kernel::subscribe_rearm`]: the next run only arms the thread again.
    pub rearm: bool,
    /// Bumped by `Kernel::redirect`: queued runs of an older generation are dropped.
    pub run_gen: u32,
    /// Subscribed once by [`Kernel::subscribe_persistent`]: the waiter stays in place when it
    /// fires (a combinational process waits on the same cells every time), so a run does not
    /// build, sort in and sweep out a new one.
    pub persist: bool,
    /// The process has a timing control for Verilator (see [`Kernel::no_init_fire`]).
    pub no_init: bool,
    /// Threads that wait on the same terms as this one and run right after it in the same
    /// activation instead of being woken on their own ([`Kernel::batch_join`]).
    pub batch: Vec<u32>,
    /// Block a thread whose first part ran as a static unit resumes at (`u32::MAX`: none); set
    /// by [`Kernel::delay_cont`] / [`Kernel::subscribe_cont`], read once by the thread function.
    pub cont: u32,
    /// Depth of a combinational thread in the design's combinational network (longest chain of
    /// combinational units ahead of it, [`Kernel::set_level`]); the comb queues run the
    /// shallowest woken thread first.
    pub level: u32,
    /// The program instance whose `initial` procedure this thread, or an ancestor of it, is
    /// (`u32::MAX`: none). LRM 24.3: the run ends when every such thread has ended; `$exit`
    /// ends the ones of one program.
    pub prog: u32,
    /// `process::suspend` was called on the thread; it does not run until `resume`.
    pub suspended: bool,
    /// A run of the suspended thread was held back; `resume` queues it again.
    pub susp_pending: bool,
}

/// A first-in first-out queue of items kept in one `Vec` with a read position: pushing is the inlined
/// `Vec::push`, which writes the item straight into the buffer. (`VecDeque::push_back` was an out-of-line call
/// that took the 48-byte item through a stack copy, a store-forwarding stall per push: v9-tbkern.) The buffer
/// is kept across drains; it is reset when the last item is taken.
///
/// Invariant: the slots `head..v.len()` hold the queued items; the slots below `head` were moved out (they are
/// not dropped again: `v.len()` is set to 0 before the vector is dropped or cleared).
struct Fifo<W> {
    v: Vec<Item<W>>,
    head: usize,
}

impl<W> Default for Fifo<W> {
    fn default() -> Self {
        Fifo::new()
    }
}

impl<W> Drop for Fifo<W> {
    fn drop(&mut self) {
        self.clear();
    }
}

impl<W> Fifo<W> {
    const fn new() -> Self {
        Fifo {
            v: Vec::new(),
            head: 0,
        }
    }
    #[inline(always)]
    fn push_back(&mut self, it: Item<W>) {
        self.v.push(it);
    }
    #[inline]
    fn push_front(&mut self, it: Item<W>) {
        if self.head > 0 {
            self.head -= 1;
            // SAFETY: the slot below `head` was moved out; `head - 1 < v.len()`.
            unsafe { std::ptr::write(self.v.as_mut_ptr().add(self.head), it) };
        } else {
            self.v.insert(0, it);
        }
    }
    #[inline(always)]
    fn pop_front(&mut self) -> Option<Item<W>> {
        let len = self.v.len();
        if self.head == len {
            return None;
        }
        // SAFETY: `head < len`, so the slot holds a queued item; it is moved out and `head` passes it.
        let it = unsafe { std::ptr::read(self.v.as_ptr().add(self.head)) };
        self.head += 1;
        if self.head == len {
            // SAFETY: every slot has been moved out
            unsafe { self.v.set_len(0) };
            self.head = 0;
        }
        Some(it)
    }
    #[inline(always)]
    fn is_empty(&self) -> bool {
        self.head == self.v.len()
    }
    fn len(&self) -> usize {
        self.v.len() - self.head
    }
    /// Drops the queued items; the buffer stays.
    fn clear(&mut self) {
        let (head, len) = (self.head, self.v.len());
        self.head = 0;
        // SAFETY: the slots below `head` are moved out: the length is zeroed first (a panic in a drop then leaks
        // the rest instead of dropping twice), then the queued ones are dropped in place.
        unsafe {
            self.v.set_len(0);
            let p = self.v.as_mut_ptr();
            std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(p.add(head), len - head));
        }
    }
    /// Moves every item of `other` to the back of this queue, in order.
    fn append(&mut self, other: &mut Fifo<W>) {
        while let Some(it) = other.pop_front() {
            self.v.push(it);
        }
    }
}

/// The comb regions' queue: woken threads by level, first in first out within a level. A thread
/// whose inputs are computed by other woken threads then runs after them (once, on the settled
/// inputs) instead of in wake-up order, where it ran once per input that arrived late.
struct LevelQ<W> {
    b: Vec<VecDeque<Item<W>>>,
    /// No bucket below this one holds an item.
    lo: usize,
    n: usize,
}

/// Deepest level kept apart (deeper threads share the last bucket).
const MAX_LEVEL: usize = 8191;

impl<W> LevelQ<W> {
    fn new() -> Self {
        LevelQ {
            b: Vec::new(),
            lo: usize::MAX,
            n: 0,
        }
    }
    fn push(&mut self, level: u32, it: Item<W>) {
        let l = (level as usize).min(MAX_LEVEL);
        if l >= self.b.len() {
            self.b.resize_with(l + 1, VecDeque::new);
        }
        self.b[l].push_back(it);
        self.lo = self.lo.min(l);
        self.n += 1;
    }
    fn pop(&mut self) -> Option<Item<W>> {
        if self.n == 0 {
            return None;
        }
        while self.b[self.lo].is_empty() {
            self.lo += 1;
        }
        self.n -= 1;
        let it = self.b[self.lo].pop_front();
        if self.n == 0 {
            self.lo = usize::MAX;
        }
        it
    }
    fn is_empty(&self) -> bool {
        self.n == 0
    }
}

/// The default region (comb or active, by [`Thread::comb`]).
pub const REGION_ACTIVE: u8 = 0;
/// The Observed region, after the NBA region has drained.
pub const REGION_OBSERVED: u8 = 1;
/// The Reactive region, after the Observed region has drained.
pub const REGION_REACTIVE: u8 = 2;

/// The `$monitor` of the design: its renderer, descriptor and the text printed last.
struct Monitor<W> {
    render: MonitorFn<W>,
    fd: Option<u64>,
    last: Option<Vec<u8>>,
    /// An argument is `$time`, `$stime` or `$realtime`: they appear in the line but a change of
    /// the time alone does not print one (21.2.3).
    uses_time: bool,
}

/// Renders a `$monitor` line (without the newline) from the current state.
pub type MonitorFn<W> = Box<dyn Fn(&mut W, &mut Kernel<W>) -> Vec<u8>>;

struct Waiter {
    thread: u32,
    epoch: u64,
    terms: Terms,
}

/// An `iff` guard queued by a notification, see [`Kernel::gq`].
#[derive(Clone, Copy)]
struct GuardDue {
    /// The waiter slot, valid while `wgen[wid]` equals `wver`.
    wid: u32,
    wver: u32,
    /// The cell whose update was the event.
    cell: u32,
    /// The generated guard function (see [`Term::guard`]).
    guard: *const (),
}

/// A cell's list entry: the waiter that wants to hear about the cell, and, when its only term on
/// the cell is a plain value comparison, a copy of that term's state, so that a notification
/// that changes nothing the term watches is dismissed from the list alone, without touching the
/// waiter (a 100-bit variable with 48 bit-select waiters took 48 cache misses per store, of
/// which two fired).
#[derive(Clone, Copy)]
struct Ent {
    /// Notification order, see [`Kernel::wkey`].
    key: u64,
    /// The value (kind 1: low half, `b` the high half) or value plane (kind 2) the term last
    /// saw, and the unknown plane (kind 2).
    a: u64,
    b: u64,
    wid: u32,
    /// The entry belongs to the waiter in slot `wid` while `wgen[wid]` equals this.
    wver: u32,
    /// Element (kind 3).
    idx: u32,
    /// 0: no filter; 1: a whole two-state variable of at most 128 bits (`Term::fast`); 2: a
    /// narrow select (`Term::n4`); 3: one element of an array variable, a two-state value of at
    /// most 128 bits (`a`, `b` as for kind 1).
    kind: u8,
    /// Select (kind 2): offset and width.
    lsb: u8,
    nw: u8,
    /// Kind 2, a whole variable watched for one edge by a waiter with no guard: 1 `posedge`, 2 `negedge`
    /// (0: none). A change that is not that edge is dismissed from the list alone, the term keeping the older
    /// value (written back from the entry before the term is next looked at: [`Kernel::sync_term`]).
    edge: u8,
}

impl Ent {
    fn new(key: u64, wid: u32, wver: u32) -> Self {
        Ent {
            key,
            a: 0,
            b: 0,
            wid,
            wver,
            idx: 0,
            kind: 0,
            lsb: 0,
            nw: 0,
            edge: 0,
        }
    }
    fn lv(&self) -> u128 {
        u128::from(self.a) | (u128::from(self.b) << 64)
    }
}

/// A timed queue entry: ordered by time, then by insertion.
struct Timed<W> {
    t: u64,
    seq: u64,
    item: Item<W>,
}

impl<W> PartialEq for Timed<W> {
    fn eq(&self, o: &Self) -> bool {
        (self.t, self.seq) == (o.t, o.seq)
    }
}
impl<W> Eq for Timed<W> {}
impl<W> PartialOrd for Timed<W> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl<W> Ord for Timed<W> {
    // Reversed: `BinaryHeap` is a max-heap and the earliest entry must come out first.
    fn cmp(&self, o: &Self) -> Ordering {
        (o.t, o.seq).cmp(&(self.t, self.seq))
    }
}

/// The new value of a notified cell.
#[derive(Clone, Copy)]
enum Now<'a> {
    Big(&'a BitVec),
    /// The whole value of a non-bit variable.
    Val(&'a Value),
    /// A two-state value of this width.
    Small(u32, u128),
    /// A two-state value of this width held as words (a wide native field, high bits zero): a
    /// `BitVec` is built only for a waiter that needs the whole value.
    Words(u32, &'a [u64]),
    /// One element of a natively held unpacked array changed: (index, width, new value).
    Elem(u32, u32, u128),
    /// As `Elem` for an element wider than 128 bits: (index, new value).
    ElemBig(u32, &'a BitVec),
}

impl Now<'_> {
    fn big(&self) -> std::borrow::Cow<'_, BitVec> {
        match *self {
            Now::Big(b) => std::borrow::Cow::Borrowed(b),
            Now::Val(_) => unreachable!("a value notification reached a bit term"),
            Now::ElemBig(_, b) => std::borrow::Cow::Borrowed(b),
            Now::Words(w, ws) => {
                std::borrow::Cow::Owned(BitVec::from_planes(w, ws, &vec![0u64; ws.len()]))
            }
            Now::Small(w, v) | Now::Elem(_, w, v) => std::borrow::Cow::Owned(if w <= 64 {
                BitVec::from_u64(w, v as u64)
            } else {
                BitVec::from_planes(w, &[v as u64, (v >> 64) as u64], &[0, 0])
            }),
        }
    }
}

/// A notification held back while a combinational process runs (see [`Kernel::defer_notes`]).
enum Pending {
    Big(BitVec),
    Val(Value),
    Small(u32, u128),
    Elem(u32, u32, u128),
    ElemBig(u32, BitVec),
}

/// How the run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// `$finish`.
    Finish,
    /// `$stop` / `$fatal`.
    Stop,
    /// Nothing left to run.
    Quiescent,
    /// An error (activation limit, ...).
    Error(String),
}

/// A model-internal waveform dumper ([`super::trace::Dumper`]) as the kernel holds it.
trait Dump<W> {
    fn dump(&mut self, w: &W, time: u64);
}

impl<W: 'static> Dump<W> for super::trace::Dumper<W> {
    fn dump(&mut self, w: &W, time: u64) {
        super::trace::Dumper::dump(self, w, time);
    }
}

/// The event kernel.
pub struct Kernel<W> {
    /// Free-running clock generators (`new_tick`).
    ticks: Vec<Tick<W>>,
    /// Simulation context: time, output, `$finish` state, random.
    pub ctx: Context,
    /// Open files (`$fopen`).
    pub files: super::fileio::Files,
    /// The model-internal dumper the first `$dumpvars` opened (`__Vm_dumperp`).
    dumper: Option<Box<dyn Dump<W>>>,
    /// The clause 21.7 dump (`$dumpvars` without `--trace*`) and the model's variables.
    lrm: crate::lrm_dump::LrmCtl,
    ports: crate::lrm_dump::PortsCtl,
    lrm_get: Vec<fn(&W, &mut carcilator_trace::lrm::Sampled)>,
    /// Threads.
    pub th: Vec<Thread<W>>,
    waiters: Vec<Option<Waiter>>,
    /// Vacated `waiters` slots, reused by `subscribe`.
    free_waiters: Vec<u32>,
    /// Per waiter slot, a number that changes whenever the slot's waiter is vacated: an entry
    /// of an older number is stale (see [`Ent::wver`]).
    wgen: Vec<u32>,
    /// Per cell, the waiters sorted by notification order: `(key, waiter slot)`, see
    /// [`Kernel::wkey`]. The key of a slot's current thread is fixed, so the list is kept sorted
    /// on insertion instead of sorting a copy on every notification.
    cell_waiters: Vec<Vec<Ent>>,
    heap: u32,
    /// `iff` guards due (LRM 9.4.2.3): a guarded term whose event just occurred is queued here by
    /// the notification and evaluated by [`Kernel::flush_guards`], which the generated code
    /// calls right after the store (the store's borrows have ended, so the guard gets a fresh
    /// `&mut W` from the caller and no two live `&mut` alias).
    gq: Vec<GuardDue>,
    /// The thread being run (`process::self()`).
    pub(crate) cur: u32,
    /// `1 +` the thread whose body is running, 0 between runs.
    running: u32,
    active: Fifo<W>,
    comb: LevelQ<W>,
    comb_late: LevelQ<W>,
    inactive: Fifo<W>,
    nba: Fifo<W>,
    /// Observed and Reactive regions (`carc-interp` `regions.observed`/`regions.reactive`).
    observed: Fifo<W>,
    reactive: Fifo<W>,
    /// Some program `initial` procedure was started (LRM 24.3: the run ends with them).
    prog_started: bool,
    /// A thread of a program ended since the last check.
    pub(crate) prog_dirty: bool,
    /// Preponed processes (`$sampled` shadow refresh): run at the start of every time step.
    preponed: Vec<u32>,
    /// Postponed processes (clocking-block output skew): run at the end of every time step.
    postponed: Vec<u32>,
    /// The time step the Preponed region last ran for.
    preponed_for: Option<u64>,
    /// `$strobe` requests of the current time step, printed in the Postponed region.
    strobes: Vec<WriteFn<W>>,
    monitor: Option<Monitor<W>>,
    monitor_off: bool,
    timeq: BinaryHeap<Timed<W>>,
    timeq_seq: u64,
    /// Latest generation of each inertial (delayed continuous-assignment) update, by key.
    inertial: std::collections::HashMap<u64, u64>,
    /// Set once the run must end.
    pub status: Option<Exit>,
    /// The run was already finishing when the running process was entered (`sched.rs`
    /// `finish_at_entry`).
    fin_entry: bool,
    activations: u64,
    /// `CARC_RT_STATS`: counters over the whole run (thread activations, notifications, waiters
    /// examined, waiters sorted, static evaluations).
    stats: [u64; 5],
    /// `CARC_RT_STATS=cells`: per cell, notifications, waiter checks and waiters that fired.
    cell_stats: Vec<[u64; 3]>,
    /// Counters the generated code bumps (`CARC_PROF_GEN=1`): comb steps run, clocked unit calls.
    pub counts: [u64; 16],
    /// Batch leaders by key ([`Kernel::batch_join`]).
    batch_leaders: std::collections::HashMap<u64, u32>,
    /// Zero-delay loop guard (0 = 50 million).
    pub max_activations: u64,
    /// `CARC_RT_LOOPDIAG`: histogram of the thread activations of the last 100000 before the
    /// zero-delay-loop abort, printed when it fires.
    loop_diag: bool,
    /// Set while a combinational process (`always_comb`, `always @*`, a continuous assignment)
    /// runs: its stores are reported to the waiters once it has finished, one notification per
    /// cell carrying the final value. A process that writes a default and then the real value
    /// (`y = 0; if (c) y = 1;`) changes `y` from its first to its last value, not through the
    /// default: waking readers on the transient value makes two such blocks that feed each
    /// other wake each other forever, where Verilator (value-compared triggers) settles.
    defer_notes: bool,
    /// Set by [`Kernel::replay_change`]: waiters take the value as their remembered one but do
    /// not wake.
    quiet: bool,
    pending: Vec<(u32, Pending)>,
    loop_hist: std::collections::HashMap<u32, u64>,
    /// Threads of `final` blocks.
    pub finals: Vec<u32>,
    /// Threads of `always @(change)` blocks Verilator makes combinational: they run once after the
    /// first settle (`carc_ir::runs_at_time0`); `run` wakes them.
    pub time0: Vec<u32>,
    /// The statically scheduled part of the design (one evaluation of the generated schedule),
    /// run when the active and inactive regions have drained, before the NBA region (the order
    /// of `carc-interp`'s scheduled mode, `sched.rs` `pending_static`).
    pub static_eval: Option<fn(&mut W, &mut Kernel<W>)>,
    /// Set by dynamic code when it writes something the static part reads.
    pub static_dirty: bool,
    /// The first `static_eval` left edges of the time-0 settle for a second evaluation that must
    /// wait until the `initial` blocks of time 0 have run (Verilator: `_eval_initial`, then
    /// `_eval_settle`, then the act region). [`Kernel::run`] and the model's `eval` turn it into
    /// `static_dirty` once the start-up has spawned and run them.
    pub late_static: bool,
    /// Combinational-only part of the static evaluation, run ahead of a thread that may read
    /// what it computes (comb logic is ahead of the active region in the interpreter).
    pub static_comb: Option<fn(&mut W, &mut Kernel<W>)>,
    /// A store changed an input of the static part since the combinational logic last settled.
    pub comb_dirty: bool,
    /// Inputs stored since the combinational logic last settled (each once).
    pub dirty_vars: Vec<u32>,
    dirty_seen: Vec<bool>,
    /// `CARC_RT_WHY`: cause of the pending static evaluation (cell + 1; 0 = generated code), histogram.
    why_cur: u32,
    why_hist: std::collections::HashMap<u32, u64>,
    why_on: bool,
    /// `CARC_RT_STEPLOG=from[:n]` (diagnostic): the event sequence of `n` time steps from tick `from`.
    diag: Option<Box<Diag>>,
    /// The last static evaluation committed clocked state (the static part's share of the NBA
    /// region): the event-driven non-blocking writes of the step are applied right after it, in
    /// the same region, before the threads it woke run.
    pub static_nba: bool,
    /// Forced cells (`force`): the cell, and the forced bits (`None`: the whole cell). The
    /// counterpart of `carc-interp`'s `Cell::forced`/`force_mask`.
    forced: std::collections::HashMap<u32, Option<BitVec>>,
    /// Some cell is forced: generated stores test this first.
    pub any_forced: bool,
    /// The value the drivers of a `forceable` cell last wrote while it is forced (V3Force's
    /// `__VforceRd`): a release puts it back ([`Self::force_ctl`]).
    shadow: std::collections::HashMap<u32, BitVec>,
    /// Coroutine threads (forks and waiting tasks), see `coro.rs`.
    pub(crate) co: super::coro::Coro,
    /// `--x-initial-edge`: every trigger fires once at initialisation.
    pub x_initial_edge: bool,
    /// `--legacy-change-init`: see [`Kernel::fire_initial_changes`].
    pub change_init: bool,
    /// Pending `unique`/`priority` violation reports (LRM 12.5.3.1): (process, file, line, text).
    /// A process that resumes drops its own; the rest mature at the end of the time step.
    viol: Vec<(u32, String, i32, &'static str)>,
    cur_tid: u32,
    /// Matures the static units' pending reports (set by the generated static evaluation).
    pub mature_viol: Option<fn(&mut Kernel<W>)>,
    /// `CARC_IMMEDIATE_UNIQUE=1`: report a no-match at once (the pre-LRM behaviour, Verilator's).
    pub immediate_unique: bool,
    /// `CARC_NO_ELEM_NOTIFY=1`: whole-array notifications for dynamic array stores.
    pub no_elem_notify: bool,
    /// The lone-toggle step rule is on (`CARC_NO_TICKSTEP` unset), see [`Kernel::lone_tick`].
    tick_step: bool,
    /// Steps that took the lone-toggle path (`CARC_RT_STATS`).
    pub tick_steps: u64,
    /// While a lone toggle runs: its typed non-blocking write, if it is the first of the NBA region.
    in_tick: bool,
    tick_slot: Option<(WriteT<W>, u128, i64)>,
    initial_edges_done: bool,
    initial_changes_done: bool,
    /// Persistent threads a real change woke before [`Kernel::fire_initial_changes`] ran: they
    /// already ran at time 0, so the initialisation fire is merged into that run (one trigger,
    /// as Verilator's first act iteration).
    woke_before_init: Vec<u32>,
    /// Lane v9-t0e: `(cell, bit 0)` of the nets that settle to a known constant at time 0 (set by the generated start-up code): an
    /// edge control armed on one sees the z/x -> constant edge once, see [`Kernel::fire_t0_const_edges`].
    pub t0_const: Vec<(u32, u8)>,
    t0_const_done: bool,
    /// Threads a real change woke before [`Kernel::fire_t0_const_edges`] ran: they ran already.
    woke_before_t0: Vec<u32>,
}

/// Runs `f` when the process exits (measurement dumps of generated code: `CARC_PROF_CL`,
/// `CARC_PROF_WAKE`, `CARC_PROF_UNITS`). A plain Rust function, so the generated crate splitter
/// does not pin the dumping code to the binary crate the way an `extern "C"` callback is.
pub fn at_exit(f: fn()) {
    use std::sync::Mutex;
    static CBS: Mutex<Vec<fn()>> = Mutex::new(Vec::new());
    extern "C" fn run_all() {
        let v: Vec<fn()> = CBS.lock().map(|g| g.clone()).unwrap_or_default();
        for f in v {
            f();
        }
    }
    let first = {
        let mut g = CBS.lock().unwrap_or_else(|e| e.into_inner());
        g.push(f);
        g.len() == 1
    };
    if first {
        // SAFETY: `run_all` is a plain `extern "C" fn()`.
        unsafe { libc::atexit(run_all) };
    }
}

/// One event of the diagnostic trace (`CARC_RT_STEPLOG`).
enum DEv {
    Run(u32),
    Comb(Vec<u32>),
    Eval(Vec<u32>),
    Nba(usize),
}

/// `CARC_RT_STEPLOG=from[:n]`: per time step counters for every step, and the event sequence of
/// the `n` steps from tick `from` on (what ran, in which order, which stores dirtied the static
/// part, which cell notification woke which thread); then the run ends. Diagnostic only.
#[derive(Default)]
struct Diag {
    from: u64,
    n: u32,
    done: u32,
    t: u64,
    began: bool,
    seq: Vec<DEv>,
    runs: std::collections::HashMap<u32, u64>,
    wakes: std::collections::HashMap<(u32, u32), u64>,
    cur_cell: u32,
    n_run: u64,
    n_comb: u64,
    n_eval: u64,
    n_nba: u64,
}

impl Diag {
    fn from_env() -> Option<Box<Diag>> {
        let v = std::env::var("CARC_RT_STEPLOG").ok()?;
        let mut it = v.split(':');
        let from = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let n = it.next().and_then(|x| x.parse().ok()).unwrap_or(4);
        Some(Box::new(Diag {
            from,
            n,
            ..Default::default()
        }))
    }
}

/// `CARC_RT_PROF=1`: a SIGPROF sampler attributing time to kernel phases and, for generated
/// process bodies, to threads. Only atomics are touched by the handler.
mod prof {
    use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};
    pub static ON: AtomicU8 = AtomicU8::new(0);
    pub static PHASE: AtomicU8 = AtomicU8::new(0);
    pub static CUR: AtomicU32 = AtomicU32::new(0);
    pub const PHASES: [&str; 12] = [
        "kernel",
        "thread-body",
        "notify",
        "nba-write",
        "static-eval",
        "se-inputs",
        "se-notify",
        "se-sample",
        "se-copyin+run",
        "se-commit",
        "se-post",
        "other",
    ];
    pub static PH: [AtomicU32; 12] = [const { AtomicU32::new(0) }; 12];
    pub static TH: [AtomicU32; 1 << 16] = [const { AtomicU32::new(0) }; 1 << 16];
    /// Activations per thread (`CARC_RT_PROF=1`).
    pub static ACT: [AtomicU32; 1 << 16] = [const { AtomicU32::new(0) }; 1 << 16];

    /// `CARC_RT_PC=1`: also histogram the sampled program counter (16-byte buckets, open
    /// addressing); `report` prints the hottest ones for `nm -n` / `addr2line`.
    pub static PC_ON: AtomicU8 = AtomicU8::new(0);
    const PCN: usize = 1 << 16;
    pub static PCK: [std::sync::atomic::AtomicU64; PCN] =
        [const { std::sync::atomic::AtomicU64::new(0) }; PCN];
    pub static PCC: [AtomicU32; PCN] = [const { AtomicU32::new(0) }; PCN];

    extern "C" fn handler(_: libc::c_int, _: *mut libc::siginfo_t, uc: *mut libc::c_void) {
        if PC_ON.load(Relaxed) == 1 && !uc.is_null() {
            // SAFETY: the kernel passes a valid ucontext_t to an SA_SIGINFO handler.
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            {
                let pc = unsafe {
                    (*(uc as *mut libc::ucontext_t)).uc_mcontext.gregs[libc::REG_RIP as usize]
                } as u64
                    >> 4;
                let mut i = (pc.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize % PCN;
                for _ in 0..64 {
                    let k = PCK[i].load(Relaxed);
                    if k == pc + 1
                        || (k == 0 && PCK[i].compare_exchange(0, pc + 1, Relaxed, Relaxed).is_ok())
                        || PCK[i].load(Relaxed) == pc + 1
                    {
                        PCC[i].fetch_add(1, Relaxed);
                        break;
                    }
                    i = (i + 1) % PCN;
                }
            }
        }
        let p = PHASE.load(Relaxed) as usize;
        PH[p.min(11)].fetch_add(1, Relaxed);
        if p == 1 {
            TH[CUR.load(Relaxed) as usize & 0xffff].fetch_add(1, Relaxed);
        }
    }

    pub fn start() {
        if std::env::var_os("CARC_RT_PROF").is_none() || ON.swap(1, Relaxed) == 1 {
            return;
        }
        unsafe {
            PC_ON.store(u8::from(std::env::var_os("CARC_RT_PC").is_some()), Relaxed);
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = handler as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
            libc::sigaction(libc::SIGPROF, &sa, std::ptr::null_mut());
            let it = libc::itimerval {
                it_interval: libc::timeval {
                    tv_sec: 0,
                    tv_usec: 1000,
                },
                it_value: libc::timeval {
                    tv_sec: 0,
                    tv_usec: 1000,
                },
            };
            libc::setitimer(libc::ITIMER_PROF, &it, std::ptr::null_mut());
        }
    }

    #[inline(always)]
    pub fn set(p: u8) {
        PHASE.store(p, Relaxed);
    }

    pub fn report(inst_of: impl Fn(usize) -> u32) {
        if ON.load(Relaxed) == 0 {
            return;
        }
        let total: u32 = PH.iter().map(|x| x.load(Relaxed)).sum();
        eprintln!("CARC_RT_PROF samples={total}");
        for (i, n) in PHASES.iter().enumerate() {
            eprintln!("  phase {n}: {}", PH[i].load(Relaxed));
        }
        if PC_ON.load(Relaxed) == 1 {
            let mut pcs: Vec<(u32, u64)> = (0..PCN)
                .filter(|i| PCK[*i].load(Relaxed) != 0)
                .map(|i| (PCC[i].load(Relaxed), (PCK[i].load(Relaxed) - 1) << 4))
                .collect();
            pcs.sort_by(|a, b| b.cmp(a));
            let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
            let exe = std::fs::read_link("/proc/self/exe").unwrap_or_default();
            let base = maps
                .lines()
                .find(|l| l.ends_with(exe.to_string_lossy().as_ref()))
                .and_then(|l| u64::from_str_radix(l.split('-').next()?, 16).ok())
                .unwrap_or(0);
            eprintln!("  pc-base {base:#x}");
            for (n, pc) in pcs.into_iter().take(70000) {
                eprintln!("  pc {pc:#x}: {n}");
            }
        }
        let mut v: Vec<(u32, usize)> = (0..1 << 16)
            .map(|i| (TH[i].load(Relaxed), i))
            .filter(|x| x.0 > 0)
            .collect();
        v.sort_by(|a, b| b.cmp(a));
        for (n, t) in v.into_iter().take(15) {
            eprintln!(
                "  thread {t} (inst {}): {n} samples, {} activations",
                inst_of(t),
                ACT[t & 0xffff].load(Relaxed)
            );
        }
    }
}

impl<W> Drop for Kernel<W> {
    fn drop(&mut self) {
        prof::report(|t| self.th.get(t).map_or(0, |m| m.inst));
        // `CARC_RT_THDUMP=1` with `CARC_RT_PROF=1`: every thread's run function (offset from the
        // executable's load address, for `nm`), activations and samples
        if prof::ON.load(std::sync::atomic::Ordering::Relaxed) == 1
            && std::env::var_os("CARC_RT_THDUMP").is_some()
        {
            let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
            let exe = std::fs::read_link("/proc/self/exe").unwrap_or_default();
            let base = maps
                .lines()
                .find(|l| l.ends_with(exe.to_string_lossy().as_ref()))
                .and_then(|l| u64::from_str_radix(l.split('-').next()?, 16).ok())
                .unwrap_or(0);
            eprintln!("THD-BASE {base:#x}");
            for (t, m) in self.th.iter().enumerate() {
                let a = prof::ACT[t & 0xffff].load(std::sync::atomic::Ordering::Relaxed);
                let sm = prof::TH[t & 0xffff].load(std::sync::atomic::Ordering::Relaxed);
                eprintln!("THD {t} {:#x} {a} {sm} {}", m.run as usize as u64, m.comb);
            }
        }
        if self.why_on {
            let mut v: Vec<_> = self.why_hist.iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(*x.1));
            for (c, n) in v.iter().take(30) {
                eprintln!(
                    "CARC_RT_WHY evals={n} cause={}",
                    if **c == 0 {
                        "generated(again/ph1/other)".to_string()
                    } else {
                        format!("dirty_in cell {}", **c - 1)
                    }
                );
            }
        }
        if std::env::var_os("CARC_RT_STATS").is_some() {
            let s = &self.stats;
            eprintln!(
                "CARC_RT_STATS threads={} activations={} notifies={} waiters_on_notified={} waiters_sorted={} static_evals={}",
                self.th.len(),
                s[0],
                s[1],
                s[2],
                s[3],
                s[4]
            );
            eprintln!("CARC_RT_STATS tick_steps={}", self.tick_steps);
            super::quad::xs_dump();
            super::quad::xs_attr_dump();
            if !self.cell_stats.is_empty() {
                let mut v: Vec<(usize, [u64; 3])> = self
                    .cell_stats
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, c)| c[0] != 0)
                    .collect();
                v.sort_by_key(|x| std::cmp::Reverse(x.1[1]));
                let total: u64 = v.iter().map(|x| x.1[1]).sum();
                eprintln!(
                    "CARC_RT_STATS cells with notifications {} checks {total}",
                    v.len()
                );
                // cells somebody waits on that never changed (a stuck wait shows up here)
                let idle: Vec<usize> = (0..self.cell_waiters.len())
                    .filter(|c| {
                        !self.cell_waiters[*c].is_empty()
                            && self.cell_stats.get(*c).is_none_or(|s| s[0] == 0)
                    })
                    .collect();
                eprintln!(
                    "CARC_RT_STATS idle cells with waiters {}: {:?}",
                    idle.len(),
                    &idle[..idle.len().min(60)]
                );
                for (c, st) in v.iter().take(40) {
                    eprintln!(
                        "CARC_RT_STATS cell {c} notifies={} checks={} fires={} waiters_now={}",
                        st[0],
                        st[1],
                        st[2],
                        self.cell_waiters[*c].len()
                    );
                }
            }
            if self.counts.iter().any(|c| *c != 0) {
                eprintln!(
                    "CARC_RT_STATS counts comb_steps_run={} run_dirty_passes={} evals_with_fire={} groups_fired={} again_entries={} ph1_entries={} loop_iters={}",
                    self.counts[0],
                    self.counts[1],
                    self.counts[3],
                    self.counts[4],
                    self.counts[5],
                    self.counts[6],
                    self.counts[7]
                );
                eprintln!(
                    "CARC_RT_STATS lm calls={} bit_set={}",
                    self.counts[13], self.counts[14]
                );
                eprintln!(
                    "CARC_RT_STATS counts2 clocked_units_run={} clocked_units_skipped={} commits_changed={} commits_examined={}",
                    self.counts[8], self.counts[9], self.counts[10], self.counts[11]
                );
            }
        }
    }
}

impl<W> Kernel<W> {
    /// A kernel for a design with `ncells` variable cells.
    pub fn new(ctx: Context, ncells: usize) -> Self {
        prof::start();
        Kernel {
            ctx,
            files: super::fileio::Files::new(),
            dumper: None,
            lrm: Default::default(),
            ports: Default::default(),
            lrm_get: Vec::new(),
            ticks: Vec::new(),
            th: Vec::new(),
            waiters: Vec::new(),
            free_waiters: Vec::new(),
            wgen: Vec::new(),
            // One more cell than the model has: the heap cell (`Kernel::heap_cell`).
            cell_waiters: (0..=ncells).map(|_| Vec::new()).collect(),
            heap: ncells as u32,
            active: Fifo::new(),
            comb: LevelQ::new(),
            comb_late: LevelQ::new(),
            inactive: Fifo::new(),
            nba: Fifo::new(),
            observed: Fifo::new(),
            reactive: Fifo::new(),
            prog_started: false,
            prog_dirty: false,
            preponed: Vec::new(),
            postponed: Vec::new(),
            preponed_for: None,
            strobes: Vec::new(),
            monitor: None,
            monitor_off: false,
            timeq: BinaryHeap::new(),
            timeq_seq: 0,
            inertial: std::collections::HashMap::new(),
            status: None,
            fin_entry: false,
            cur: 0,
            running: 0,
            activations: 0,
            stats: [0; 5],
            cell_stats: if std::env::var("CARC_RT_STATS").is_ok_and(|v| v == "cells") {
                vec![[0; 3]; ncells + 1]
            } else {
                Vec::new()
            },
            counts: [0; 16],
            batch_leaders: std::collections::HashMap::new(),
            max_activations: std::env::var("CARC_RT_MAXACT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(50_000_000),
            loop_diag: std::env::var_os("CARC_RT_LOOPDIAG").is_some(),
            gq: Vec::new(),
            defer_notes: false,
            quiet: false,
            pending: Vec::new(),
            loop_hist: std::collections::HashMap::new(),
            finals: Vec::new(),
            time0: Vec::new(),
            x_initial_edge: false,
            change_init: false,
            viol: Vec::new(),
            cur_tid: 0,
            mature_viol: None,
            immediate_unique: std::env::var_os("CARC_IMMEDIATE_UNIQUE").is_some(),
            no_elem_notify: std::env::var_os("CARC_NO_ELEM_NOTIFY").is_some(),
            tick_step: tick_step_on(),
            tick_steps: 0,
            in_tick: false,
            tick_slot: None,
            initial_edges_done: false,
            initial_changes_done: false,
            woke_before_init: Vec::new(),
            t0_const: Vec::new(),
            t0_const_done: false,
            woke_before_t0: Vec::new(),
            static_eval: None,
            static_dirty: false,
            late_static: false,
            static_comb: None,
            comb_dirty: false,
            dirty_vars: Vec::new(),
            dirty_seen: vec![false; ncells],
            why_cur: 0,
            why_hist: std::collections::HashMap::new(),
            why_on: std::env::var_os("CARC_RT_WHY").is_some(),
            diag: Diag::from_env(),
            static_nba: false,
            forced: std::collections::HashMap::new(),
            any_forced: false,
            shadow: std::collections::HashMap::new(),
            co: super::coro::Coro::default(),
        }
    }

    /// Is the whole of `cell` forced? Writes to it are discarded.
    #[inline(always)]
    pub fn force_whole(&self, cell: u32) -> bool {
        self.any_forced && matches!(self.forced.get(&cell), Some(None))
    }

    /// The forced bits of a partly forced `cell`: a write lands and these bits are put back.
    #[inline(always)]
    pub fn force_part(&self, cell: u32) -> Option<BitVec> {
        if !self.any_forced {
            return None;
        }
        self.forced.get(&cell).and_then(|m| m.clone())
    }

    /// A write to the wholly forced `cell` that the force discarded: when the cell is under
    /// `__VforceEn` control its driver value is kept for the release.
    #[inline]
    pub fn force_shadow_put(&mut self, cell: u32, v: BitVec) {
        if let Some(s) = self.shadow.get_mut(&cell) {
            *s = v;
        }
    }

    /// The `__VforceEn` / `__VforceVal` controls of the bit-vector `cell` of width `w` stored in
    /// `cur` changed to `en` (the forced bits) and `val` (their values): force the bits of `en`
    /// to the bits of `val` and release the others, which return to the value the drivers last
    /// wrote (V3Force: `x = (x__VforceRd & ~en) | (x__VforceVal & en)`). Returns whether `cur`
    /// changed.
    ///
    /// `drivers` is the value the drivers of a resolved net give now (a release takes it instead
    /// of the last stored one).
    pub fn force_ctl(
        &mut self,
        cell: u32,
        cur: &mut BitVec,
        en: &BitVec,
        val: &BitVec,
        drivers: Option<BitVec>,
    ) -> bool {
        let w = cur.width();
        let ones = BitVec::ones(w);
        let mask = |s: &Self| match (s.any_forced, s.forced.get(&cell)) {
            (true, Some(None)) => ones.clone(),
            (true, Some(Some(m))) => m.clone(),
            _ => BitVec::zero(w),
        };
        let before = cur.clone();
        let now = mask(self);
        if now.is_zero() {
            // The drivers' value from here on, while forced.
            self.shadow.insert(cell, cur.clone());
        }
        let shadow = drivers
            .or_else(|| self.shadow.get(&cell).cloned())
            .unwrap_or_else(|| cur.clone());
        // Bits that stop being forced take the drivers' value again.
        let freed = now.and_not_mask(en);
        if !freed.is_zero() {
            let region = (freed != now).then_some(freed.clone());
            let _ = self.force_release(cell, region);
            *cur = cur.merge_masked(&shadow, &freed);
        }
        if en.is_zero() {
            self.shadow.remove(&cell);
        } else {
            self.force_mark(cell, (*en != ones).then(|| en.clone()));
            *cur = cur.merge_masked(val, en);
        }
        *cur != before
    }

    /// The store the generator emits for a model that uses `force`, in one call: a wholly forced
    /// `cell` discards `nv` (keeping it as the shadow for a release), a partly forced one gets its forced bits put back, then the waiters
    /// are notified. Generated code spells this out per store (about 450 bytes); with it Caliptra's
    /// force-aware stores are 110 MB smaller.
    #[inline]
    pub fn store_f(&mut self, cell: u32, slot: &mut BitVec, nv: BitVec) {
        if self.force_whole(cell) {
            // Keep the driver's value for the release (`force_shadow_put`).
            self.force_shadow_put(cell, nv);
            return;
        }
        let part = self.force_part(cell);
        if part.is_none() && *slot == nv {
            return; // unchanged: nothing to notify
        }
        let held = part.map(|m| (slot.clone(), m));
        *slot = nv;
        if let Some((h, m)) = &held {
            *slot = slot.merge_masked(h, m);
        }
        if self.watched(cell) {
            self.notify(cell, slot);
        }
    }

    /// The store the generator emits for a plain bit-vector cell: the value is assigned and the
    /// waiters notified only when it changed (a store of the value already held cannot fire any
    /// term, and a waiter subscribed later reads the current value).
    #[inline]
    pub fn store_c(&mut self, cell: u32, slot: &mut BitVec, nv: BitVec) {
        if *slot == nv {
            return;
        }
        *slot = nv;
        if self.watched(cell) {
            self.notify(cell, slot);
        }
    }

    /// [`Kernel::store_c`] for a bit select: `nv` lands at bit `lb` of `slot`.
    #[inline]
    pub fn store_cs(&mut self, cell: u32, slot: &mut BitVec, lb: i64, nv: &BitVec) {
        if slot.sel_eq(lb, nv) {
            return;
        }
        slot.set_slice(lb, nv);
        if self.watched(cell) {
            self.notify(cell, slot);
        }
    }

    /// [`Kernel::store_f`] for a net: a driver's store keeps its per-driver value and re-resolves the
    /// net (`net::drive`), a wholly forced net only keeps the driver's value (`net::drive_only`).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn store_net_f(
        &mut self,
        cell: u32,
        is_driver: bool,
        drivers: &mut Vec<(usize, BitVec)>,
        dr: usize,
        width: u32,
        lb: Option<i64>,
        nv: BitVec,
        res: u8,
        strengths: &super::net::Strengths,
        base: &mut BitVec,
        four_state: bool,
    ) {
        if self.force_whole(cell) {
            if is_driver {
                super::net::drive_only(drivers, dr, width, lb, &nv);
            }
            return;
        }
        let held = self.force_part(cell).map(|m| (base.clone(), m));
        if is_driver {
            super::net::drive(
                drivers, dr, width, lb, &nv, res, strengths, base, four_state,
            );
        } else {
            match lb {
                Some(l) => base.set_slice(l, &nv),
                None => *base = nv,
            }
        }
        if let Some((h, m)) = &held {
            *base = base.merge_masked(h, m);
        }
        if self.watched(cell) {
            self.notify(cell, base);
        }
    }

    /// [`Kernel::store_f`] for a bit select: `nv` lands at bit `lb` of `slot`.
    #[inline]
    pub fn store_fs(&mut self, cell: u32, slot: &mut BitVec, lb: i64, nv: &BitVec) {
        if self.force_whole(cell) {
            return;
        }
        let part = self.force_part(cell);
        if part.is_none() && slot.sel_eq(lb, nv) {
            return; // unchanged: nothing to notify
        }
        let held = part.map(|m| (slot.clone(), m));
        slot.set_slice(lb, nv);
        if let Some((h, m)) = &held {
            *slot = slot.merge_masked(h, m);
        }
        if self.watched(cell) {
            self.notify(cell, slot);
        }
    }

    /// `force` of `cell`: `region` is the selected bits of a bit vector, `None` for anything
    /// else (the whole cell). A whole force stays whole (`sched.rs` `force_loc`).
    pub fn force_mark(&mut self, cell: u32, region: Option<BitVec>) {
        let m = match (region, self.forced.remove(&cell)) {
            (Some(r), Some(Some(m))) => Some(m.or_mask(&r)),
            (Some(_), Some(None)) => None,
            (Some(r), None) => Some(r),
            (None, _) => None,
        };
        self.forced.insert(cell, m);
        self.any_forced = true;
    }

    /// `release` of `cell` (`sched.rs` `release_loc`): `None` when it was not forced;
    /// otherwise `Some(rest)`, the bits still forced (`None`: fully released).
    pub fn force_release(&mut self, cell: u32, region: Option<BitVec>) -> Option<Option<BitVec>> {
        let cur = self.forced.remove(&cell)?;
        let rest = match region {
            Some(r) => {
                let all = BitVec::ones(r.width());
                let rest = cur.unwrap_or(all).and_not_mask(&r);
                (!rest.is_zero()).then_some(rest)
            }
            None => None,
        };
        if let Some(r) = &rest {
            self.forced.insert(cell, Some(r.clone()));
        }
        self.any_forced = !self.forced.is_empty();
        Some(rest)
    }

    /// Create a thread (not yet scheduled).
    pub fn new_thread(&mut self, run: ThreadFn<W>, inst: u32, static_always: bool) -> u32 {
        self.th.push(Thread {
            run,
            inst,
            alive: true,
            queued: false,
            epoch: 0,
            static_always,
            comb: false,
            region: REGION_ACTIVE,
            comb_late: false,
            rearm: false,
            run_gen: 0,
            persist: false,
            no_init: false,
            batch: Vec::new(),
            cont: u32::MAX,
            level: 0,
            prog: u32::MAX,
            suspended: false,
            susp_pending: false,
        });
        (self.th.len() - 1) as u32
    }

    /// The stable identity of a static process (its instance and process index): its RNG seed
    /// derives from it (18.14.1), so both engines draw the same numbers.
    pub fn rng_key(&mut self, tid: u32, key: u64) {
        self.ctx.rng_set_key(tid + 1, key);
    }

    /// Create a combinational thread (see [`Thread::comb`]).
    pub fn new_comb_thread(&mut self, run: ThreadFn<W>, inst: u32) -> u32 {
        let t = self.new_thread(run, inst, false);
        self.th[t as usize].comb = true;
        t
    }

    /// Create an `always_comb` thread that is not statically scheduled (see [`Thread::comb_late`]).
    pub fn new_late_comb_thread(&mut self, run: ThreadFn<W>, inst: u32) -> u32 {
        let t = self.new_comb_thread(run, inst);
        self.th[t as usize].comb_late = true;
        t
    }

    /// Set the depth of a combinational thread (see [`Thread::level`]); 0 when unknown.
    pub fn set_level(&mut self, tid: u32, level: u32) {
        self.th[tid as usize].level = level;
    }

    /// Queue a runnable thread in the region its kind runs in.
    fn push_run(&mut self, tid: u32) {
        let m = &self.th[tid as usize];
        let it = Item::Run(tid, m.run_gen);
        match m.region {
            REGION_OBSERVED => self.observed.push_back(it),
            REGION_REACTIVE => self.reactive.push_back(it),
            _ if m.comb_late => self.comb_late.push(m.level, it),
            _ if m.comb => self.comb.push(m.level, it),
            _ => self.active.push_back(it),
        }
    }

    /// Move a thread to the Observed or Reactive region (`carc-interp` `next_observed` and the
    /// reactive flag of `spawn`).
    pub fn set_region(&mut self, tid: u32, region: u8) {
        self.th[tid as usize].region = region;
    }

    /// Make `tid` the `initial` procedure of program instance `inst`: it runs in the Reactive
    /// region, and its end (with its descendants') ends the run (LRM 24.3, 24.7).
    pub fn set_program(&mut self, tid: u32, inst: u32) {
        let m = &mut self.th[tid as usize];
        m.region = REGION_REACTIVE;
        m.prog = inst;
        self.prog_started = true;
    }

    /// Register a Preponed process (run synchronously at the start of every time step, before
    /// any event of the step is released).
    pub fn new_preponed(&mut self, run: ThreadFn<W>, inst: u32) {
        let t = self.new_thread(run, inst, false);
        self.preponed.push(t);
    }

    /// Register a Postponed process (run synchronously at the end of every time step).
    pub fn new_postponed(&mut self, run: ThreadFn<W>, inst: u32) {
        let t = self.new_thread(run, inst, false);
        self.postponed.push(t);
    }

    fn run_sync(&mut self, w: &mut W, tid: u32) {
        self.flush_guards(w);
        let (f, inst) = {
            let m = &self.th[tid as usize];
            (m.run, m.inst)
        };
        let prev = self.ctx.rng_enter(tid + 1);
        f(w, self, Tc { tid, inst });
        self.flush_guards(w);
        self.ctx.cur_rng = prev;
    }

    /// The Preponed region of the time step `ctx.time`, once per step (`drive.rs`
    /// `ensure_preponed`). Zero cost when no process is Preponed.
    pub fn run_preponed(&mut self, w: &mut W) {
        self.flush_guards(w);
        if self.preponed_for == Some(self.ctx.time) {
            return;
        }
        self.preponed_for = Some(self.ctx.time);
        self.activations = 0;
        if self.diag.is_some() {
            self.diag_step();
        }
        for i in 0..self.preponed.len() {
            let t = self.preponed[i];
            self.run_sync(w, t);
        }
    }

    /// `$strobe`: print once at the end of the time step (the Postponed region).
    pub fn strobe(&mut self, f: WriteFn<W>) {
        self.strobes.push(f);
    }

    /// `$monitor`: replaces the previous one; prints at the end of every time step in which the
    /// rendered line changed.
    pub fn monitor(&mut self, render: MonitorFn<W>, fd: Option<u64>, uses_time: bool) {
        self.monitor = Some(Monitor {
            render,
            fd,
            last: None,
            uses_time,
        });
    }

    /// `$monitoron`.
    pub fn monitor_on(&mut self) {
        self.monitor_off = false;
        if let Some(m) = self.monitor.as_mut() {
            m.last = None;
        }
    }

    /// `$monitoroff`.
    pub fn monitor_off(&mut self) {
        self.monitor_off = true;
    }

    /// Print to a `$fdisplay` descriptor (`None`: stdout; otherwise a file or multichannel
    /// descriptor, 21.3.1).
    pub fn emit(&mut self, fd: Option<u64>, s: &[u8]) {
        let Some(fd) = fd else {
            self.ctx.print(s);
            return;
        };
        let (out, err) = self.files.route(fd as u32, s);
        if out {
            self.ctx.print(s);
        }
        if err {
            self.ctx.flush();
            let _ = std::io::Write::write_all(&mut std::io::stderr(), s);
        }
    }

    /// The Postponed region: `$strobe`s, then `$monitor`, then Postponed processes, then the
    /// regions they woke (`sched.rs` `postponed`/`run_postponed_procs`). Zero cost when unused.
    /// Queue a `unique`/`priority` violation of the running process (reported when the time step
    /// ends unless the process resumes first).
    pub fn pend_viol(&mut self, file: &str, line: i32, msg: &'static str) {
        if self.immediate_unique {
            self.ctx
                .warn(super::super::context::FileLine::new(file, line), msg);
        } else {
            self.viol.push((self.cur_tid, file.to_string(), line, msg));
        }
    }

    /// A pending report of a static unit, handed over when the time step ends.
    pub fn add_matured(&mut self, file: &str, line: i32, msg: &'static str) {
        self.viol.push((u32::MAX, file.to_string(), line, msg));
    }

    /// The Observed region: every pending violation report matures.
    fn mature(&mut self) {
        if let Some(f) = self.mature_viol {
            f(self);
        }
        // runs at every time step and almost never has anything to report
        if self.viol.is_empty() {
            return;
        }
        // reported in source order (stable), whatever order the processes ran in
        let mut v = std::mem::take(&mut self.viol);
        v.sort_by(|a, b| (&a.1, a.2).cmp(&(&b.1, b.2)));
        for (_, f, l, m) in v {
            self.ctx
                .warn(super::super::context::FileLine::new(&f, l), m);
        }
    }

    pub fn postponed(&mut self, w: &mut W) {
        self.flush_guards(w);
        self.mature();
        if self.strobes.is_empty() && self.monitor.is_none() && self.postponed.is_empty() {
            return;
        }
        if matches!(self.status, Some(Exit::Error(_))) {
            return;
        }
        for f in std::mem::take(&mut self.strobes) {
            f(w, self);
            self.flush_guards(w);
        }
        if !self.monitor_off
            && let Some(mut m) = self.monitor.take()
        {
            // the change key is the line rendered at time 0, so time alone never triggers
            let key = if m.uses_time {
                let t = std::mem::replace(&mut self.ctx.time, 0);
                let k = (m.render)(w, self);
                self.ctx.time = t;
                k
            } else {
                Vec::new()
            };
            let mut line = (m.render)(w, self);
            let key = if m.uses_time { key } else { line.clone() };
            if m.last.as_ref() != Some(&key) {
                m.last = Some(key);
                line.push(b'\n');
                self.emit(m.fd, &line);
            }
            // A `$monitor` issued by the render itself cannot happen; keep the old one.
            self.monitor = Some(m);
        }
        if !self.postponed.is_empty() {
            for i in 0..self.postponed.len() {
                let t = self.postponed[i];
                self.run_sync(w, t);
            }
            self.settle(w);
        }
    }

    /// `$dumpvars`: the first call opens the dumper on the file `$dumpfile` named, in `format`
    /// (`_traceDumpOpen`; later calls and the level and scope arguments are ignored, as
    /// Verilator ignores them). With no `$dumpfile` before it nothing is opened and a warning
    /// is printed (`VerilatedContext::dumpfileCheck`).
    pub fn dump_vars(
        &mut self,
        table: &'static super::trace::Table<W>,
        format: super::trace::Format,
    ) where
        W: 'static,
    {
        let Some(path) = self.ctx.dump_open_request() else {
            return;
        };
        let (unit, prec) = (self.ctx.time_unit, self.ctx.time_precision);
        match super::trace::Dumper::open(table, format, &path, unit, prec) {
            Ok(d) => self.dumper = Some(Box::new(d)),
            Err(e) => {
                let msg = format!("%Error: Cannot open {path}: {e}\n");
                eprint!("{msg}");
            }
        }
    }

    /// `$dumpvars(levels, targets)` of IEEE 1800-2023 21.7.1.2 (no `--trace*`): the first call
    /// opens the file; the values are written at the end of the time step.
    pub fn lrm_vars(&mut self, table: &super::trace::LrmTable<W>, levels: u32, targets: &[&str]) {
        if self.lrm_get.is_empty() {
            self.lrm_get = table.get.clone();
        }
        let targets = targets.iter().map(|s| (*s).to_string()).collect();
        self.lrm
            .vars(&mut self.ctx, || table.items.clone(), levels, targets);
    }

    /// `$dumpports(targets, file)` of IEEE 1800-2023 21.7.3.1 (`targets` empty: the instance of
    /// the call, `scope`): opens the extended VCD `file` (empty: `dumpports.vcd`).
    pub fn ports_open(
        &mut self,
        table: &super::trace::LrmTable<W>,
        targets: &[&str],
        scope: &str,
        file: &str,
    ) {
        if self.lrm_get.is_empty() {
            self.lrm_get = table.get.clone();
        }
        let targets: Vec<String> = if targets.is_empty() {
            vec![scope.to_string()]
        } else {
            targets.iter().map(|s| (*s).to_string()).collect()
        };
        self.ports
            .ports(&mut self.ctx, &table.items, &targets, file);
    }

    /// `$dumpportsoff`, `$dumpportson`, `$dumpportsall`, `$dumpportslimit`, `$dumpportsflush`.
    pub fn ports_ctl(&mut self, op: crate::lrm_dump::PortsOp, file: Option<&str>) {
        self.ports.ctl(op, file);
    }

    /// `$dumpoff`, `$dumpon`, `$dumpall`, `$dumplimit`, `$dumpflush` (21.7.1.3 to 21.7.1.6).
    pub fn lrm_ctl(&mut self, r: carcilator_trace::lrm::Req) {
        self.lrm.ctl(r);
    }

    /// The end of an `eval` (`eval_end_step`): dump the model at the current time when a
    /// `$dumpvars` opened the dumper.
    #[inline]
    pub fn end_step(&mut self, w: &W) {
        if let Some(d) = &mut self.dumper {
            d.dump(w, self.ctx.time);
        }
        if self.lrm.active() {
            let get = &self.lrm_get;
            self.lrm.step(self.ctx.time, &mut |i, s| (get[i])(w, s));
        }
        if self.ports.active() {
            let get = &self.lrm_get;
            self.ports.step(self.ctx.time, &mut |i, s| (get[i])(w, s));
        }
    }

    /// Close the dumper (`_traceDumpClose`, when the model is destroyed).
    pub fn dump_close(&mut self) {
        self.dumper = None;
        self.lrm.close();
        self.ports.close(self.ctx.time);
    }

    /// Register a `final` block.
    pub fn new_final(&mut self, run: ThreadFn<W>, inst: u32) {
        let t = self.new_thread(run, inst, false);
        self.th[t as usize].alive = false;
        self.finals.push(t);
    }

    /// `wake`: schedule a thread in the Active region unless dead or already queued.
    pub fn wake(&mut self, tid: u32) {
        let m = &mut self.th[tid as usize];
        if !m.alive || m.queued {
            return;
        }
        m.queued = true;
        if let Some(d) = self.diag.as_mut()
            && d.began
        {
            let c = d.cur_cell;
            *d.wakes.entry((c, tid)).or_insert(0) += 1;
        }
        self.push_run(tid);
    }

    /// Wake a parent whose `join`/`join_any` a finishing child satisfied. Verilator resumes the
    /// joining parent inline, before the sibling threads of the same trigger run, so an active
    /// thread goes to the front of the queue (`carc-interp` `wake_joined`).
    pub(crate) fn wake_joined(&mut self, tid: u32) {
        let m = &mut self.th[tid as usize];
        if m.alive && !m.queued && m.region == REGION_ACTIVE && !m.comb && !m.comb_late {
            m.queued = true;
            let it = Item::Run(tid, m.run_gen);
            self.active.push_front(it);
        } else {
            self.wake(tid);
        }
    }

    /// A thread finished for good (`initial`, `final`).
    pub fn end(&mut self, tid: u32) {
        self.th[tid as usize].alive = false;
        self.prog_dirty |= self.th[tid as usize].prog != u32::MAX;
        self.proc_ended(tid);
    }

    /// `subscribe`: the thread waits for any of `terms`.
    pub fn subscribe(&mut self, tid: u32, terms: Terms) {
        let m = &mut self.th[tid as usize];
        m.epoch += 1;
        let epoch = m.epoch;
        let wid = self.free_waiters.pop().unwrap_or(self.waiters.len() as u32);
        if wid as usize >= self.wgen.len() {
            self.wgen.resize(wid as usize + 1, 0);
        }
        let wver = self.wgen[wid as usize];
        let key = Self::wkey(&self.th, tid);
        let mut done: smallvec::SmallVec<[u32; 4]> = smallvec::SmallVec::new();
        for t in &terms {
            if done.contains(&t.cell) {
                continue;
            }
            done.push(t.cell);
            let mut e = Ent::new(key, wid, wver);
            // a value filter only for a waiter with exactly one term on the cell
            if terms.iter().filter(|u| u.cell == t.cell).count() == 1 && t.lval.is_none() {
                if t.fast && t.steps.is_none() && t.get.is_none() {
                    e.kind = 1;
                    e.a = t.lv as u64;
                    e.b = (t.lv >> 64) as u64;
                } else if t.n4
                    && t.steps.is_none()
                    && t.get.is_none()
                    && (0..=127).contains(&t.lsb)
                    && t.nw <= 64
                {
                    e.kind = 2;
                    e.lsb = if t.width == 0 { 0 } else { t.lsb as u8 };
                    e.nw = t.nw as u8;
                    e.a = t.lv as u64;
                    e.b = t.lu;
                    if t.width == 0 && t.guard.is_none() && !t.ev && t.lsb == 0 && edge_filter_on()
                    {
                        e.edge = match t.edge {
                            Edge::Pos => 1,
                            Edge::Neg => 2,
                            Edge::Change => 0,
                        };
                    }
                }
            }
            // one element of an array variable (`always @*` reading `a[3]`)
            if e.kind == 0
                && terms.iter().filter(|u| u.cell == t.cell).count() == 1
                && t.lval.is_none()
                && let Some([Step::Elem(i)]) = t.steps.as_deref()
                && t.get.is_none()
                && t.last.width() <= 128
                && !t.last.has_unknown()
                && u32::try_from(*i).is_ok()
            {
                let p = t.last.val_plane();
                e.kind = 3;
                e.idx = *i as u32;
                e.a = p[0];
                e.b = p.get(1).copied().unwrap_or(0);
            }
            let wg = &self.wgen;
            let l = &mut self.cell_waiters[t.cell as usize];
            let pos = l.partition_point(|x| x.key < key);
            // The thread's own entry of an earlier, vacated waiter (every re-arming thread leaves
            // one) is overwritten in place: inserting would shift the whole list.
            if pos < l.len() && l[pos].key == key && wg[l[pos].wid as usize] != l[pos].wver {
                l[pos] = e;
            } else {
                l.insert(pos, e);
            }
        }
        let wt = Waiter {
            thread: tid,
            epoch,
            terms,
        };
        if (wid as usize) < self.waiters.len() {
            self.waiters[wid as usize] = Some(wt);
        } else {
            self.waiters.push(Some(wt));
        }
    }

    /// The waiter in slot `wid` is gone: its entries are stale from now on.
    fn vacate(&mut self, wid: u32) {
        self.waiters[wid as usize] = None;
        self.wgen[wid as usize] = self.wgen[wid as usize].wrapping_add(1);
    }

    /// The thread's `always @(list)` has a timing control in its body (a `#` delay, also an intra-assignment
    /// delay of a non-blocking write): Verilator makes it a coroutine whose leading event control is a plain
    /// wait, so `--legacy-change-init` does not fire it at initialisation.
    pub fn no_init_fire(&mut self, tid: u32) {
        self.th[tid as usize].no_init = true;
    }

    /// Has the thread a persistent subscription (see [`Thread::persist`])?
    #[inline(always)]
    pub fn persisted(&self, tid: u32) -> bool {
        self.th[tid as usize].persist
    }

    /// `subscribe` for a combinational process, once: the waiter then stays subscribed across
    /// runs. A store the thread itself makes to a cell it waits on does not wake it (as the
    /// subscription made at the end of a run, which the thread's own stores precede, did not),
    /// and the terms' remembered values follow every change, so a later change is compared with
    /// the value the thread last saw, exactly as a subscription made after the run would.
    pub fn subscribe_persistent(&mut self, tid: u32, terms: Terms) {
        self.th[tid as usize].persist = true;
        self.subscribe(tid, terms);
    }

    /// A run-to-completion `always @(list)` with a persistent waiter joins the batch of the
    /// processes that named the same `key` (identical event terms and region). The newest process
    /// is the leader and arms the one waiter (`true`); the earlier leader's waiter is retired and
    /// it, with the earlier members, runs right after the leader in the same activation. Static
    /// `always` threads wake in descending creation order (`wkey`), which is the order the batch
    /// runs in. Hundreds of concurrent assertions on one clock cost one wake instead of one each.
    /// `CARC_NO_BATCH=1` = every process keeps its own waiter.
    pub fn batch_join(&mut self, key: u64, tid: u32) -> bool {
        if std::env::var_os("CARC_NO_BATCH").is_some() || !self.th[tid as usize].static_always {
            return true;
        }
        if let Some(old) = self.batch_leaders.insert(key, tid) {
            let mut members = std::mem::take(&mut self.th[old as usize].batch);
            members.push(old);
            self.th[tid as usize].batch = members;
            // the old leader's waiter is stale from now on (swept at the next notification)
            self.th[old as usize].epoch += 1;
        }
        true
    }

    fn run_batch(&mut self, w: &mut W, leader: u32) {
        let members = std::mem::take(&mut self.th[leader as usize].batch);
        for &m in members.iter().rev() {
            self.run_thread(w, m);
        }
        self.th[leader as usize].batch = members;
    }

    /// `subscribe` for a static `always @(list)` whose list could not be evaluated yet (a null
    /// class handle): when any of `terms` fires, the thread is woken only to arm itself again
    /// ([`Kernel::take_rearm`]), not to run its body.
    pub fn subscribe_rearm(&mut self, tid: u32, terms: Terms) {
        self.th[tid as usize].rearm = true;
        self.subscribe(tid, terms);
    }

    /// Was the thread woken by a [`Kernel::subscribe_rearm`] subscription? Clears the mark.
    #[inline]
    pub fn take_rearm(&mut self, tid: u32) -> bool {
        std::mem::take(&mut self.th[tid as usize].rearm)
    }

    /// Re-arm a static `always @(list)` that ran to completion. `snap` holds the terms' values at
    /// the start of the activation: if the body itself changed what a term watches, the thread
    /// fires again at once (`carc-interp` `arm_explicit`, which checks the new waiter against the
    /// snapshot), instead of subscribing.
    pub fn rearm(&mut self, tid: u32, terms: Terms, snap: Terms) {
        if terms.len() == snap.len() && terms.iter().zip(snap.iter()).any(|(c, s)| term_hit(s, c)) {
            self.th[tid as usize].epoch += 1;
            self.wake(tid);
        } else {
            self.subscribe(tid, terms);
        }
    }

    /// The cell that stands for every class field and other heap location (`carc-interp`'s
    /// `heap_cell`): a store to the heap calls [`Kernel::notify_heap`].
    pub fn heap_cell(&self) -> u32 {
        self.heap
    }

    /// A heap location was stored to: re-read every watched heap term.
    pub fn notify_heap(&mut self) {
        if !self.cell_waiters[self.heap as usize].is_empty() {
            self.notify_now(self.heap, Now::Val(&Value::Void));
        }
    }

    /// Does anything wait on this cell? (Generated stores skip `notify` when not.)
    #[inline(always)]
    pub fn watched(&self, cell: u32) -> bool {
        !self.cell_waiters[cell as usize].is_empty()
    }

    /// A store changed `cell` (now `now`): wake the threads whose terms fire.
    pub fn notify(&mut self, cell: u32, now: &BitVec) {
        self.notify_now(cell, Now::Big(now));
    }

    /// [`Kernel::notify`] for a four-state variable of `width` (1 to 64) bits held as one packed
    /// two-plane field (value plane below, unknown plane above): no `BitVec` is built unless the
    /// value has an unknown bit (a value without one is told as the two-state value it is).
    #[inline]
    pub fn notify_q(&mut self, cell: u32, width: u32, packed: u128) {
        if (packed >> width) == 0 {
            self.notify_now(cell, Now::Small(width, packed));
        } else {
            let m = (1u128 << width) - 1;
            let b = super::quad::Q::new(width, packed & m, packed >> width).to_bv();
            self.notify_now(cell, Now::Big(&b));
        }
    }

    /// [`Kernel::notify`] for a variable that is not a bit vector (the whole new value).
    pub fn notify_val(&mut self, cell: u32, now: &Value) {
        self.notify_now(cell, Now::Val(now));
    }

    /// [`Kernel::notify`] for a two-state wide variable held as the words `now` (`width` bits).
    #[inline]
    pub fn notify_words(&mut self, cell: u32, width: u32, now: &[u64]) {
        self.notify_now(cell, Now::Words(width, now));
    }

    /// [`Kernel::notify`] for a two-state variable of `width` (at most 128) bits: no `BitVec`
    /// is built unless a waiter needs one.
    #[inline]
    pub fn notify_u(&mut self, cell: u32, width: u32, now: u128) {
        self.notify_now(cell, Now::Small(width, now));
    }

    /// Element `idx` of the natively held unpacked array `cell` changed to `now` (a two-state value
    /// of `width` bits): wakes the waiters whose terms watch that element or the whole array. Call
    /// it for changes only.
    #[inline]
    pub fn notify_elem(&mut self, cell: u32, idx: u32, width: u32, now: u128) {
        self.notify_now(cell, Now::Elem(idx, width, now));
    }

    /// Element `idx` of the dynamically held array `cell` (a `Vec<BitVec>`) changed: waiters on
    /// the whole array or on that element are told without cloning the array, unless a waiter
    /// watches it some other way (then the whole value is notified, as before).
    pub fn notify_arr_elem(
        &mut self,
        cell: u32,
        idx: usize,
        elem: &BitVec,
        whole: &dyn Fn() -> Value,
    ) {
        let simple = !self.no_elem_notify
            && self.cell_waiters[cell as usize].iter().all(|e| {
                if self.wgen[e.wid as usize] != e.wver {
                    return true;
                }
                self.waiters[e.wid as usize].as_ref().is_none_or(|w| {
                    w.terms.iter().filter(|t| t.cell == cell).all(|t| {
                        t.get.is_none()
                            && match &t.steps {
                                None => matches!(&t.lval, Some(Value::Array(a)) if idx < a.len()),
                                Some(st) => matches!(st.as_slice(), [Step::Elem(_)]),
                            }
                    })
                })
            });
        if simple {
            self.notify_now(cell, Now::ElemBig(idx as u32, elem));
        } else {
            let v = whole();
            self.notify_now(cell, Now::Val(&v));
        }
    }

    /// [`Kernel::notify_elem`] for an element of more than 128 bits.
    #[inline]
    pub fn notify_elem_big(&mut self, cell: u32, idx: u32, now: &BitVec) {
        self.notify_now(cell, Now::ElemBig(idx, now));
    }

    /// A net the time-0 settle moved from `pre` to `post` before any waiter existed: the waiters
    /// that subscribed since (with `post`) are taken back to `pre` and then told the change, so an
    /// edge of the settle fires them as it fires Verilator's triggers, whose previous values are
    /// initialised ahead of the settle (`V3SenExprBuilder.h` `m_inits`).
    pub fn replay_change(&mut self, cell: u32, width: u32, pre: u128, post: u128) {
        self.quiet = true;
        self.notify_u(cell, width, pre);
        self.quiet = false;
        self.notify_u(cell, width, post);
    }

    /// [`Kernel::replay_change`] for a variable of any width.
    pub fn replay_change_bv(&mut self, cell: u32, pre: &BitVec, post: &BitVec) {
        self.quiet = true;
        self.notify(cell, pre);
        self.quiet = false;
        self.notify(cell, post);
    }

    fn notify_now(&mut self, cell: u32, now: Now<'_>) {
        if self.defer_notes {
            // A comb process that stores into a wide variable many times (a loop of part
            // selects) updates its pending value in place instead of building a `BitVec` of the
            // whole variable per store.
            if let Now::Words(w, ws) = now
                && let Some(e) = self.pending.iter_mut().find(|e| e.0 == cell)
                && let Pending::Big(b) = &mut e.1
                && b.width() == w
                && ws.len() == (w as usize).div_ceil(64)
            {
                for (i, x) in ws.iter().enumerate() {
                    b.set_limb(i, *x, 0);
                }
                return;
            }
            let p = match now {
                Now::Big(b) => Pending::Big(b.clone()),
                Now::Val(v) => Pending::Val(v.clone()),
                Now::Small(w, v) => Pending::Small(w, v),
                Now::Words(w, ws) => {
                    Pending::Big(BitVec::from_planes(w, ws, &vec![0u64; ws.len()]))
                }
                Now::Elem(i, w, v) => Pending::Elem(i, w, v),
                Now::ElemBig(i, b) => Pending::ElemBig(i, b.clone()),
            };
            let same = |e: &(u32, Pending)| match (&e.1, &p) {
                (
                    Pending::Elem(a, ..) | Pending::ElemBig(a, _),
                    Pending::Elem(b, ..) | Pending::ElemBig(b, _),
                ) => e.0 == cell && a == b,
                (Pending::Elem(..) | Pending::ElemBig(..), _)
                | (_, Pending::Elem(..) | Pending::ElemBig(..)) => false,
                _ => e.0 == cell,
            };
            match self.pending.iter_mut().find(|e| same(e)) {
                Some(e) => e.1 = p,
                None => self.pending.push((cell, p)),
            }
            return;
        }
        let prev = prof::PHASE.load(std::sync::atomic::Ordering::Relaxed);
        prof::set(2);
        self.notify_now_inner(cell, now);
        prof::set(prev);
    }

    fn notify_now_inner(&mut self, cell: u32, now: Now<'_>) {
        self.stats[1] += 1;
        if let Some(d) = self.diag.as_mut() {
            d.cur_cell = cell;
        }
        self.stats[2] += self.cell_waiters[cell as usize].len() as u64;
        let n = self.cell_waiters[cell as usize].len();
        if !self.cell_stats.is_empty() {
            let c = &mut self.cell_stats[cell as usize];
            c[0] += 1;
            c[1] += n as u64;
        }
        if n > 1 {
            self.stats[3] += n as u64;
        }
        // Resumed coroutines first, in creation order, then the statically triggered
        // `always @(...)` blocks, last-defined first (the order the list is kept in). Checking
        // a waiter only wakes threads, so the list is not modified while it is walked.
        let mut stale = 0usize;
        for i in 0..n {
            let e = self.cell_waiters[cell as usize][i];
            if self.wgen[e.wid as usize] != e.wver {
                stale += 1;
                continue;
            }
            // The waiter's only term is a plain comparison: when the new value leaves what it
            // watches as it was, the waiter has nothing to do and is not looked at.
            let mut refresh: Option<(u64, u64)> = None;
            match (e.kind, now) {
                (1, Now::Small(_, v)) => {
                    if v == e.lv() {
                        continue;
                    }
                    refresh = Some((v as u64, (v >> 64) as u64));
                }
                (1, Now::Words(_, ws)) => {
                    let v = u128::from(ws[0]) | ws.get(1).map_or(0, |h| u128::from(*h) << 64);
                    if v == e.lv() {
                        continue;
                    }
                    refresh = Some((v as u64, (v >> 64) as u64));
                }
                (1, Now::Big(b)) => {
                    let p = b.val_plane();
                    let v = u128::from(p[0]) | p.get(1).map_or(0, |h| u128::from(*h) << 64);
                    if v == e.lv() {
                        continue;
                    }
                    refresh = Some((v as u64, (v >> 64) as u64));
                }
                (2, _) => {
                    let w = u64::from(e.nw);
                    let lsb = usize::from(e.lsb);
                    let got = match now {
                        Now::Big(b) if lsb as u64 + w <= u64::from(b.width()) => Some((
                            plane_bits(b.val_plane(), lsb, u32::from(e.nw)),
                            plane_bits(b.unk_plane(), lsb, u32::from(e.nw)),
                        )),
                        Now::Words(sw, ws) if lsb as u64 + w <= u64::from(sw) => {
                            Some((plane_bits(ws, lsb, u32::from(e.nw)), 0))
                        }
                        Now::Small(sw, v) if lsb as u64 + w <= u64::from(sw) => {
                            let m = if e.nw >= 64 {
                                u64::MAX
                            } else {
                                (1u64 << e.nw) - 1
                            };
                            Some((((v >> lsb) as u64) & m, 0))
                        }
                        _ => None,
                    };
                    if let Some((nv, nu)) = got {
                        if (nv, nu) == (e.a, e.b) {
                            continue;
                        }
                        if e.edge != 0 {
                            let (o, n) = (plane_bit0(e.a, e.b), plane_bit0(nv, nu));
                            let hit = if e.edge == 1 {
                                (o == Bit::Zero && n != Bit::Zero)
                                    || (n == Bit::One && o != Bit::One)
                            } else {
                                (o == Bit::One && n != Bit::One)
                                    || (n == Bit::Zero && o != Bit::Zero)
                            };
                            if !hit {
                                // not its edge: the entry takes the value, the waiter is not looked at
                                let ent = &mut self.cell_waiters[cell as usize][i];
                                ent.a = nv;
                                ent.b = nu;
                                continue;
                            }
                        }
                        refresh = Some((nv, nu));
                    }
                }
                (3, Now::Elem(i, _, v)) => {
                    if i != e.idx {
                        continue;
                    }
                    if v == e.lv() {
                        continue;
                    }
                    refresh = Some((v as u64, (v >> 64) as u64));
                }
                (3, Now::Val(Value::Array(arr))) => match arr.get(e.idx as usize) {
                    // out of range: the term sees no change (`peek_steps` is `None`)
                    None => continue,
                    Some(Value::Bits(cur)) if cur.width() <= 128 && !cur.has_unknown() => {
                        let p = cur.val_plane();
                        let x = (p[0], p.get(1).copied().unwrap_or(0));
                        if x == (e.a, e.b) {
                            continue;
                        }
                        refresh = Some(x);
                    }
                    // unknown bits or another shape: the waiter's own comparison from now on
                    _ => self.cell_waiters[cell as usize][i].kind = 0,
                },
                _ => {}
            }
            if e.edge != 0 {
                self.sync_term(e.wid, cell, e.a, e.b);
            }
            if self.check_waiter(e.wid, cell, now) {
                stale += 1;
            } else if let Some((a, b)) = refresh {
                // the term took the new value (`check_waiter` keeps its own copy the same way)
                let ent = &mut self.cell_waiters[cell as usize][i];
                ent.a = a;
                ent.b = b;
            }
        }
        // Stale entries stay (a re-arming thread overwrites its own) until they are half the list;
        // a list of nothing else is emptied at once, so that the cell reads as unwatched.
        if stale * 2 >= n && stale > 0 {
            self.sweep(cell);
        }
    }

    /// The terms of the waiter in slot `wid` on `cell` take the value `(a, b)` the list entry holds (see [`Ent::edge`]).
    fn sync_term(&mut self, wid: u32, cell: u32, a: u64, b: u64) {
        if edge_nosync() {
            return;
        }
        if let Some(w) = self.waiters[wid as usize].as_mut() {
            for t in &mut w.terms {
                if t.cell == cell && t.n4 {
                    t.lv = u128::from(a);
                    t.lu = b;
                }
            }
        }
    }

    /// Notification order key of the waiter of thread `tid`.
    fn wkey(th: &[Thread<W>], tid: u32) -> u64 {
        if th[tid as usize].static_always {
            (1u64 << 32) | u64::from(u32::MAX - tid)
        } else {
            u64::from(tid)
        }
    }

    /// Drop the entries of vacated waiters from a cell's list.
    fn sweep(&mut self, cell: u32) {
        let wg = &self.wgen;
        self.cell_waiters[cell as usize].retain(|e| wg[e.wid as usize] == e.wver);
    }

    /// Is an `iff` guard waiting for [`Kernel::flush_guards`]?
    #[inline(always)]
    pub fn gpend(&self) -> bool {
        !self.gq.is_empty()
    }

    /// Evaluate the `iff` guards the stores since the last call made due, against the model state
    /// as it is now, and fire the waiters whose guard holds. The generated code calls it right
    /// after a store (the guard sees the values as of the event, at statement granularity) and
    /// the kernel after every piece of generated code it runs; the caller's own `w` is the
    /// guard's, so nothing else is borrowed while it runs.
    #[inline]
    pub fn flush_guards(&mut self, w: &mut W) {
        if !self.gq.is_empty() {
            self.flush_guards_slow(w);
        }
    }

    #[cold]
    fn flush_guards_slow(&mut self, w: &mut W) {
        type GuardFn<W> = fn(&mut W, &mut Kernel<W>) -> BitVec;
        // a guard may store (a function call), which queues more
        let mut fired: smallvec::SmallVec<[u32; 4]> = smallvec::SmallVec::new();
        while !self.gq.is_empty() {
            let due = std::mem::take(&mut self.gq);
            for g in due {
                let live =
                    self.wgen[g.wid as usize] == g.wver && self.waiters[g.wid as usize].is_some();
                if !live || fired.contains(&g.wid) {
                    continue;
                }
                // SAFETY: `guard` is the address of a generated function of exactly this type, for
                // this model's `W` (the generator emits it next to the term).
                let f: GuardFn<W> =
                    unsafe { std::mem::transmute::<*const (), GuardFn<W>>(g.guard) };
                if f(w, self).truth() == Bit::One {
                    fired.push(g.wid);
                    self.fire_waiter(g.wid, g.cell);
                }
            }
        }
    }

    /// Does the notification `now` fire the term (and bring its remembered value up to date)?
    fn term_fire(t: &mut Term, now: Now<'_>) -> bool {
        let mut fire = false;
        if matches!(now, Now::Elem(..) | Now::ElemBig(..)) {
            // A natively held array: the notified element against the term's element, or any
            // element for a whole-array term
            let i = match now {
                Now::Elem(i, ..) | Now::ElemBig(i, _) => i,
                _ => unreachable!(),
            };
            match t.steps.as_deref() {
                Some([Step::Elem(e)]) => {
                    if *e != i as usize {
                        return fire;
                    }
                    let cur = now.big().into_owned();
                    if t.last == cur {
                        return fire;
                    }
                    fire |= bit_edge(t.edge, &t.last, &cur);
                    t.last = cur;
                }
                // a whole-array term over a dynamic array (`always @*` reading `nbf[i]`): its
                // remembered copy takes the element, and only a changed element fires it
                None => {
                    let cur = now.big().into_owned();
                    match &mut t.lval {
                        Some(Value::Array(a)) if t.get.is_none() && (i as usize) < a.len() => {
                            if matches!(&a[i as usize], Value::Bits(o) if *o == cur) {
                                return fire;
                            }
                            a[i as usize] = Value::Bits(cur);
                            fire = true;
                        }
                        _ => fire = true,
                    }
                }
                _ => fire = true,
            }
            return fire;
        }
        if let (Now::Val(v), Some(steps)) = (now, &t.steps) {
            // Compared in place: a leaf equal to the remembered one costs no allocation.
            let (edge, last) = (t.edge, &mut t.last);
            let hit = super::dynv::peek_steps(v, steps, |leaf| {
                let Value::Bits(cur) = leaf else {
                    return false;
                };
                if *last == *cur {
                    return false;
                }
                let h = bit_edge(edge, last, cur);
                last.clone_from(cur);
                h
            });
            fire |= hit.unwrap_or(false);
            return fire;
        }
        if let Now::Val(v) = now {
            // A whole non-bit variable, or a location inside one (`get`): the notified value
            // is compared with the remembered one in place and is copied only when it differs
            // (a composite was cloned twice per waiter per store).
            let got;
            let cur: &Value = match &t.get {
                Some(g) => {
                    got = (g.0)(Some(v));
                    &got
                }
                None => v,
            };
            if t.lval.as_ref() == Some(cur) {
                return fire;
            }
            fire |= match t.edge {
                Edge::Change => true,
                e => {
                    let bit0 = |v: &Value| match v {
                        Value::Bits(b) if b.width() > 0 => b.bit(0),
                        _ => Bit::X,
                    };
                    let (o, n) = (t.lval.as_ref().map_or(Bit::X, bit0), bit0(cur));
                    if e == Edge::Pos {
                        (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One)
                    } else {
                        (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero)
                    }
                }
            };
            match &mut t.lval {
                Some(l) => l.clone_from(cur),
                None => t.lval = Some(cur.clone()),
            }
            return fire;
        }
        if t.fast {
            let n = match now {
                Now::Small(_, v) => v,
                Now::Val(_) | Now::Elem(..) | Now::ElemBig(..) | Now::Words(..) => {
                    unreachable!()
                }
                Now::Big(b) => {
                    let p = b.val_plane();
                    u128::from(p[0]) | p.get(1).map_or(0, |h| u128::from(*h) << 64)
                }
            };
            let o = std::mem::replace(&mut t.lv, n);
            fire |= match t.edge {
                Edge::Change => n != o,
                Edge::Pos => (o & 1) == 0 && (n & 1) == 1,
                Edge::Neg => (o & 1) == 1 && (n & 1) == 0,
            };
            return fire;
        }
        if t.n4 {
            let lsb = if t.width == 0 { 0 } else { t.lsb };
            let w = u64::from(t.nw);
            let got = match now {
                Now::Big(b) if lsb >= 0 && lsb as u64 + w <= u64::from(b.width()) => Some((
                    plane_bits(b.val_plane(), lsb as usize, t.nw),
                    plane_bits(b.unk_plane(), lsb as usize, t.nw),
                )),
                Now::Small(sw, v) if lsb >= 0 && lsb as u64 + w <= u64::from(sw) => {
                    let m = if t.nw >= 64 {
                        u64::MAX
                    } else {
                        (1u64 << t.nw) - 1
                    };
                    Some((((v >> lsb) as u64) & m, 0))
                }
                _ => None,
            };
            if let Some((nv, nu)) = got {
                let (ov, ou) = (t.lv as u64, t.lu);
                if (nv, nu) != (ov, ou) {
                    let (o, n) = (plane_bit0(ov, ou), plane_bit0(nv, nu));
                    fire |= match t.edge {
                        Edge::Change => true,
                        Edge::Pos => {
                            (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One)
                        }
                        Edge::Neg => {
                            (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero)
                        }
                    };
                    t.lv = u128::from(nv);
                    t.lu = nu;
                }
                return fire;
            }
            // not inside the vector (cannot happen for a bit vector): the general path, with
            // `last` rebuilt from the planes
            t.last = BitVec::from_planes(t.nw, &[t.lv as u64], &[t.lu]);
            t.n4 = false;
        }
        let bigv = now.big();
        let now: &BitVec = &bigv;
        // Compare in place: the new value is built (cloned or sliced) only when it differs
        // from the last one seen; an unchanged term costs no allocation (a wide cell was
        // cloned once per waiter per store).
        let whole = t.width == 0;
        let same = if whole {
            t.last == *now
        } else {
            t.last.width() == t.width && now.sel_eq(t.lsb, &t.last)
        };
        if same {
            return fire;
        }
        let bit0 = |v: &BitVec| if v.width() > 0 { v.bit(0) } else { Bit::X };
        let o = bit0(&t.last);
        let n = if whole {
            bit0(now)
        } else if t.lsb < 0 {
            Bit::X
        } else {
            now.bit(t.lsb.min(i64::from(u32::MAX)) as u32)
        };
        fire |= match t.edge {
            Edge::Change => true,
            Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
            Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
        };
        if whole {
            t.last.clone_from(now);
        } else if t.last.width() == t.width {
            now.sel_into(t.lsb, &mut t.last);
        } else {
            t.last = now.sel(t.lsb, t.width);
        }
        fire
    }

    /// Look at the waiter in slot `wid` after a store to `cell`; true if it was vacated.
    fn check_waiter(&mut self, wid: u32, cell: u32, now: Now<'_>) -> bool {
        // a waiter that has to look at the value gets the `BitVec` of the words
        if let Now::Words(w, ws) = now {
            let b = BitVec::from_planes(w, ws, &vec![0u64; ws.len()]);
            return self.check_waiter(wid, cell, Now::Big(&b));
        }
        let Some(w) = self.waiters[wid as usize].as_mut() else {
            return true;
        };
        let m = &self.th[w.thread as usize];
        if !m.alive || m.epoch != w.epoch {
            self.vacate(wid);
            self.free_waiters.push(wid);
            return true;
        }
        let mut fire = false;
        let mut guarded: smallvec::SmallVec<[*const (); 2]> = smallvec::SmallVec::new();
        for t in &mut w.terms {
            if t.cell != cell {
                continue;
            }
            if Self::term_fire(t, now) {
                match t.guard {
                    // an `iff` term: its guard is evaluated at this update, below
                    Some(g) => guarded.push(g),
                    None => fire = true,
                }
            }
        }
        let thread = w.thread;
        // `a iff g`: the guard is evaluated when `a` changes (LRM 9.4.2.3): queued here, run by
        // `flush_guards` right after the store with the values the update just left behind.
        if !fire && !guarded.is_empty() {
            if !self.quiet {
                let wver = self.wgen[wid as usize];
                for guard in guarded {
                    self.gq.push(GuardDue {
                        wid,
                        wver,
                        cell,
                        guard,
                    });
                }
            }
            return false;
        }
        if fire {
            return self.fire_waiter_th(wid, cell, thread);
        }
        false
    }

    /// The term of the waiter in slot `wid` (still armed) fired: wake its thread.
    fn fire_waiter(&mut self, wid: u32, cell: u32) -> bool {
        let Some(w) = self.waiters[wid as usize].as_ref() else {
            return true;
        };
        let (thread, epoch) = (w.thread, w.epoch);
        let m = &self.th[thread as usize];
        if !m.alive || m.epoch != epoch {
            return false;
        }
        self.fire_waiter_th(wid, cell, thread)
    }

    fn fire_waiter_th(&mut self, wid: u32, cell: u32, thread: u32) -> bool {
        if self.quiet {
            return false;
        }
        if !self.cell_stats.is_empty() {
            self.cell_stats[cell as usize][2] += 1;
        }
        if !self.t0_const.is_empty() && !self.t0_const_done {
            self.woke_before_t0.push(thread);
        }
        if self.th[thread as usize].persist {
            if self.running != thread + 1 {
                if self.change_init && !self.initial_changes_done {
                    self.woke_before_init.push(thread);
                }
                self.wake(thread);
            }
            return false;
        }
        self.vacate(wid);
        self.th[thread as usize].epoch += 1;
        self.free_waiters.push(wid);
        self.wake(thread);
        true
    }

    /// `#ticks` (already scaled to the time precision): resume the thread later.
    pub fn delay(&mut self, tid: u32, ticks: u64) {
        self.th[tid as usize].queued = true;
        let it = Item::Run(tid, self.th[tid as usize].run_gen);
        if ticks == 0 {
            self.inactive.push_back(it);
        } else if let Some(t) = self.ctx.time.checked_add(ticks) {
            self.push_timed(t, it);
        }
    }

    /// Register `always #period c = ~c;` as a timed event whose action is `toggle`; it starts as
    /// the thread would (woken in the active region at time zero, then `#period` before each toggle).
    pub fn new_tick(&mut self, toggle: fn(&mut W, &mut Kernel<W>), period: u64) {
        self.ticks.push(Tick {
            toggle,
            period,
            armed: false,
            at: u64::MAX,
            seq: 0,
        });
        let i = (self.ticks.len() - 1) as u32;
        self.active.push_back(Item::Tick(i));
    }

    /// `#ticks` for a thread whose first part ran as a static unit: resume it at block `blk`.
    pub fn delay_cont(&mut self, tid: u32, ticks: u64, blk: u32) {
        self.th[tid as usize].cont = blk;
        self.delay(tid, ticks);
    }

    /// `subscribe` for a thread whose first part ran as a static unit: resume it at block `blk`.
    pub fn subscribe_cont(&mut self, tid: u32, terms: Terms, blk: u32) {
        self.th[tid as usize].cont = blk;
        self.subscribe(tid, terms);
    }

    /// The block set by `delay_cont` / `subscribe_cont` (`u32::MAX` when the thread resumes from
    /// its own frame); read once.
    #[inline]
    pub fn take_cont(&mut self, tid: u32) -> u32 {
        std::mem::replace(&mut self.th[tid as usize].cont, u32::MAX)
    }

    /// A non-blocking write, applied in the NBA region.
    pub fn nba(&mut self, f: WriteFn<W>) {
        self.nba.push_back(Item::Write(f));
    }

    /// A typed non-blocking write of a value of at most 128 bits, applied in the NBA region in
    /// issue order together with the boxed writes.
    #[inline]
    pub fn nba_t(&mut self, f: WriteT<W>, v: u128, lsb: i64) {
        if self.in_tick {
            // the toggle of a lone clock generator: the first write of an empty NBA region waits in a slot of its own
            // (`Kernel::tick_step`), not in the queue
            if self.tick_slot.is_none() && self.nba.is_empty() {
                self.tick_slot = Some((f, v, lsb));
                return;
            }
            if let Some((f0, v0, l0)) = self.tick_slot.take() {
                self.nba.push_back(Item::WriteT(f0, v0, l0));
            }
        }
        self.nba.push_back(Item::WriteT(f, v, lsb));
    }

    /// [`Kernel::nba_t`] for the one write of a lone clock generator's toggle (`tk<pid>` has no other store): when the
    /// slot path of [`Kernel::run_inner`] would apply it at once (nothing runs before the NBA region, nothing queued
    /// before it) the write is applied here, in the toggle, without the slot round trip and the indirect call. Every
    /// other case is `nba_t` unchanged.
    #[inline(always)]
    pub fn nba_t_tick(&mut self, w: &mut W, f: WriteT<W>, v: u128, lsb: i64) {
        if self.in_tick
            && self.tick_slot.is_none()
            && self.nba.is_empty()
            && self.comb.is_empty()
            && self.comb_late.is_empty()
            && self.active.is_empty()
            && self.inactive.is_empty()
            && !self.static_dirty
            && !matches!(self.status, Some(Exit::Error(_)))
        {
            f(w, self, v, lsb);
            return;
        }
        self.nba_t(f, v, lsb);
    }

    /// A non-blocking write with a delay.
    pub fn nba_after(&mut self, ticks: u64, f: WriteFn<W>) {
        if ticks == 0 {
            self.nba(f);
        } else {
            let t = self.ctx.time + ticks;
            self.push_timed(t, Item::Write(f));
        }
    }

    /// The delayed non-blocking writes `(site, ticks, value)` a static evaluation queued (`q <= #d v`
    /// in a static unit): one timed entry per distinct delay, in issue order. At its time the entry
    /// lands every write through `land(site, w, k, value)` in the NBA region, in the order the units
    /// issued them, as the per-write entries of an event-driven `q <= #d v` would.
    pub fn nba_dly(
        &mut self,
        q: &mut Vec<(u32, u64, u128, u128)>,
        land: fn(u32, &mut W, &mut Kernel<W>, u128, u128),
    ) where
        W: 'static,
    {
        let Some(&(_, t0, _, _)) = q.first() else {
            return;
        };
        if q.iter().all(|e| e.1 == t0) {
            let batch: Vec<(u32, u128, u128)> = q.drain(..).map(|e| (e.0, e.2, e.3)).collect();
            self.nba_after(
                t0,
                Box::new(move |w: &mut W, k: &mut Kernel<W>| {
                    for (site, v, x) in batch {
                        land(site, w, k, v, x);
                    }
                }),
            );
            return;
        }
        // several delays in one round: a batch per delay, first-seen order
        type Batch = Vec<(u32, u128, u128)>;
        let mut groups: Vec<(u64, Batch)> = Vec::new();
        for (site, t, v, x) in q.drain(..) {
            match groups.iter_mut().find(|g| g.0 == t) {
                Some(g) => g.1.push((site, v, x)),
                None => groups.push((t, vec![(site, v, x)])),
            }
        }
        for (t, batch) in groups {
            self.nba_after(
                t,
                Box::new(move |w: &mut W, k: &mut Kernel<W>| {
                    for (site, v, x) in batch {
                        land(site, w, k, v, x);
                    }
                }),
            );
        }
    }

    /// A delayed continuous-assignment update, inertial: a newer evaluation with the same `key`
    /// (driver and target) supersedes one still pending (`carc-interp` `sched.rs` write queue).
    pub fn nba_after_inertial(&mut self, key: u64, ticks: u64, f: WriteFn<W>)
    where
        W: 'static,
    {
        if ticks == 0 {
            self.inertial.remove(&key);
            return self.nba(f);
        }
        let generation = self.timeq_seq + 1;
        self.inertial.insert(key, generation);
        self.nba_after(
            ticks,
            Box::new(move |w: &mut W, k: &mut Kernel<W>| {
                if k.inertial.get(&key) == Some(&generation) {
                    k.inertial.remove(&key);
                    f(w, k);
                }
            }),
        );
    }

    /// The earliest waiting clock-generator toggle: (time, order, index).
    #[inline]
    fn tick_min(&self) -> Option<(u64, u64, usize)> {
        let mut best: Option<(u64, u64, usize)> = None;
        for (i, t) in self.ticks.iter().enumerate() {
            if t.at != u64::MAX && best.is_none_or(|b| (t.at, t.seq) < (b.0, b.1)) {
                best = Some((t.at, t.seq, i));
            }
        }
        best
    }

    /// The time of the earliest timed entry, and the clock generator that is first among the only entries due at that
    /// time (one pass over the generators, one look at the heap); `true`: other generators are due then too.
    #[inline]
    fn next_step(&self) -> (Option<u64>, Option<usize>, bool) {
        let h = self.timeq.peek().map(|e| e.t);
        if !self.tick_step {
            return (self.peek_time(), None, false);
        }
        let mut best = (u64::MAX, u64::MAX, usize::MAX);
        let mut tie = false;
        for (i, t) in self.ticks.iter().enumerate() {
            if t.at == u64::MAX {
                continue;
            }
            if t.at < best.0 {
                best = (t.at, t.seq, i);
                tie = false;
            } else if t.at == best.0 {
                tie = true;
                if t.seq < best.1 {
                    best = (t.at, t.seq, i);
                }
            }
        }
        if best.2 == usize::MAX {
            return (h, None, false);
        }
        match h {
            Some(h) if h <= best.0 => (Some(h), None, false),
            _ => (Some(best.0), Some(best.2), tie),
        }
    }

    /// Nothing but the toggle can run in this step: the regions are empty and no Preponed process, diagnostic or
    /// pending `iff` guard exists (the checks the general path's pop chain and `run_preponed` make).
    #[inline]
    fn tick_quiet(&self) -> bool {
        self.comb.is_empty()
            && self.comb_late.is_empty()
            && self.active.is_empty()
            && self.inactive.is_empty()
            && self.nba.is_empty()
            && self.observed.is_empty()
            && self.reactive.is_empty()
            && self.preponed.is_empty()
            && self.gq.is_empty()
            && self.diag.is_none()
            && self.status.is_none()
    }

    /// Time of the earliest timed entry (heap or clock generator).
    #[inline]
    fn peek_time(&self) -> Option<u64> {
        let h = self.timeq.peek().map(|e| e.t);
        match (h, self.tick_min()) {
            (Some(a), Some(b)) => Some(a.min(b.0)),
            (a, b) => a.or(b.map(|b| b.0)),
        }
    }

    /// Remove the earliest timed entry: the heap's or a clock generator's, by (time, insertion).
    #[inline]
    fn pop_timed(&mut self) -> Option<Timed<W>> {
        let tk = self.tick_min();
        let h = self.timeq.peek().map(|e| (e.t, e.seq));
        match (h, tk) {
            (Some(a), Some(b)) if (b.0, b.1) < a => {}
            (Some(_), _) => return self.timeq.pop(),
            (None, None) => return None,
            (None, Some(_)) => {}
        }
        let (t, seq, i) = tk?;
        self.ticks[i].at = u64::MAX;
        Some(Timed {
            t,
            seq,
            item: Item::Tick(i as u32),
        })
    }

    fn push_timed(&mut self, t: u64, item: Item<W>) {
        self.timeq_seq += 1;
        self.timeq.push(Timed {
            t,
            seq: self.timeq_seq,
            item,
        });
    }

    /// `$finish` / `$stop` executed. Returns true when this call started the finish and the
    /// process was not entered already finishing: a process inside a loop then ends at once
    /// (Verilator's loops test `gotFinish`; `carc-interp` `sched.rs`, t_while_finish).
    pub fn finish(&mut self, file: &str, line: i32, stop: bool) -> bool {
        use crate::context::FileLine;
        let first = self.status.is_none() && !self.fin_entry;
        if stop {
            if !self.ctx.finish_quiet {
                self.ctx
                    .print_warn_error("%Error", FileLine::new(file, line), "Verilog $stop");
                self.ctx.print(b"Aborting...\n");
            }
            self.ctx.got_error = true;
            self.ctx.got_finish = true;
            self.status = Some(Exit::Stop);
        } else {
            self.ctx.finish(FileLine::new(file, line));
            self.status.get_or_insert(Exit::Finish);
        }
        first
    }

    /// Has `$finish`/`$stop` run? An `always` process then ends instead of restarting
    /// (`carc-interp` `sched.rs`: `ProcKindX::Always if self.finish.is_some()`).
    pub fn finishing(&self) -> bool {
        self.status.is_some()
    }

    /// `$fatal`-style end of the run after the message was printed.
    pub fn stop_run(&mut self, file: &str, line: i32, msg: &str) {
        use crate::context::FileLine;
        self.ctx
            .print_warn_error("%Error", FileLine::new(file, line), msg);
        self.ctx.print(b"Aborting...\n");
        self.ctx.got_error = true;
        self.ctx.got_finish = true;
        self.status = Some(Exit::Stop);
    }

    /// Has `$stop`/`$fatal`/a fatal runtime message ended the run ([`Self::stop_run`])?
    pub fn stopped(&self) -> bool {
        matches!(self.status, Some(Exit::Stop))
    }

    /// Has a runtime error ended the run? (Generated code stops the running process then, as the
    /// interpreter's `Err` return does.)
    pub fn errored(&self) -> bool {
        matches!(self.status, Some(Exit::Error(_)))
    }

    /// Record an error and end the run.
    pub fn fail(&mut self, msg: String) {
        self.status.get_or_insert(Exit::Error(msg));
    }

    fn run_thread(&mut self, w: &mut W, tid: u32) {
        self.th[tid as usize].queued = false;
        if !self.th[tid as usize].alive {
            return;
        }
        if self.th[tid as usize].suspended {
            self.th[tid as usize].susp_pending = true;
            return;
        }
        // a violation report flush point (LRM 12.5.3.1): the process resumes
        self.cur_tid = tid;
        if !self.viol.is_empty() {
            self.viol.retain(|e| e.0 != tid);
        }
        self.activations += 1;
        self.stats[0] += 1;
        if let Some(d) = self.diag.as_mut() {
            d.n_run += 1;
            if d.began {
                *d.runs.entry(tid).or_insert(0) += 1;
                d.seq.push(DEv::Run(tid));
            }
        }
        if prof::ON.load(std::sync::atomic::Ordering::Relaxed) == 1 {
            prof::ACT[tid as usize & 0xffff].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if self.stats[0].is_multiple_of(1 << 22) && std::env::var_os("CARC_RT_STATS").is_some() {
            eprintln!(
                "CARC_RT_STATS progress activations={} notifies={} waiters_on_notified={} time={}",
                self.stats[0], self.stats[1], self.stats[2], self.ctx.time
            );
        }
        let limit = if self.max_activations == 0 {
            50_000_000
        } else {
            self.max_activations
        };
        if self.loop_diag && self.activations + 40 > limit {
            eprintln!("CARC_RT_LOOPDIAG run tid={tid}");
        }
        if self.loop_diag && self.activations + 100_000 > limit {
            *self.loop_hist.entry(tid).or_default() += 1;
        }
        if self.activations > limit {
            let t = self.ctx.time;
            if self.loop_diag {
                let mut v: Vec<_> = self.loop_hist.iter().map(|(k, n)| (*n, *k)).collect();
                v.sort_unstable_by(|a, b| b.cmp(a));
                let base = Self::run_thread as *const () as usize;
                for (n, k) in v.iter().take(25) {
                    let th = &self.th[*k as usize];
                    eprintln!(
                        "CARC_RT_LOOPDIAG tid={k} n={n} inst={} comb={} static_always={} fn_off={}",
                        th.inst,
                        th.comb,
                        th.static_always,
                        (th.run as usize as isize).wrapping_sub(base as isize)
                    );
                }
                eprintln!("CARC_RT_LOOPDIAG run_thread_addr={base:#x}");
            }
            self.fail(format!(
                "time step at {t} exceeded {limit} thread activations (zero-delay loop?)"
            ));
            return;
        }
        let (f, inst) = {
            let m = &self.th[tid as usize];
            (m.run, m.inst)
        };
        self.fin_entry = self.status.is_some();
        self.cur = tid;
        prof::CUR.store(tid, std::sync::atomic::Ordering::Relaxed);
        prof::set(1);
        let defer = {
            let m = &self.th[tid as usize];
            m.comb || m.comb_late
        };
        let outer = std::mem::replace(&mut self.defer_notes, defer);
        let outer_running = std::mem::replace(&mut self.running, tid + 1);
        let outer_rng = self.ctx.rng_enter(tid + 1);
        f(w, self, Tc { tid, inst });
        self.ctx.cur_rng = outer_rng;
        self.defer_notes = outer;
        if defer {
            // Still `running`: the thread's own stores update its remembered terms but do not
            // wake it, deferred or not.
            self.flush_notes();
        }
        self.flush_guards(w);
        self.running = outer_running;
        prof::set(0);
    }

    /// Report the stores a combinational process made (see [`Kernel::defer_notes`]).
    fn flush_notes(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut pend = std::mem::take(&mut self.pending);
        for (cell, p) in &pend {
            match p {
                Pending::Big(b) => self.notify_now(*cell, Now::Big(b)),
                Pending::Val(v) => self.notify_now(*cell, Now::Val(v)),
                Pending::Small(w, v) => self.notify_now(*cell, Now::Small(*w, *v)),
                Pending::Elem(i, w, v) => self.notify_now(*cell, Now::Elem(*i, *w, *v)),
                Pending::ElemBig(i, b) => self.notify_now(*cell, Now::ElemBig(*i, b)),
            }
        }
        pend.clear();
        self.pending = pend;
    }

    /// Tell the SIGPROF sampler (`CARC_RT_PROF=1`) which part of the generated code runs.
    #[inline(always)]
    pub fn prof(&self, p: u8) {
        prof::set(p);
    }

    /// A store to an input of the static part: the static evaluation is due, and combinational
    /// logic downstream of the input must settle before the next thread runs.
    #[inline(always)]
    pub fn dirty_in(&mut self, v: usize) {
        if self.why_on && !self.static_dirty {
            self.why_cur = v as u32 + 1;
        }
        self.static_dirty = true;
        self.comb_dirty = true;
        if let Some(s) = self.dirty_seen.get_mut(v)
            && !std::mem::replace(s, true)
        {
            self.dirty_vars.push(v as u32);
        }
    }

    /// Each input stored since the last call, in store order, then the list is emptied and keeps its buffer. Runs at
    /// every static evaluation: no `Vec` moves through memory (swapping the list out was a store-forwarding stall).
    #[inline(always)]
    pub fn drain_dirty(&mut self, mut f: impl FnMut(u32)) {
        for &x in &self.dirty_vars {
            self.dirty_seen[x as usize] = false;
            f(x);
        }
        self.dirty_vars.clear();
    }

    /// [`Kernel::drain_dirty`] for arms that call into the kernel (`f` gets it): the inputs stored before the call run, in store
    /// order; one an arm stores waits for the next call, as it did when the list was taken out.
    #[inline(always)]
    pub fn drain_dirty_k(&mut self, mut f: impl FnMut(&mut Self, u32)) {
        let n = self.dirty_vars.len();
        for i in 0..n {
            let x = self.dirty_vars[i];
            self.dirty_seen[x as usize] = false;
            f(self, x);
        }
        self.dirty_vars.drain(..n);
    }

    /// Is an active-region item (a woken thread, a comb process) queued?
    pub fn has_active(&self) -> bool {
        !self.comb.is_empty() || !self.comb_late.is_empty() || !self.active.is_empty()
    }

    fn pop_active(&mut self) -> Option<Item<W>> {
        self.comb
            .pop()
            .or_else(|| self.comb_late.pop())
            .or_else(|| self.active.pop_front())
    }

    /// Runs the NBA region's items queued so far; the ones they queue stay behind them for the next round.
    fn drain_nba(&mut self, w: &mut W) {
        for _ in 0..self.nba.len() {
            let Some(it) = self.nba.pop_front() else {
                break;
            };
            self.exec_item(w, it);
        }
    }

    fn exec_item(&mut self, w: &mut W, it: Item<W>) {
        match it {
            // A run queued before the thread was redirected (`Kernel::redirect`) is stale.
            Item::Run(t, g) => {
                if self.th[t as usize].run_gen == g {
                    // combinational logic reacts before the processes woken in the same step
                    if self.comb_dirty
                        && let Some(f) = self.static_comb
                    {
                        self.comb_dirty = false;
                        if self.diag.is_some() {
                            self.diag_static(false);
                        }
                        prof::set(4);
                        f(w, self);
                        self.flush_guards(w);
                        prof::set(0);
                    }
                    self.run_thread(w, t);
                    if !self.th[t as usize].batch.is_empty() {
                        self.run_batch(w, t);
                    }
                }
            }
            Item::Write(f) => {
                prof::set(3);
                f(w, self);
                self.flush_guards(w);
                prof::set(0);
            }
            Item::WriteT(f, v, l) => {
                prof::set(3);
                f(w, self, v, l);
                self.flush_guards(w);
                prof::set(0);
            }
            Item::Tick(i) => self.exec_tick(w, i),
        }
    }

    /// A clock generator's toggle (the body of `always #d c = ~c;`) and its next arming.
    #[inline]
    fn exec_tick(&mut self, w: &mut W, i: u32) {
        if self.comb_dirty
            && let Some(f) = self.static_comb
        {
            self.comb_dirty = false;
            if self.diag.is_some() {
                self.diag_static(false);
            }
            f(w, self);
            self.flush_guards(w);
        }
        self.activations += 1;
        self.stats[0] += 1;
        let t = &mut self.ticks[i as usize];
        let (toggle, period, armed) = (t.toggle, t.period, t.armed);
        t.armed = true;
        if armed {
            toggle(w, self);
            self.flush_guards(w);
        }
        // as the thread's `if k.finishing() { end } else { #d again }`
        if !self.finishing() {
            // kept beside the heap, not in it: same (time, insertion) order, no heap work
            self.timeq_seq += 1;
            let (at, seq) = (self.ctx.time + period, self.timeq_seq);
            let t = &mut self.ticks[i as usize];
            t.at = at;
            t.seq = seq;
        }
    }

    /// `CARC_RT_STEPLOG`: a static evaluation (`eval`) or a comb pass (`!eval`) is about to run.
    fn diag_static(&mut self, eval: bool) {
        let dirty: Vec<u32> = self.dirty_vars.iter().take(8).copied().collect();
        let Some(d) = self.diag.as_mut() else { return };
        if eval {
            d.n_eval += 1;
        } else {
            d.n_comb += 1;
        }
        if d.began {
            d.seq.push(if eval {
                DEv::Eval(dirty)
            } else {
                DEv::Comb(dirty)
            });
        }
    }

    /// `CARC_RT_STEPLOG`: a new time step starts; report the one that ended.
    fn diag_step(&mut self) {
        let t = self.ctx.time;
        let Some(mut d) = self.diag.take() else {
            return;
        };
        if d.t != 0 || d.n_run + d.n_comb + d.n_eval != 0 {
            eprintln!(
                "DIAG step t={} runs={} comb_passes={} evals={} nba_flushes={}{}",
                d.t,
                d.n_run,
                d.n_comb,
                d.n_eval,
                d.n_nba,
                if d.began { " [logged]" } else { "" }
            );
            if d.began {
                self.diag_dump(&mut d);
                d.done += 1;
                if d.done >= d.n {
                    std::process::exit(0);
                }
            }
        }
        d.t = t;
        d.n_run = 0;
        d.n_comb = 0;
        d.n_eval = 0;
        d.n_nba = 0;
        d.seq.clear();
        d.runs.clear();
        d.wakes.clear();
        d.began = t >= d.from;
        self.diag = Some(d);
    }

    fn diag_dump(&self, d: &mut Diag) {
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
        let exe = std::fs::read_link("/proc/self/exe").unwrap_or_default();
        let base = maps
            .lines()
            .find(|l| l.ends_with(exe.to_string_lossy().as_ref()))
            .and_then(|l| u64::from_str_radix(l.split('-').next()?, 16).ok())
            .unwrap_or(0);
        eprintln!("DIAG base={base:#x}");
        // sequence, runs of consecutive thread runs merged
        let mut line = String::new();
        let mut run_n = 0u32;
        let flush = |line: &mut String, run_n: &mut u32| {
            if *run_n > 0 {
                line.push_str(&format!(" runs*{run_n}"));
                *run_n = 0;
            }
        };
        for (i, e) in d.seq.iter().enumerate() {
            match e {
                DEv::Run(t) => {
                    if run_n < 3 {
                        line.push_str(&format!(" R{t}"));
                    }
                    run_n += 1;
                }
                DEv::Comb(c) => {
                    flush(&mut line, &mut run_n);
                    line.push_str(&format!(" | COMB{c:?}\n"));
                }
                DEv::Eval(c) => {
                    flush(&mut line, &mut run_n);
                    line.push_str(&format!(" | EVAL{c:?}\n"));
                }
                DEv::Nba(n) => {
                    flush(&mut line, &mut run_n);
                    line.push_str(&format!(" | NBA({n})\n"));
                }
            }
            if i > 4000 {
                line.push_str(" ...(truncated)\n");
                break;
            }
        }
        flush(&mut line, &mut run_n);
        eprintln!("DIAG seq:\n{line}");
        let mut v: Vec<(u32, u64)> = d.runs.iter().map(|(a, b)| (*a, *b)).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        eprintln!("DIAG distinct threads run: {}", v.len());
        for (t, n) in v.iter().take(40) {
            let m = &self.th[*t as usize];
            eprintln!(
                "DIAG thread {t} runs={n} inst={} comb={} late={} fn_off={:#x}",
                m.inst,
                m.comb,
                m.comb_late,
                (m.run as usize as u64).wrapping_sub(base)
            );
        }
        // the waits of the threads that are not persistent `always` blocks or comb processes
        // (initial blocks, tasks, coroutines): what each one waits for
        // grouped by their terms: count, first thread ids (the full list would be thousands of lines)
        let mut groups: Vec<(String, Vec<u32>)> = Vec::new();
        for wt in self.waiters.iter().flatten() {
            let m = &self.th[wt.thread as usize];
            if m.persist || m.comb || m.comb_late || !m.alive {
                continue;
            }
            let ts: Vec<String> = wt
                .terms
                .iter()
                .map(|t| {
                    format!(
                        "cell{}:{:?}:lsb{}:w{}:last={:?}:lv={:#x}:lu={:#x}",
                        t.cell, t.edge, t.lsb, t.width, t.last, t.lv, t.lu
                    )
                })
                .collect();
            let key = format!("inst={} terms=[{}]", m.inst, ts.join(" "));
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(wt.thread),
                None => groups.push((key, vec![wt.thread])),
            }
        }
        for (key, ths) in &groups {
            let head: Vec<String> = ths.iter().take(4).map(|t| t.to_string()).collect();
            eprintln!(
                "DIAG waitgroup n={} threads={} {key}",
                ths.len(),
                head.join(",")
            );
        }
        let mut few: Vec<u32> = d.runs.iter().filter(|x| *x.1 <= 3).map(|x| *x.0).collect();
        few.sort_unstable();
        eprintln!("DIAG few-run threads: {few:?}");
        for t in few.iter().take(60) {
            let m = &self.th[*t as usize];
            eprintln!(
                "DIAG few {t} alive={} queued={} epoch={} persist={} comb={} static_always={} susp={}",
                m.alive, m.queued, m.epoch, m.persist, m.comb, m.static_always, m.suspended
            );
        }
        let mut wv: Vec<((u32, u32), u64)> = d.wakes.iter().map(|(a, b)| (*a, *b)).collect();
        wv.sort_by_key(|x| std::cmp::Reverse(x.1));
        for ((c, t), n) in wv.iter().take(400) {
            eprintln!("DIAG wake cell={c} thread={t} n={n}");
        }
    }

    /// Run the active, comb and inactive regions to exhaustion without touching the NBA region
    /// or the static `eval` (the drain loop of `carc-interp`'s `spawn_all`).
    pub fn drain(&mut self, w: &mut W) {
        self.flush_guards(w);
        loop {
            if self
                .status
                .as_ref()
                .is_some_and(|s| matches!(s, Exit::Error(_)))
            {
                return;
            }
            if let Some(it) = self.pop_active() {
                self.exec_item(w, it);
            } else if !self.inactive.is_empty() {
                let mut q = std::mem::take(&mut self.inactive);
                self.active.append(&mut q);
            } else {
                return;
            }
        }
    }

    /// Run every region to quiescence (`carc-interp`'s `settle`).
    pub fn settle(&mut self, w: &mut W) {
        self.flush_guards(w);
        loop {
            if self
                .status
                .as_ref()
                .is_some_and(|s| matches!(s, Exit::Error(_)))
            {
                return;
            }
            if let Some(it) = self.pop_active() {
                self.exec_item(w, it);
            } else if !self.inactive.is_empty() {
                let mut q = std::mem::take(&mut self.inactive);
                self.active.append(&mut q);
            } else if self.static_dirty && self.static_eval.is_some() {
                self.static_dirty = false;
                self.comb_dirty = false;
                if self.why_on {
                    *self
                        .why_hist
                        .entry(std::mem::take(&mut self.why_cur))
                        .or_insert(0) += 1;
                }
                if let Some(f) = self.static_eval {
                    if self.diag.is_some() {
                        self.diag_static(true);
                    }
                    self.stats[4] += 1;
                    if self.stats[4].is_multiple_of(1_000_000)
                        && std::env::var_os("CARC_RT_STATS").is_some()
                    {
                        eprintln!(
                            "CARC_RT_STATS static_eval calls={} time={} activations={}",
                            self.stats[4], self.ctx.time, self.activations
                        );
                    }
                    prof::set(4);
                    f(w, self);
                    self.flush_guards(w);
                    prof::set(0);
                }
                // the NBA region holds the static commit and the event-driven writes together:
                // threads woken by the commit run after both
                if std::mem::take(&mut self.static_nba) && !self.nba.is_empty() {
                    self.drain_nba(w);
                }
            } else if !self.nba.is_empty() {
                if let Some(d) = self.diag.as_mut() {
                    d.n_nba += 1;
                    if d.began {
                        d.seq.push(DEv::Nba(self.nba.len()));
                    }
                }
                self.drain_nba(w);
            } else if let Some(it) = self.observed.pop_front() {
                self.exec_item(w, it);
            } else if !self.reactive.is_empty() {
                // The Reactive region runs every process it holds before the next NBA commit
                // (IEEE 1800-2023 4.4.2.7), so assertions of one tick read the `$past` chains
                // before the chains advance.
                let mut q = std::mem::take(&mut self.reactive);
                while let Some(it) = q.pop_front() {
                    self.exec_item(w, it);
                }
            } else {
                return;
            }
        }
    }

    /// `--x-initial-edge` (V3SchedTrigger): once the first settle has subscribed every waiter,
    /// wake each of them as if its trigger had seen an edge.
    fn fire_initial_edges(&mut self, w: &mut W) {
        self.flush_guards(w);
        if !self.x_initial_edge || self.initial_edges_done {
            return;
        }
        self.initial_edges_done = true;
        self.settle(w);
        for wid in 0..self.waiters.len() {
            if let Some(wt) = &self.waiters[wid]
                && self.th[wt.thread as usize].persist
            {
                // a persistent waiter stays subscribed: only the wake is due
                let t = wt.thread;
                if self.th[t as usize].alive {
                    self.wake(t);
                }
                continue;
            }
            let Some(wt) = self.waiters[wid].take() else {
                continue;
            };
            self.wgen[wid] = self.wgen[wid].wrapping_add(1);
            if !self.th[wt.thread as usize].alive || self.th[wt.thread as usize].epoch != wt.epoch {
                continue;
            }
            self.th[wt.thread as usize].epoch += 1;
            self.wake(wt.thread);
        }
    }

    /// Lane v9-t0e (IEEE 1800-2023 6.6, 4.9.1, 4.7, 9.4.2 Table 9-2): an edge control armed at time 0 on a net that settles to a
    /// known constant sees the z/x -> constant edge once, as if the block had been armed before the continuous assignment ran.
    /// After the first settle has subscribed every waiter, wake the ones that wait on such a cell with the matching edge, unless a
    /// real change woke the thread already (one trigger, one run). `--x-initial-edge` fires every waiter anyway.
    fn fire_t0_const_edges(&mut self, w: &mut W) {
        self.flush_guards(w);
        if self.t0_const.is_empty() || self.x_initial_edge || self.t0_const_done {
            return;
        }
        self.t0_const_done = true;
        self.settle(w);
        let woke = std::mem::take(&mut self.woke_before_t0);
        let mut due: Vec<(u32, u32)> = Vec::new();
        for (wid, wt) in self.waiters.iter().enumerate() {
            let Some(wt) = wt else { continue };
            let m = &self.th[wt.thread as usize];
            if !m.alive || m.epoch != wt.epoch || woke.contains(&wt.thread) {
                continue;
            }
            for t in wt.terms.iter() {
                if t.guard.is_none()
                    && t.width == 0
                    && t.steps.is_none()
                    && self.t0_const.iter().any(|(c, b)| {
                        *c == t.cell
                            && ((t.edge == Edge::Pos && *b == 1)
                                || (t.edge == Edge::Neg && *b == 0))
                    })
                {
                    due.push((wid as u32, t.cell));
                    break;
                }
            }
        }
        for (wid, cell) in due {
            self.fire_waiter(wid, cell);
        }
    }

    /// The change terms of an `always @(a or b)` fire once at initialisation (Verilator
    /// V3SenExprBuilder: a change or hybrid term is true in the first act iteration), so the block
    /// runs once at time zero without any change. Only the persistent `always` threads: a wait in
    /// the middle of a body or an `initial` block does not see it, and combinational threads were
    /// started already. With `--x-initial-edge` every waiter fires anyway.
    fn fire_initial_changes(&mut self, w: &mut W) {
        self.flush_guards(w);
        if !self.change_init || self.x_initial_edge || self.initial_changes_done {
            return;
        }
        self.initial_changes_done = true;
        self.settle(w);
        let mut due = Vec::new();
        for wt in self.waiters.iter().flatten() {
            let m = &self.th[wt.thread as usize];
            if m.persist
                && m.alive
                && !m.comb
                && !m.no_init
                && wt.terms.iter().any(|t| t.edge == Edge::Change && !t.ev)
            {
                due.push(wt.thread);
            }
        }
        // a thread a real change woke at time 0 ran already: one trigger, one run
        let woke = std::mem::take(&mut self.woke_before_init);
        for t in due {
            if !woke.contains(&t) {
                self.wake(t);
            }
        }
    }

    /// Run the static `eval` (and whatever it wakes) to quiescence once, as a model's `eval()`
    /// does: the entry point for a design that is entirely static, driven from outside.
    pub fn eval_static(&mut self, w: &mut W) {
        self.flush_guards(w);
        // Each external `eval()` is a new time step: the zero-delay-loop budget starts over.
        self.activations = 0;
        self.static_dirty = true;
        self.settle(w);
        if std::mem::take(&mut self.late_static) {
            self.static_dirty = true;
            self.settle(w);
        }
    }

    /// Time of the earliest delayed event, if any (`nextTimeSlot()` of a model).
    pub fn next_time(&self) -> Option<u64> {
        self.peek_time()
    }

    /// A model's `eval()` under an external clock: release the delayed events due at or before
    /// `ctx.time` and run to quiescence (the static `eval` included), repeating until nothing is
    /// due. Unlike [`Self::run`] it never moves time itself.
    pub fn eval_timed(&mut self, w: &mut W) {
        self.flush_guards(w);
        // DPI and VPI code called from the model reach the running context through `access`.
        let acc = self.vpi_access(w);
        super::vpi::with_access(acc, || self.eval_timed_inner(w));
    }

    /// The raw pointers VPI code reaches the running model through.
    fn vpi_access(&mut self, w: &mut W) -> super::vpi::Access {
        super::vpi::set_times(Self::vpi_times);
        super::vpi::Access {
            w: (w as *mut W).cast(),
            k: (self as *mut Self).cast(),
            ctx: &mut self.ctx as *mut Context,
        }
    }

    /// Times of the queued delayed events, ascending (the VPI time queue, 37.81).
    fn vpi_times(k: *const ()) -> Vec<u64> {
        // SAFETY: `k` is the kernel `vpi_access` published.
        let k = unsafe { &*(k as *const Self) };
        let mut v: Vec<u64> = k.timeq.iter().map(|e| e.t).collect();
        v.extend(k.ticks.iter().filter(|t| t.at != u64::MAX).map(|t| t.at));
        v.sort_unstable();
        v.dedup();
        v
    }

    fn eval_timed_inner(&mut self, w: &mut W) {
        // Every external `eval` is a new step: the zero-delay-loop budget must not accumulate
        // across calls (a design with thousands of processes hit it after ~24 clock cycles).
        self.activations = 0;
        // The first call: the static units settle before the `initial` blocks, as in `run`.
        if self.static_dirty
            && let Some(f) = self.static_eval
        {
            self.static_dirty = false;
            f(w, self);
            self.flush_guards(w);
        }
        self.static_dirty = true;
        // an external `eval()` loop has no later point that turns `late_static` into a second
        // evaluation: the next `settle` below is that evaluation
        self.late_static = false;
        // `always @(change)` blocks run once after the first settle, as in [`Self::run`].
        if !self.time0.is_empty() {
            self.settle(w);
            for t in std::mem::take(&mut self.time0) {
                self.wake(t);
            }
        }
        self.fire_initial_edges(w);
        self.fire_t0_const_edges(w);
        self.fire_initial_changes(w);
        loop {
            self.run_preponed(w);
            self.settle(w);
            self.postponed(w);
            if self.status.is_some() {
                break;
            }
            let now = self.ctx.time;
            if !self.peek_time().is_some_and(|x| x <= now) {
                break;
            }
            self.activations = 0;
            while self.peek_time().is_some_and(|x| x <= now) {
                let Some(e) = self.pop_timed() else { break };
                match e.item {
                    Item::Run(tid, g) => {
                        if self.th[tid as usize].run_gen == g {
                            self.push_run(tid);
                        }
                    }
                    Item::Write(f) => self.nba.push_back(Item::Write(f)),
                    Item::WriteT(f, v, l) => self.nba.push_back(Item::WriteT(f, v, l)),
                    Item::Tick(i) => self.active.push_back(Item::Tick(i)),
                }
            }
        }
    }

    /// Run the `final` blocks (once).
    pub fn run_finals(&mut self, w: &mut W) {
        self.flush_guards(w);
        // DPI and VPI code called from the model reach the running context through `access`.
        let acc = self.vpi_access(w);
        super::vpi::with_access(acc, || self.run_finals_inner(w));
    }

    fn run_finals_inner(&mut self, w: &mut W) {
        self.ctx.executing_final = true;
        self.fin_entry = true;
        for tid in std::mem::take(&mut self.finals) {
            self.th[tid as usize].alive = true;
            let (f, inst) = {
                let m = &self.th[tid as usize];
                (m.run, m.inst)
            };
            let stopped = matches!(self.status, Some(Exit::Stop));
            f(w, self, Tc { tid, inst });
            self.flush_guards(w);
            // A `$stop` in a `final` block aborts the run (`vl_fatal`): later ones do not run.
            if matches!(self.status, Some(Exit::Error(_)))
                || (!stopped && matches!(self.status, Some(Exit::Stop)))
            {
                break;
            }
        }
    }

    /// [`Self::run`] for a model built with `--vpi`: the `while (!gotFinish)` loop of
    /// `V3EmitCMain.cpp:106-157` with the VPI hooks at its places (`native::vpi`). Time advances
    /// to the earlier of the next delayed event and the next VPI deadline, and the run ends when
    /// no delayed event is left (`if (!topp->eventsPending()) break;`).
    pub fn run_vpi(&mut self, w: &mut W, hooks: super::vpi::Hooks) -> Exit {
        self.flush_guards(w);
        use super::vpi::{Access, with_access};
        super::vpi::set_times(Self::vpi_times);
        let acc = Access {
            w: (w as *mut W).cast(),
            k: (self as *mut Self).cast(),
            ctx: &mut self.ctx as *mut Context,
        };
        let exit = with_access(acc, || self.run_vpi_inner(w, hooks));
        self.dump_close();
        exit
    }

    fn run_vpi_inner(&mut self, w: &mut W, hooks: super::vpi::Hooks) -> Exit {
        if self.static_dirty
            && let Some(f) = self.static_eval
        {
            self.static_dirty = false;
            f(w, self);
            self.flush_guards(w);
        }
        // no later point of this loop consumes `late_static`: the next `settle` is the evaluation
        self.late_static = false;
        if !self.time0.is_empty() {
            self.settle(w);
            for t in std::mem::take(&mut self.time0) {
                self.wake(t);
            }
        }
        (hooks.start)();
        while !self.ctx.got_finish && self.status.is_none() {
            (hooks.before_eval)();
            // eval(): release the delayed events due now and run to quiescence; a callback that
            // writes the model (`cbReadWriteSynch`, a value-change callback) makes the time
            // step evaluate again before `cbReadOnlySynch` and the advance of time.
            let now = self.ctx.time;
            loop {
                self.activations = 0;
                self.run_preponed(w);
                while self.peek_time().is_some_and(|x| x <= now) {
                    let Some(e) = self.pop_timed() else { break };
                    match e.item {
                        Item::Run(tid, g) => {
                            if self.th[tid as usize].run_gen == g {
                                self.push_run(tid);
                            }
                        }
                        Item::Write(f) => self.nba.push_back(Item::Write(f)),
                        Item::WriteT(f, v, l) => self.nba.push_back(Item::WriteT(f, v, l)),
                        Item::Tick(i) => self.active.push_back(Item::Tick(i)),
                    }
                }
                self.settle(w);
                self.postponed(w);
                self.end_step(w);
                (hooks.after_eval)();
                if self.ctx.got_finish || self.status.is_some() || !(hooks.reeval)() {
                    break;
                }
            }
            if !(self.ctx.got_finish || self.status.is_some()) {
                (hooks.read_only)();
            }
            if self.ctx.got_finish || self.status.is_some() {
                break;
            }
            let Some(next) = self.peek_time() else {
                break;
            };
            self.ctx.time = next.min((hooks.deadline)()).max(now);
        }
        if self.ctx.got_finish && self.status.is_none() {
            self.status = Some(Exit::Finish);
        }
        if let Some(Exit::Error(e)) = &self.status {
            return Exit::Error(e.clone());
        }
        self.run_finals(w);
        (hooks.end)();
        self.status.clone().unwrap_or(Exit::Quiescent)
    }

    /// Run the model to completion (after the generated init code created and woke the threads).
    pub fn run(&mut self, w: &mut W) -> Exit
    where
        W: 'static,
    {
        self.flush_guards(w);
        let exit = self.run_inner(w);
        self.dump_close();
        exit
    }

    fn run_inner(&mut self, w: &mut W) -> Exit
    where
        W: 'static,
    {
        // Statically scheduled combinational units settle before the `initial` blocks run
        // (`V3Sched.cpp` `createSettle`; `carc-interp` runs the level-0 static units first).
        if self.static_dirty
            && let Some(f) = self.static_eval
        {
            self.static_dirty = false;
            f(w, self);
            self.flush_guards(w);
        }
        if !self.time0.is_empty() {
            self.settle(w);
            for t in std::mem::take(&mut self.time0) {
                self.wake(t);
            }
        }
        self.fire_initial_edges(w);
        self.fire_t0_const_edges(w);
        self.fire_initial_changes(w);
        if std::mem::take(&mut self.late_static) {
            self.static_dirty = true;
        }
        loop {
            self.settle(w);
            self.postponed(w);
            if self.prog_dirty {
                // LRM 24.3: the run ends once every thread that originates in a program
                // `initial` procedure has ended (an implicit `$finish`).
                self.prog_dirty = false;
                self.prog_reap();
                self.prog_dirty = false;
                if self.status.is_none() && !self.th.iter().any(|t| t.prog != u32::MAX && t.alive) {
                    self.ctx.got_finish = true;
                }
            }
            // `VerilatedContext::gotFinish(true)` from inline code (`inline.rs`) ends the run like
            // `$finish` does, without its message (Verilator's main loop tests `gotFinish`).
            if self.ctx.got_finish && self.status.is_none() {
                self.status = Some(Exit::Finish);
            }
            self.end_step(w);
            if self.status.is_some() {
                break;
            }
            // A step whose only event is one clock generator's toggle (nothing else is due, every
            // region is empty, no Preponed process, no pending guard): the toggle runs at once,
            // as the first item popped from the empty Active region would (LRM 4.4, 4.5).
            let (next, lone, tie) = self.next_step();
            let Some(t) = next else {
                break;
            };
            self.ctx.time = t;
            self.activations = 0;
            if let Some(i) = lone
                && self.tick_quiet()
            {
                self.preponed_for = Some(t);
                self.ticks[i].at = u64::MAX;
                if tie {
                    // the other generators due now run next, ahead of anything the first toggle woke, in their
                    // insertion order (the Active region would hold them in that order behind it)
                    let mut rest: smallvec::SmallVec<[(u64, u32); 4]> = smallvec::SmallVec::new();
                    for (j, tk) in self.ticks.iter_mut().enumerate() {
                        if tk.at == t {
                            tk.at = u64::MAX;
                            rest.push((tk.seq, j as u32));
                        }
                    }
                    rest.sort_unstable();
                    for &(_, j) in rest.iter().rev() {
                        self.active.push_front(Item::Tick(j));
                    }
                }
                self.tick_steps += 1;
                self.in_tick = true;
                self.exec_tick(w, i as u32);
                self.in_tick = false;
                if let Some((f, v, l)) = self.tick_slot.take() {
                    if !self.nba.is_empty() {
                        // a boxed write was queued after it: the slot's write is the first
                        self.nba.push_front(Item::WriteT(f, v, l));
                    } else if self.comb.is_empty()
                        && self.comb_late.is_empty()
                        && self.active.is_empty()
                        && self.inactive.is_empty()
                        && !self.static_dirty
                        && !matches!(self.status, Some(Exit::Error(_)))
                    {
                        // nothing runs before the NBA region now: apply the write as `settle` would pop it
                        prof::set(3);
                        f(w, self, v, l);
                        self.flush_guards(w);
                        prof::set(0);
                    } else {
                        self.nba.push_back(Item::WriteT(f, v, l));
                    }
                }
                continue;
            }
            self.run_preponed(w);
            while self.peek_time().is_some_and(|x| x == t) {
                let Some(e) = self.pop_timed() else { break };
                match e.item {
                    Item::Run(tid, g) => {
                        if self.th[tid as usize].run_gen == g {
                            self.push_run(tid);
                        }
                    }
                    Item::Write(f) => self.nba.push_back(Item::Write(f)),
                    Item::WriteT(f, v, l) => self.nba.push_back(Item::WriteT(f, v, l)),
                    Item::Tick(i) => self.active.push_back(Item::Tick(i)),
                }
            }
        }
        if let Some(Exit::Error(e)) = &self.status {
            return Exit::Error(e.clone());
        }
        self.ctx.executing_final = true;
        for tid in std::mem::take(&mut self.finals) {
            self.th[tid as usize].alive = true;
            let (f, inst) = {
                let m = &self.th[tid as usize];
                (m.run, m.inst)
            };
            f(w, self, Tc { tid, inst });
            self.flush_guards(w);
            if matches!(self.status, Some(Exit::Error(_))) {
                break;
            }
        }
        self.status.clone().unwrap_or(Exit::Quiescent)
    }
}

#[cfg(test)]
mod term_tests {
    use super::*;

    fn nop(_: &mut (), _: &mut Kernel<()>, _: Tc) {}

    /// Notify `cell` with each value of `seq` and report, per step, whether a thread watching
    /// `term_of(initial)` was woken (and re-armed with the same terms afterwards).
    fn run(initial: &BitVec, term_of: impl Fn(&BitVec) -> Term, seq: &[BitVec]) -> Vec<bool> {
        let mut k: Kernel<()> = Kernel::new(Context::new(), 1);
        let t = k.new_thread(nop, 0, false);
        k.subscribe_persistent(t, smallvec::smallvec![term_of(initial)]);
        let mut out = Vec::new();
        for v in seq {
            k.th[t as usize].queued = false;
            k.active.clear();
            k.notify(0, v);
            out.push(k.th[t as usize].queued);
        }
        out
    }

    fn bv(w: u32, v: u64, u: u64) -> BitVec {
        BitVec::from_planes(w, &[v], &[u])
    }

    /// The narrow four-state path agrees with the general one (`n4` off) on every edge kind, for
    /// a whole cell and for a select, including X and Z transitions.
    #[test]
    fn narrow_terms_fire_like_the_general_path() {
        let init = bv(12, 0b1010_1010, 0);
        let seq = [
            bv(12, 0b1010_1010, 0),     // same
            bv(12, 0b1010_1011, 0),     // bit 0 rises
            bv(12, 0b1010_1011, 0b1),   // bit 0 becomes X
            bv(12, 0b1010_1010, 0b1),   // X -> Z
            bv(12, 0b1010_1010, 0),     // Z -> 0
            bv(12, 0b1111_1010, 0),     // only upper bits move
            bv(12, 0b0000_0000, 0b100), // bit 2 X
        ];
        for edge in [Edge::Change, Edge::Pos, Edge::Neg] {
            for (lsb, width) in [(0i64, 0u32), (0, 4), (1, 3), (2, 6), (4, 8)] {
                let make = |n4: bool| {
                    move |b: &BitVec| {
                        let mut t = if width == 0 {
                            term_cell(0, edge, b)
                        } else {
                            term_bits(0, edge, b, lsb, width)
                        };
                        t.n4 = n4 && t.n4;
                        t
                    }
                };
                let fast = run(&init, make(true), &seq);
                let slow = run(&init, make(false), &seq);
                assert_eq!(fast, slow, "edge {edge:?} lsb {lsb} width {width}");
                if edge == Edge::Change && width == 0 {
                    assert_eq!(fast, [false, true, true, true, true, true, true]);
                }
            }
        }
        // the narrow path is actually taken
        assert!(term_bits(0, Edge::Change, &init, 1, 3).n4);
        assert!(term_cell(0, Edge::Change, &init).n4);
        assert!(!term_bits(0, Edge::Change, &BitVec::zero(100), 0, 70).n4);
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    fn nop(_: &mut (), _: &mut Kernel<()>, _: Tc) {}

    fn bv(w: u32, v: u64) -> BitVec {
        BitVec::from_u64(w, v)
    }

    /// Forty-eight select waiters on one 48-bit cell, one per bit: a store wakes exactly the
    /// waiters whose bit changed, whichever way the entry was filtered, across many stores.
    #[test]
    fn select_waiters_on_one_cell_wake_only_their_bit() {
        let mut k: Kernel<()> = Kernel::new(Context::new(), 2);
        let mut ts = Vec::new();
        let mut cur = 0u64;
        for i in 0..48u32 {
            let t = k.new_thread(nop, 0, false);
            k.subscribe_persistent(
                t,
                smallvec::smallvec![term_bits(0, Edge::Change, &bv(48, cur), i64::from(i), 1)],
            );
            ts.push(t);
        }
        let mut rng = 0x9e3779b97f4a7c15u64;
        for _ in 0..500 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let next = rng & ((1u64 << 48) - 1);
            for t in &ts {
                k.th[*t as usize].queued = false;
            }
            k.active.clear();
            k.notify(0, &bv(48, next));
            for (i, t) in ts.iter().enumerate() {
                let want = (cur ^ next) >> i & 1 == 1;
                assert_eq!(
                    k.th[*t as usize].queued, want,
                    "bit {i} {cur:#x} -> {next:#x}"
                );
            }
            cur = next;
        }
    }

    /// Waiters on the elements of one array variable, one each: a store that changes one element
    /// wakes only the waiter of that element, as when every waiter is compared (an element that
    /// holds an unknown bit falls back to the general comparison and still wakes correctly).
    #[test]
    fn element_waiters_on_one_array_wake_only_their_element() {
        let arr = |v: &[u64]| Value::Array(v.iter().map(|x| Value::Bits(bv(70, *x))).collect());
        let mut k: Kernel<()> = Kernel::new(Context::new(), 2);
        let mut cur = vec![0u64; 6];
        let mut ts = Vec::new();
        for i in 0..6usize {
            let t = k.new_thread(nop, 0, false);
            let term = term_member(0, Edge::Change, &arr(&cur), vec![Step::Elem(i)]);
            k.subscribe_persistent(t, smallvec::smallvec![term]);
            ts.push(t);
        }
        let mut rng = 0x2545f4914f6cdd1du64;
        for round in 0..300 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let mut next = cur.clone();
            next[(rng % 6) as usize] = (rng >> 8) % 4;
            if round % 50 == 49 {
                next = cur.clone(); // nothing changes
            }
            for t in &ts {
                k.th[*t as usize].queued = false;
            }
            k.active.clear();
            let mut now = arr(&next);
            if round == 120 {
                // an unknown bit in element 2
                if let Value::Array(a) = &mut now {
                    a[2] = Value::Bits(BitVec::from_planes(70, &[1], &[2]));
                }
            }
            k.notify_val(0, &now);
            for (i, t) in ts.iter().enumerate() {
                let want = cur[i] != next[i] || (round == 120 && i == 2);
                assert_eq!(k.th[*t as usize].queued, want, "round {round} element {i}");
            }
            if round == 120 {
                // return to the two-state value: element 2 changes back from X
                cur = next.clone();
                for t in &ts {
                    k.th[*t as usize].queued = false;
                }
                k.active.clear();
                k.notify_val(0, &arr(&cur));
                assert!(k.th[ts[2] as usize].queued);
                continue;
            }
            cur = next;
        }
    }

    /// The natively held array: element notifications wake the waiter of that element (value-change
    /// filter, element filter, edge of bit 0), a whole-array waiter on any, and the deferred
    /// notifications of a combinational process keep every element.
    #[test]
    fn native_array_element_notifications_wake_element_and_array_waiters() {
        for persist in [false, true] {
            let mut k: Kernel<()> = Kernel::new(Context::new(), 2);
            let mut elems = Vec::new();
            for i in 0..4u32 {
                let t = k.new_thread(nop, 0, false);
                k.subscribe_persistent(
                    t,
                    smallvec::smallvec![term_nelem(0, Edge::Change, i, 100, 0)],
                );
                elems.push(t);
            }
            let up = k.new_thread(nop, 0, false);
            k.subscribe_persistent(up, smallvec::smallvec![term_nelem(0, Edge::Pos, 2, 1, 0)]);
            let any = k.new_thread(nop, 0, false);
            k.subscribe_persistent(any, smallvec::smallvec![term_narr(0)]);
            let all: Vec<u32> = elems.iter().copied().chain([up, any]).collect();
            let clear = |k: &mut Kernel<()>| {
                for t in &all {
                    k.th[*t as usize].queued = false;
                }
                k.active.clear();
            };
            let q = |k: &Kernel<()>, t: u32| k.th[t as usize].queued;
            k.defer_notes = persist;
            // a change of element 1 (100 bits): its waiter and the array waiter only
            k.notify_elem(0, 1, 100, (1u128 << 99) | 5);
            if persist {
                k.defer_notes = false;
                k.flush_notes();
            }
            assert!(
                [
                    q(&k, elems[0]),
                    q(&k, elems[1]),
                    q(&k, elems[2]),
                    q(&k, elems[3]),
                    q(&k, up),
                    q(&k, any)
                ] == [false, true, false, false, false, true]
            );
            clear(&mut k);
            // the same value again: no element waiter (the whole-array term trusts the caller to
            // report changes only)
            k.notify_elem(0, 1, 100, (1u128 << 99) | 5);
            assert!(
                !elems.iter().chain([&up]).any(|t| q(&k, *t)),
                "persist {persist}"
            );
            clear(&mut k);
            // element 2 to 1 (a rising bit 0, but the waiters on it are 100 bit and 1 bit wide)
            k.notify_elem(0, 2, 1, 1);
            assert!(q(&k, up) && q(&k, any), "rising edge");
            clear(&mut k);
            // falling: the edge waiter does not fire, the change waiter of that element does
            k.notify_elem(0, 2, 1, 0);
            assert!(!q(&k, up) && q(&k, any));
            clear(&mut k);
            // two elements changed under one deferral: both arrive
            k.defer_notes = true;
            k.notify_elem(0, 0, 100, 7);
            k.notify_elem(0, 3, 100, 9);
            k.notify_elem(0, 0, 100, 8);
            assert_eq!(k.pending.len(), 2);
            k.defer_notes = false;
            k.flush_notes();
            assert!(q(&k, elems[0]) && q(&k, elems[3]) && !q(&k, elems[1]));
        }
    }

    /// A slot vacated by a firing waiter and taken by a waiter on another cell leaves a stale
    /// entry behind in the first cell's list: it must not wake, or be taken for, the new waiter.
    #[test]
    fn stale_entry_of_a_recycled_slot_is_ignored() {
        let mut k: Kernel<()> = Kernel::new(Context::new(), 2);
        let a = k.new_thread(nop, 0, false);
        let b = k.new_thread(nop, 0, false);
        k.subscribe(
            a,
            smallvec::smallvec![term_cell(0, Edge::Change, &bv(8, 0))],
        );
        k.notify(0, &bv(8, 1)); // a fires, its slot is vacated
        assert!(k.th[a as usize].queued);
        k.th[a as usize].queued = false;
        k.active.clear();
        // the slot is reused by a waiter on cell 1
        k.subscribe(
            b,
            smallvec::smallvec![term_cell(1, Edge::Change, &bv(8, 0))],
        );
        k.notify(0, &bv(8, 2));
        assert!(
            !k.th[b as usize].queued,
            "stale entry woke the waiter of another cell"
        );
        assert!(!k.th[a as usize].queued, "a fired once and is gone");
        k.notify(1, &bv(8, 3));
        assert!(k.th[b as usize].queued);
        // the first cell's list was cleaned
        assert!(!k.watched(0));
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    fn note(w: &mut Vec<u32>, _: &mut Kernel<Vec<u32>>, tc: Tc) {
        w.push(tc.tid);
    }

    /// Run the comb threads of `levels` (woken in index order) and report the order they ran in.
    fn order(levels: &[Option<u32>], late: &[usize]) -> Vec<u32> {
        let mut k: Kernel<Vec<u32>> = Kernel::new(Context::new(), 1);
        let mut ts = Vec::new();
        for (i, l) in levels.iter().enumerate() {
            let t = if late.contains(&i) {
                k.new_late_comb_thread(note, 0)
            } else {
                k.new_comb_thread(note, 0)
            };
            if let Some(l) = l {
                k.set_level(t, *l);
            }
            ts.push(t);
        }
        for t in &ts {
            k.wake(*t);
        }
        let mut w = Vec::new();
        k.drain(&mut w);
        w
    }

    /// A comb thread runs after the shallower threads woken in the same step, first in first out
    /// within a level; threads without a level keep wake-up order (level 0 runs first).
    #[test]
    fn comb_threads_run_shallowest_first() {
        assert_eq!(
            order(&[Some(2), Some(1), Some(1), Some(3), Some(0)], &[]),
            [4, 1, 2, 0, 3]
        );
        assert_eq!(order(&[None, None, None], &[]), [0, 1, 2]);
        // the late combinational region (`always_comb` kept on the kernel) runs after the others,
        // levelized among itself
        assert_eq!(
            order(&[Some(5), Some(2), Some(3), Some(1)], &[0, 3]),
            [1, 2, 3, 0]
        );
    }

    /// A thread woken at a shallower level while a deeper one is queued runs first.
    #[test]
    fn shallower_wake_during_the_drain_goes_first() {
        fn wake_low(w: &mut Vec<u32>, k: &mut Kernel<Vec<u32>>, tc: Tc) {
            w.push(tc.tid);
            if tc.tid == 1 {
                k.wake(3);
            }
        }
        let mut k: Kernel<Vec<u32>> = Kernel::new(Context::new(), 1);
        let a = k.new_comb_thread(note, 0);
        let b = k.new_comb_thread(wake_low, 0);
        let c = k.new_comb_thread(note, 0);
        let d = k.new_comb_thread(note, 0);
        k.set_level(a, 4);
        k.set_level(b, 1);
        k.set_level(c, 6);
        k.set_level(d, 2);
        k.wake(a);
        k.wake(b);
        k.wake(c);
        let mut w = Vec::new();
        k.drain(&mut w);
        // b (1) runs, wakes d (2) which goes ahead of a (4) and c (6)
        assert_eq!(w, [1, 3, 0, 2]);
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    /// A model with the signal `a` (cell 0) and the guard variable `en` (cell 1), shaped like the
    /// generated code: the stores borrow a field of `w` and the guard reads `w`.
    struct M {
        a: BitVec,
        en: BitVec,
    }

    fn nop(_: &mut M, _: &mut Kernel<M>, _: Tc) {}

    fn guard_en(w: &mut M, _k: &mut Kernel<M>) -> BitVec {
        w.en.clone()
    }

    fn bv(v: u64) -> BitVec {
        BitVec::from_u64(1, v)
    }

    /// The statements of a process as the generator emits them (`store_c` borrowing the field,
    /// then, in a design with guards, the flush with the function's own `w`).
    fn process(w: &mut M, k: &mut Kernel<M>, en_at_event: u64, en_after: u64) {
        k.store_c(1, &mut w.en, bv(en_at_event));
        k.store_c(0, &mut w.a, bv(1));
        if k.gpend() {
            k.flush_guards(w);
        }
        k.store_c(1, &mut w.en, bv(en_after));
        if k.gpend() {
            k.flush_guards(w);
        }
    }

    fn woken(en_at_event: u64, en_after: u64, flush: bool) -> bool {
        let mut k: Kernel<M> = Kernel::new(Context::new(), 2);
        let mut w = M {
            a: bv(0),
            en: bv(0),
        };
        let t = k.new_thread(nop, 0, false);
        let mut term = term_cell(0, Edge::Change, &w.a);
        term.guard = Some(guard_en as fn(&mut M, &mut Kernel<M>) -> BitVec as *const ());
        k.subscribe_persistent(t, smallvec::smallvec![term]);
        k.active.clear();
        if flush {
            process(&mut w, &mut k, en_at_event, en_after);
        } else {
            // a store the generator did not follow with a flush: the kernel's own point
            k.store_c(1, &mut w.en, bv(en_at_event));
            k.store_c(0, &mut w.a, bv(1));
            assert!(k.gpend() || en_at_event == 0);
            k.flush_guards(&mut w);
        }
        k.th[t as usize].queued
    }

    /// The guard sees the value at the event: `en = 1; a = 1; en = 0` fires, `en = 0; a = 1; en = 1`
    /// does not. Run under Miri (`cargo +nightly miri test -p carcilator-rt guard_tests`), this is
    /// also the check that the guard's `&mut M` aliases no live reference of the store.
    #[test]
    fn guard_is_evaluated_at_the_event() {
        assert!(woken(1, 0, true));
        assert!(!woken(0, 1, true));
        assert!(woken(1, 1, true));
        assert!(woken(1, 0, false));
    }
}
