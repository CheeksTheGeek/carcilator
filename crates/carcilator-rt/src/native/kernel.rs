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
//! Not modelled (the generator refuses designs that need them): the reactive/program regions,
//! `$strobe`/`$monitor`, `force`, `fork`, event `iff` guards.

use super::bitvec::{Bit, BitVec};
use crate::context::Context;
use std::collections::{BTreeMap, VecDeque};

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
    /// Value at the last check.
    pub last: BitVec,
}

/// A watched whole variable, `last` taken from its current value.
pub fn term_cell(cell: u32, edge: Edge, now: &BitVec) -> Term {
    Term {
        cell,
        lsb: 0,
        width: 0,
        edge,
        last: now.clone(),
    }
}

/// A watched bit range.
pub fn term_bits(cell: u32, edge: Edge, now: &BitVec, lsb: i64, width: u32) -> Term {
    Term {
        cell,
        lsb,
        width,
        edge,
        last: now.sel(lsb, width),
    }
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

/// A queue entry.
pub enum Item<W> {
    /// Run a thread.
    Run(u32),
    /// Apply a non-blocking write.
    Write(WriteFn<W>),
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
}

struct Waiter {
    thread: u32,
    epoch: u64,
    terms: Vec<Term>,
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

/// The event kernel.
pub struct Kernel<W> {
    /// Simulation context: time, output, `$finish` state, random.
    pub ctx: Context,
    /// Threads.
    pub th: Vec<Thread<W>>,
    waiters: Vec<Option<Waiter>>,
    /// Vacated `waiters` slots, reused by `subscribe`.
    free_waiters: Vec<u32>,
    cell_waiters: Vec<Vec<u32>>,
    active: VecDeque<Item<W>>,
    inactive: VecDeque<Item<W>>,
    nba: VecDeque<Item<W>>,
    timeq: BTreeMap<u64, Vec<Item<W>>>,
    /// Set once the run must end.
    pub status: Option<Exit>,
    activations: u64,
    /// Zero-delay loop guard (0 = 50 million).
    pub max_activations: u64,
    /// Threads of `final` blocks.
    pub finals: Vec<u32>,
    /// The statically scheduled part of the design (one evaluation of the generated schedule),
    /// run when the active and inactive regions have drained, before the NBA region (the order
    /// of `carc-interp`'s scheduled mode, `sched.rs` `pending_static`).
    pub static_eval: Option<fn(&mut W, &mut Kernel<W>)>,
    /// Set by dynamic code when it writes something the static part reads.
    pub static_dirty: bool,
}

impl<W> Kernel<W> {
    /// A kernel for a design with `ncells` variable cells.
    pub fn new(ctx: Context, ncells: usize) -> Self {
        Kernel {
            ctx,
            th: Vec::new(),
            waiters: Vec::new(),
            free_waiters: Vec::new(),
            cell_waiters: (0..ncells).map(|_| Vec::new()).collect(),
            active: VecDeque::new(),
            inactive: VecDeque::new(),
            nba: VecDeque::new(),
            timeq: BTreeMap::new(),
            status: None,
            activations: 0,
            max_activations: 200_000,
            finals: Vec::new(),
            static_eval: None,
            static_dirty: false,
        }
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
        });
        (self.th.len() - 1) as u32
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
        self.active.push_back(Item::Run(tid));
    }

    /// A thread finished for good (`initial`, `final`).
    pub fn end(&mut self, tid: u32) {
        self.th[tid as usize].alive = false;
    }

    /// `subscribe`: the thread waits for any of `terms`.
    pub fn subscribe(&mut self, tid: u32, terms: Vec<Term>) {
        let m = &mut self.th[tid as usize];
        m.epoch += 1;
        let epoch = m.epoch;
        let wid = self.free_waiters.pop().unwrap_or(self.waiters.len() as u32);
        for t in &terms {
            let l = &mut self.cell_waiters[t.cell as usize];
            if !l.contains(&wid) {
                l.push(wid);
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

    /// Does anything wait on this cell? (Generated stores skip `notify` when not.)
    #[inline(always)]
    pub fn watched(&self, cell: u32) -> bool {
        !self.cell_waiters[cell as usize].is_empty()
    }

    /// A store changed `cell` (now `now`): wake the threads whose terms fire.
    pub fn notify(&mut self, cell: u32, now: &BitVec) {
        if self.cell_waiters[cell as usize].len() == 1 {
            let w = self.cell_waiters[cell as usize][0];
            self.check_waiter(w, cell, now);
            self.sweep(cell);
            return;
        }
        let mut ids = self.cell_waiters[cell as usize].clone();
        // Resumed coroutines first, in creation order, then the statically triggered
        // `always @(...)` blocks, last-defined first.
        let th = &self.th;
        let ws = &self.waiters;
        ids.sort_by_key(|w| match &ws[*w as usize] {
            Some(wt) => {
                if th[wt.thread as usize].static_always {
                    (1u8, usize::MAX - wt.thread as usize)
                } else {
                    (0u8, wt.thread as usize)
                }
            }
            None => (2, *w as usize),
        });
        for w in ids {
            self.check_waiter(w, cell, now);
        }
        self.sweep(cell);
    }

    /// Drop the ids of vacated waiters from a cell's list and recycle their slots.
    fn sweep(&mut self, cell: u32) {
        let ws = &self.waiters;
        self.cell_waiters[cell as usize].retain(|w| ws[*w as usize].is_some());
    }

    fn check_waiter(&mut self, wid: u32, cell: u32, now: &BitVec) {
        let Some(mut w) = self.waiters[wid as usize].take() else {
            return;
        };
        let m = &self.th[w.thread as usize];
        if !m.alive || m.epoch != w.epoch {
            self.free_waiters.push(wid);
            return;
        }
        let mut fire = false;
        for t in &mut w.terms {
            if t.cell != cell {
                continue;
            }
            let cur = if t.width == 0 {
                now.clone()
            } else {
                now.sel(t.lsb, t.width)
            };
            let last = std::mem::replace(&mut t.last, cur.clone());
            let bit0 = |v: &BitVec| if v.width() > 0 { v.bit(0) } else { Bit::X };
            let (o, n) = (bit0(&last), bit0(&cur));
            fire |= match t.edge {
                Edge::Change => cur != last,
                Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
                Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
            };
        }
        if fire {
            self.th[w.thread as usize].epoch += 1;
            self.free_waiters.push(wid);
            self.wake(w.thread);
        } else {
            self.waiters[wid as usize] = Some(w);
        }
    }

    /// `#ticks` (already scaled to the time precision): resume the thread later.
    pub fn delay(&mut self, tid: u32, ticks: u64) {
        self.th[tid as usize].queued = true;
        if ticks == 0 {
            self.inactive.push_back(Item::Run(tid));
        } else {
            let t = self.ctx.time + ticks;
            self.timeq.entry(t).or_default().push(Item::Run(tid));
        }
    }

    /// A non-blocking write, applied in the NBA region.
    pub fn nba(&mut self, f: WriteFn<W>) {
        self.nba.push_back(Item::Write(f));
    }

    /// A non-blocking write with a delay.
    pub fn nba_after(&mut self, ticks: u64, f: WriteFn<W>) {
        if ticks == 0 {
            self.nba(f);
        } else {
            let t = self.ctx.time + ticks;
            self.timeq.entry(t).or_default().push(Item::Write(f));
        }
    }

    /// `$finish` / `$stop` executed.
    pub fn finish(&mut self, file: &str, line: i32, stop: bool) {
        use crate::context::FileLine;
        if stop {
            self.ctx
                .print_warn_error("%Error", FileLine::new(file, line), "Verilog $stop");
            self.ctx.print(b"Aborting...\n");
            self.ctx.got_error = true;
            self.ctx.got_finish = true;
            self.status = Some(Exit::Stop);
        } else {
            self.ctx.finish(FileLine::new(file, line));
            self.status.get_or_insert(Exit::Finish);
        }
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

    /// Record an error and end the run.
    pub fn fail(&mut self, msg: String) {
        self.status.get_or_insert(Exit::Error(msg));
    }

    fn run_thread(&mut self, w: &mut W, tid: u32) {
        self.th[tid as usize].queued = false;
        if !self.th[tid as usize].alive {
            return;
        }
        self.activations += 1;
        let limit = if self.max_activations == 0 {
            50_000_000
        } else {
            self.max_activations
        };
        if self.activations > limit {
            let t = self.ctx.time;
            self.fail(format!(
                "time step at {t} exceeded {limit} thread activations (zero-delay loop?)"
            ));
            return;
        }
        let (f, inst) = {
            let m = &self.th[tid as usize];
            (m.run, m.inst)
        };
        f(w, self, Tc { tid, inst });
    }

    fn exec_item(&mut self, w: &mut W, it: Item<W>) {
        match it {
            Item::Run(t) => self.run_thread(w, t),
            Item::Write(f) => f(w, self),
        }
    }

    fn settle(&mut self, w: &mut W) {
        loop {
            if self
                .status
                .as_ref()
                .is_some_and(|s| matches!(s, Exit::Error(_)))
            {
                return;
            }
            if let Some(it) = self.active.pop_front() {
                self.exec_item(w, it);
            } else if !self.inactive.is_empty() {
                let q = std::mem::take(&mut self.inactive);
                self.active.extend(q);
            } else if self.static_dirty && self.static_eval.is_some() {
                self.static_dirty = false;
                if let Some(f) = self.static_eval {
                    f(w, self);
                }
            } else if !self.nba.is_empty() {
                let q = std::mem::take(&mut self.nba);
                for it in q {
                    self.exec_item(w, it);
                }
            } else {
                return;
            }
        }
    }

    /// Run the static `eval` (and whatever it wakes) to quiescence once, as a model's `eval()`
    /// does: the entry point for a design that is entirely static, driven from outside.
    pub fn eval_static(&mut self, w: &mut W) {
        self.static_dirty = true;
        self.settle(w);
    }

    /// Run the model to completion (after the generated init code created and woke the threads).
    pub fn run(&mut self, w: &mut W) -> Exit {
        loop {
            self.settle(w);
            if self.status.is_some() {
                break;
            }
            let Some(t) = self.timeq.keys().next().copied() else {
                break;
            };
            let items = self.timeq.remove(&t).unwrap_or_default();
            self.ctx.time = t;
            self.activations = 0;
            for it in items {
                match it {
                    Item::Run(tid) => self.active.push_back(Item::Run(tid)),
                    Item::Write(f) => self.nba.push_back(Item::Write(f)),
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
            if matches!(self.status, Some(Exit::Error(_))) {
                break;
            }
        }
        self.status.clone().unwrap_or(Exit::Quiescent)
    }
}
