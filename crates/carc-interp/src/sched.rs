// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The stratified event scheduler, threads, waits and stores.
//!
//! Regions (IEEE 1800-2023 section 4.4): Active, Inactive, NBA, Observed (no events are ever
//! scheduled here: assertions are evaluated inline), Reactive, Re-Inactive, Re-NBA, Postponed.
//! The scan always restarts from the first non-empty region in that order, so Reactive events that
//! trigger design events go back to Active.

use crate::bitvec::{Bit, BitVec};
use crate::interp::*;
use crate::value::*;
use carc_ir::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub(crate) enum Outcome {
    Suspended,
    Done(Value),
}

enum OpRes {
    Next,
    Pushed,
}

impl<'d> Interp<'d> {
    // ----------------------------------------------------------------------------------
    // Frames
    // ----------------------------------------------------------------------------------

    pub(crate) fn local_defaults(&self, body: &Body) -> Vec<Value> {
        body.locals
            .iter()
            .map(|l| default_value(&self.d.types, l.ty, self.opts.x_initial))
            .collect()
    }

    pub(crate) fn body_of(&self, owner: Owner, id: BodyId) -> &'d Body {
        match owner {
            Owner::Def(d) => &self.d.defs[d].bodies[id],
            Owner::Pkg(p) => &self.d.packages[p].bodies[id],
        }
    }

    pub(crate) fn fresh_frame(&self, owner: Owner, inst: InstId, body: &'d Body) -> Frame<'d> {
        Frame {
            owner,
            body,
            inst,
            func: None,
            block: body.entry,
            pc: 0,
            vals: vec![Value::Void; body.values.len()],
            locals: Rc::new(RefCell::new(self.local_defaults(body))),
            ret_to: None,
            copyout: Vec::new(),
            fork_resume: None,
        }
    }

    /// Evaluate the constants of a body so event expressions with constant indices resolve.
    fn prefill_consts(&self, fr: &mut Frame<'d>) {
        for (id, vd) in fr.body.values.iter_enumerated() {
            if let Op::Const(c) = &vd.op {
                fr.vals[id.index()] = coerce(&self.d.types, vd.ty, from_const(c));
            }
        }
    }

    pub(crate) fn snapshot(fr: &Frame<'d>) -> Frame<'d> {
        Frame {
            owner: fr.owner,
            body: fr.body,
            inst: fr.inst,
            func: fr.func,
            block: fr.block,
            pc: fr.pc,
            vals: fr.vals.clone(),
            locals: fr.locals.clone(),
            ret_to: None,
            copyout: Vec::new(),
            fork_resume: None,
        }
    }

    pub(crate) fn tfactor(&self, inst: InstId) -> u64 {
        let def = &self.d.defs[self.d.insts[inst].def];
        let e = i32::from(def.time_unit.0) - i32::from(self.d.timescale.precision.0);
        if e > 0 {
            10u64.saturating_pow(e as u32)
        } else {
            1
        }
    }

    // ----------------------------------------------------------------------------------
    // Stores and change notification
    // ----------------------------------------------------------------------------------

    pub(crate) fn store(&mut self, loc: &Loc, pty: PTy, v: Value, driver: Option<usize>) {
        let v = self.coerce_pty(pty, v);
        match &loc.root {
            Root::Local(rc, i) => set_steps(&mut rc.borrow_mut()[*i], &loc.steps, v),
            Root::Cell(c) => self.store_cell(*c, &loc.steps, v, driver),
        }
    }

    fn store_cell(&mut self, c: usize, steps: &[Step], v: Value, driver: Option<usize>) {
        let old = (!self.cells[c].waiters.is_empty()).then(|| self.cells[c].value.clone());
        let cell = &mut self.cells[c];
        if cell.forced {
            let cur = cell.value.clone();
            set_steps(cell.shadow.get_or_insert(cur), steps, v);
            return;
        }
        let only_bits = steps.iter().all(|s| matches!(s, Step::Bits(..)));
        match (driver, cell.net.as_mut(), &cell.value) {
            (Some(drv), Some(net), Value::Bits(cur)) if only_bits => {
                let w = cur.width();
                let pos = match net.drivers.iter().position(|d| d.0 == drv) {
                    Some(p) => p,
                    None => {
                        net.drivers.push((drv, BitVec::all_z(w)));
                        net.drivers.len() - 1
                    }
                };
                let mut sv = Value::Bits(net.drivers[pos].1.clone());
                set_steps(&mut sv, steps, v);
                if let Value::Bits(b) = sv {
                    net.drivers[pos].1 = b;
                }
                let r = resolve_net(net.resolution, &net.drivers, cur);
                let ty = cell.ty;
                cell.value = coerce(&self.d.types, ty, Value::Bits(r));
            }
            _ => set_steps(&mut cell.value, steps, v),
        }
        self.notify(c, old);
    }

    fn notify(&mut self, c: usize, old: Option<Value>) {
        let Some(old) = old else { return };
        if self.cells[c].value == old {
            return;
        }
        let mut ids = self.cells[c].waiters.clone();
        if self.opts.wake_verilator_order {
            // Resumed coroutines (an `initial` waiting mid-body) first, in creation order, then
            // the statically triggered `always @(...)` blocks, last-defined first.
            let key = |this: &Self, w: usize| match &this.waiters[w] {
                Some(wt) => {
                    let st = this.meta[wt.thread]
                        .proc_info
                        .as_ref()
                        .is_some_and(|p| p.kind == ProcKindX::Always && p.sens.is_some());
                    if st {
                        (1u8, usize::MAX - wt.thread)
                    } else {
                        (0u8, wt.thread)
                    }
                }
                None => (2, w),
            };
            ids.sort_by_key(|w| key(self, *w));
        }
        for w in ids {
            self.check_waiter(w, c);
        }
        let waiters = &self.waiters;
        self.cells[c].waiters.retain(|w| waiters[*w].is_some());
    }

    fn check_waiter(&mut self, wid: usize, c: usize) {
        let Some(mut w) = self.waiters[wid].take() else {
            return;
        };
        let m = &self.meta[w.thread];
        if !m.alive || m.epoch != w.epoch {
            return;
        }
        let mut fire = false;
        for i in 0..w.terms.len() {
            if w.terms[i].cell != c {
                continue;
            }
            let cur = self.get_loc(&w.terms[i].loc);
            let last = std::mem::replace(&mut w.terms[i].last, cur.clone());
            let bit0 = |v: &Value| match v {
                Value::Bits(b) if b.width() > 0 => b.bit(0),
                _ => Bit::X,
            };
            let (o, n) = (bit0(&last), bit0(&cur));
            let mut hit = match w.terms[i].edge {
                Edge::Change | Edge::Event => cur != last,
                Edge::Pos => (o == Bit::Zero && n != Bit::Zero) || (n == Bit::One && o != Bit::One),
                Edge::Neg => (o == Bit::One && n != Bit::One) || (n == Bit::Zero && o != Bit::Zero),
            };
            if hit && let Some((body, inst, owner)) = w.terms[i].iff {
                let b = self.body_of(owner, body);
                hit = match self.run_sync(owner, inst, b) {
                    Ok(Value::Bits(v)) => v.truth() == Bit::One,
                    _ => false,
                };
            }
            fire |= hit;
        }
        if fire {
            self.meta[w.thread].epoch += 1;
            self.wake(w.thread);
        } else {
            self.waiters[wid] = Some(w);
        }
    }

    pub(crate) fn wake(&mut self, tid: usize) {
        let m = &mut self.meta[tid];
        if !m.alive || m.queued {
            return;
        }
        m.queued = true;
        if m.program {
            self.regions.reactive.push_back(Item::Run(tid));
        } else {
            self.regions.active.push_back(Item::Run(tid));
        }
    }

    pub(crate) fn subscribe(&mut self, tid: usize, terms: Vec<TermW>) {
        self.meta[tid].epoch += 1;
        let epoch = self.meta[tid].epoch;
        let wid = self.waiters.len();
        for t in &terms {
            if !self.cells[t.cell].waiters.contains(&wid) {
                self.cells[t.cell].waiters.push(wid);
            }
        }
        self.waiters.push(Some(Waiter {
            thread: tid,
            epoch,
            terms,
        }));
    }

    pub(crate) fn subscribe_cells(&mut self, tid: usize, cells: &[usize]) {
        let terms = cells
            .iter()
            .map(|&c| TermW {
                cell: c,
                loc: Loc {
                    root: Root::Cell(c),
                    steps: vec![],
                },
                edge: Edge::Change,
                last: self.cells[c].value.clone(),
                iff: None,
            })
            .collect();
        self.subscribe(tid, terms);
    }

    fn event_terms(&self, env: &Env, ev: &EventExpr, owner: Owner) -> Res<Vec<TermW>> {
        let mut out = Vec::new();
        for t in &ev.terms {
            let Some((loc, _)) = self.resolve(env, &t.place)? else {
                continue;
            };
            let Root::Cell(c) = loc.root else {
                return Err("unsupported: event on a local variable".into());
            };
            out.push(TermW {
                cell: c,
                last: self.get_loc(&loc),
                loc,
                edge: t.edge,
                iff: t.iff.map(|b| (b, env.inst, owner)),
            });
        }
        Ok(out)
    }

    // ----------------------------------------------------------------------------------
    // Static read sets
    // ----------------------------------------------------------------------------------

    fn root_cell_of(&self, inst: InstId, pkg: Option<PkgId>, p: &Place) -> Option<usize> {
        match p {
            Place::Var(v) => Some(match pkg {
                Some(pk) => self.pkg_cells[pk.index()][v.index()],
                None => self.inst_cells[inst.index()][v.index()],
            }),
            Place::Hier(path, v) => {
                let i = self.walk(inst, path)?;
                Some(self.inst_cells[i.index()][v.index()])
            }
            Place::Pkg(pk, v) => Some(self.pkg_cells[pk.index()][v.index()]),
            _ => None,
        }
    }

    fn place_roots<'p>(p: &'p Place, out: &mut Vec<&'p Place>) {
        match p {
            Place::Concat(ps) => ps.iter().for_each(|q| Self::place_roots(q, out)),
            q => {
                if let Some(r) = q.root() {
                    out.push(r);
                }
            }
        }
    }

    /// Cells read and written by a body, including called functions.
    pub(crate) fn collect_rw(
        &self,
        owner: Owner,
        inst: InstId,
        body: &'d Body,
        reads: &mut HashSet<usize>,
        writes: &mut HashSet<usize>,
        seen: &mut HashSet<usize>,
    ) {
        if !seen.insert(body as *const Body as usize) {
            return;
        }
        let pkg = match owner {
            Owner::Pkg(p) => Some(p),
            Owner::Def(_) => None,
        };
        for (_, vd) in body.values.iter_enumerated() {
            let mut roots = Vec::new();
            match &vd.op {
                Op::Read(p) | Op::Triggered(p) => {
                    Self::place_roots(p, &mut roots);
                    for r in roots {
                        if let Some(c) = self.root_cell_of(inst, pkg, r) {
                            reads.insert(c);
                        }
                    }
                }
                Op::Write { place, .. } => {
                    Self::place_roots(place, &mut roots);
                    for r in roots {
                        if let Some(c) = self.root_cell_of(inst, pkg, r) {
                            writes.insert(c);
                        }
                    }
                }
                Op::Call { callee, .. } => {
                    let target = match callee {
                        Callee::Func(f) => Some((owner, inst, *f)),
                        Callee::Pkg(p, f) => Some((Owner::Pkg(*p), inst, *f)),
                        Callee::Hier(path, f) => self
                            .walk(inst, path)
                            .map(|i| (Owner::Def(self.d.insts[i].def), i, *f)),
                        Callee::Method(..) => None,
                    };
                    if let Some((o, i, f)) = target {
                        let func = match o {
                            Owner::Def(d) => &self.d.defs[d].funcs[f],
                            Owner::Pkg(p) => &self.d.packages[p].funcs[f],
                        };
                        let b = self.body_of(o, func.body);
                        self.collect_rw(o, i, b, reads, writes, seen);
                    }
                }
                _ => {}
            }
        }
    }

    // ----------------------------------------------------------------------------------
    // Net resolution, force/release
    // ----------------------------------------------------------------------------------

    fn force_loc(&mut self, loc: &Loc, pty: PTy, v: Value) {
        let v = self.coerce_pty(pty, v);
        match &loc.root {
            Root::Local(rc, i) => set_steps(&mut rc.borrow_mut()[*i], &loc.steps, v),
            Root::Cell(c) => {
                let old =
                    (!self.cells[*c].waiters.is_empty()).then(|| self.cells[*c].value.clone());
                let cell = &mut self.cells[*c];
                cell.forced = false;
                set_steps(&mut cell.value, &loc.steps, v);
                cell.forced = true;
                cell.shadow = None;
                self.notify(*c, old);
            }
        }
    }

    fn release_loc(&mut self, loc: &Loc) {
        let Root::Cell(c) = loc.root else { return };
        let old = (!self.cells[c].waiters.is_empty()).then(|| self.cells[c].value.clone());
        let cell = &mut self.cells[c];
        if !cell.forced {
            return;
        }
        cell.forced = false;
        let shadow = cell.shadow.take();
        if let (Some(net), Value::Bits(cur)) = (&cell.net, &cell.value)
            && !net.drivers.is_empty()
        {
            let r = resolve_net(net.resolution, &net.drivers, cur);
            cell.value = Value::Bits(r);
        } else if let Some(s) = shadow {
            // A variable keeps the forced value until the next procedural write (LRM 10.6.2);
            // writes made while forced are discarded, so the value stays.
            let _ = s;
        }
        self.notify(c, old);
    }

    // ----------------------------------------------------------------------------------
    // Threads
    // ----------------------------------------------------------------------------------

    pub(crate) fn new_thread(&mut self, m: Meta<'d>) -> usize {
        self.meta.push(m);
        self.frames.push(Vec::new());
        self.meta.len() - 1
    }

    pub(crate) fn kill(&mut self, tid: usize) {
        if !self.meta[tid].alive {
            return;
        }
        self.meta[tid].alive = false;
        self.meta[tid].epoch += 1;
        let kids = std::mem::take(&mut self.meta[tid].children);
        for k in kids {
            self.kill(k);
        }
        self.child_finished(tid);
    }

    fn child_finished(&mut self, tid: usize) {
        if let Some(g) = self.meta[tid].group.take() {
            let grp = &mut self.groups[g];
            grp.remaining = grp.remaining.saturating_sub(1);
            let wake = match grp.join {
                JoinKind::Join => grp.remaining == 0,
                JoinKind::JoinAny => !std::mem::replace(&mut grp.woke, true),
                JoinKind::JoinNone => false,
            };
            let parent = grp.parent;
            if wake {
                self.wake(parent);
            }
        }
    }

    pub(crate) fn run_thread(&mut self, tid: usize) -> Res<()> {
        self.meta[tid].queued = false;
        if !self.meta[tid].alive {
            return Ok(());
        }
        self.activations += 1;
        let limit = if self.opts.max_activations == 0 {
            50_000_000
        } else {
            self.opts.max_activations
        };
        if self.activations > limit {
            return Err(format!(
                "time step at {} exceeded {limit} thread activations (zero-delay loop?)",
                self.ctx.time
            ));
        }
        let mut frames = std::mem::take(&mut self.frames[tid]);
        if frames.is_empty() {
            let Some(pi) = self.meta[tid].proc_info.clone() else {
                return Ok(());
            };
            frames.push(self.fresh_frame(Owner::Def(pi.def), pi.inst, pi.body));
        }
        self.meta[tid].running = true;
        let out = self.exec(tid, &mut frames);
        self.meta[tid].running = false;
        match out? {
            Outcome::Suspended => self.frames[tid] = frames,
            Outcome::Done(_) => self.thread_done(tid)?,
        }
        Ok(())
    }

    fn thread_done(&mut self, tid: usize) -> Res<()> {
        if self.meta[tid].group.is_some() {
            self.meta[tid].alive = false;
            self.child_finished(tid);
            return Ok(());
        }
        let Some(pi) = self.meta[tid].proc_info.clone() else {
            self.meta[tid].alive = false;
            return Ok(());
        };
        match pi.kind {
            ProcKindX::Initial | ProcKindX::Final => self.meta[tid].alive = false,
            ProcKindX::Always => match pi.sens {
                Some(ev) => self.arm_explicit(tid, &pi, ev)?,
                None => self.wake(tid),
            },
            ProcKindX::Comb => {
                if pi.implicit_cells.is_empty() {
                    self.meta[tid].alive = false;
                } else {
                    self.subscribe_cells(tid, &pi.implicit_cells);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn arm_explicit(
        &mut self,
        tid: usize,
        pi: &ProcInfo<'d>,
        ev: &'d EventExpr,
    ) -> Res<()> {
        let mut fr = self.fresh_frame(Owner::Def(pi.def), pi.inst, pi.body);
        self.prefill_consts(&mut fr);
        let terms = self.event_terms(&fr.env(), ev, Owner::Def(pi.def))?;
        self.subscribe(tid, terms);
        Ok(())
    }

    /// Run a body to completion in the calling context (initialisers, `iff` guards, `wait`
    /// conditions). Blocking constructs are an error.
    pub(crate) fn run_sync(&mut self, owner: Owner, inst: InstId, body: &'d Body) -> Res<Value> {
        let mut frames = vec![self.fresh_frame(owner, inst, body)];
        match self.exec(0, &mut frames)? {
            Outcome::Done(v) => Ok(v),
            Outcome::Suspended => Err("blocking construct in a synchronous evaluation".into()),
        }
    }

    fn delay_ticks(&self, inst: InstId, v: &Value) -> u64 {
        let f = self.tfactor(inst);
        match v {
            Value::Bits(b) => b.to_u64().unwrap_or(0).saturating_mul(f),
            Value::Real(r) => (r * f as f64).round().max(0.0) as u64,
            _ => 0,
        }
    }

    // ----------------------------------------------------------------------------------
    // Execution
    // ----------------------------------------------------------------------------------

    pub(crate) fn exec(&mut self, tid: usize, frames: &mut Vec<Frame<'d>>) -> Res<Outcome> {
        loop {
            if !self.meta[tid].alive && tid != 0 {
                return Ok(Outcome::Done(Value::Void));
            }
            let top = frames.len() - 1;
            let body: &'d Body = frames[top].body;
            let blk = &body.blocks[frames[top].block];
            if frames[top].pc < blk.ops.len() {
                let vid = blk.ops[frames[top].pc];
                frames[top].pc += 1;
                match self.exec_op(tid, frames, vid)? {
                    OpRes::Next | OpRes::Pushed => {}
                }
                continue;
            }
            // Terminator.
            let loc = blk.term_loc;
            match &blk.term {
                Terminator::Jump(b) => {
                    if self.enter(frames, *b) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Branch {
                    cond,
                    then_,
                    else_,
                    x_is,
                } => {
                    let t = frames[top].vals[cond.index()].bits()?.truth();
                    let go = match t {
                        Bit::One => *then_,
                        Bit::Zero => *else_,
                        _ => match x_is {
                            XBranch::Else => *else_,
                            XBranch::Then => *then_,
                        },
                    };
                    if self.enter(frames, go) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Switch {
                    value,
                    cases,
                    default,
                    mode,
                    check,
                } => {
                    let go = self.pick_case(&frames[top], *value, cases, *mode)?;
                    let target = match go {
                        Some(b) => b,
                        None => {
                            if matches!(check, UniqPrio::Unique | UniqPrio::Priority) {
                                let fl = self.fileline(loc);
                                self.ctx.warn(
                                    carcilator_rt::context::FileLine::new(&fl.0, fl.1),
                                    "case statement has no matching item and no default",
                                );
                            }
                            *default
                        }
                    };
                    if self.enter(frames, target) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Return(v) => {
                    let val = match v {
                        Some(v) => frames[top].vals[v.index()].clone(),
                        None => Value::Void,
                    };
                    if let Some(out) = self.do_return(tid, frames, val)? {
                        return Ok(out);
                    }
                }
                Terminator::Delay { amount, resume } => {
                    let inst = frames[top].inst;
                    let ticks = self.delay_ticks(inst, &frames[top].vals[amount.index()]);
                    frames[top].block = *resume;
                    frames[top].pc = 0;
                    let m = &mut self.meta[tid];
                    m.queued = true;
                    let prog = m.program;
                    if ticks == 0 {
                        let q = if prog {
                            &mut self.regions.re_inactive
                        } else {
                            &mut self.regions.inactive
                        };
                        q.push_back(Item::Run(tid));
                    } else {
                        let t = self.ctx.time + ticks;
                        self.timeq.entry(t).or_default().push(Item::Run(tid));
                    }
                    return Ok(Outcome::Suspended);
                }
                Terminator::Wait { event, resume } => {
                    let owner = frames[top].owner;
                    let terms = self.event_terms(&frames[top].env(), event, owner)?;
                    frames[top].block = *resume;
                    frames[top].pc = 0;
                    self.subscribe(tid, terms);
                    return Ok(Outcome::Suspended);
                }
                Terminator::WaitCond { cond_body, resume } => {
                    let (owner, inst) = (frames[top].owner, frames[top].inst);
                    let b = self.body_of(owner, *cond_body);
                    let v = self.run_sync(owner, inst, b)?;
                    if v.bits()?.truth() == Bit::One {
                        if self.enter(frames, *resume) {
                            return Ok(Outcome::Done(Value::Void));
                        }
                    } else {
                        let (mut r, mut w, mut s) =
                            (HashSet::new(), HashSet::new(), HashSet::new());
                        self.collect_rw(owner, inst, b, &mut r, &mut w, &mut s);
                        let mut cells: Vec<usize> = r.into_iter().collect();
                        cells.sort_unstable();
                        // Stay on this terminator: the thread re-evaluates the condition on wake.
                        self.subscribe_cells(tid, &cells);
                        return Ok(Outcome::Suspended);
                    }
                }
                Terminator::Fork {
                    branches,
                    join,
                    resume,
                } => {
                    if self.do_fork(tid, frames, branches, *join, *resume) {
                        return Ok(Outcome::Suspended);
                    }
                }
                Terminator::Disable(t) => {
                    if let Some(out) = self.do_disable(tid, frames, *t)? {
                        return Ok(out);
                    }
                }
                Terminator::Finish(k) => {
                    match k {
                        FinishKind::Finish(l) => self.do_finish(loc, *l, false),
                        FinishKind::Stop(l) => self.do_finish(loc, *l, true),
                    }
                    return Ok(Outcome::Done(Value::Void));
                }
                Terminator::Assert {
                    cond, pass, fail, ..
                } => {
                    let t = frames[top].vals[cond.index()].bits()?.truth();
                    let go = if t == Bit::One { *pass } else { *fail };
                    if self.enter(frames, go) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Unreachable => {
                    return Err(format!("reached an unreachable terminator at {:?}", loc));
                }
            }
        }
    }

    /// Jump to a block. Returns true if this thread is a fork child that reached its join block.
    fn enter(&mut self, frames: &mut [Frame<'d>], b: BlockId) -> bool {
        let fr = frames.last_mut().expect("frame");
        fr.block = b;
        fr.pc = 0;
        fr.fork_resume == Some(b)
    }

    fn pick_case(
        &self,
        fr: &Frame<'d>,
        value: ValueId,
        cases: &[(CaseLabel, BlockId)],
        mode: CaseMode,
    ) -> Res<Option<BlockId>> {
        let v = fr.vals[value.index()].bits()?;
        let vs = self
            .d
            .types
            .bits_info(fr.body.values[value].ty)
            .is_some_and(|i| i.signed);
        for (label, target) in cases {
            for it in &label.items {
                let hit = match it {
                    CaseItem::Value(x) => {
                        let l = fr.vals[x.index()].bits()?;
                        match mode {
                            CaseMode::Case => v.case_eq(l).bit(0) == Bit::One,
                            CaseMode::CaseZ => v.casez_match(l),
                            CaseMode::CaseX => v.casex_match(l),
                            CaseMode::Inside => v.wild_eq(l).bit(0) == Bit::One,
                        }
                    }
                    CaseItem::Range(lo, hi) => {
                        let (lo, hi) = (fr.vals[lo.index()].bits()?, fr.vals[hi.index()].bits()?);
                        v.ge(lo, vs).and(&v.le(hi, vs)).bit(0) == Bit::One
                    }
                };
                if hit {
                    return Ok(Some(*target));
                }
            }
        }
        Ok(None)
    }

    fn do_return(
        &mut self,
        tid: usize,
        frames: &mut Vec<Frame<'d>>,
        val: Value,
    ) -> Res<Option<Outcome>> {
        let done = frames.pop().expect("frame");
        if frames.is_empty() || done.func.is_none() {
            frames.clear();
            return Ok(Some(Outcome::Done(val)));
        }
        let drv = self.meta[tid].driver;
        for c in &done.copyout {
            let v = done.locals.borrow()[c.local].clone();
            self.store(&c.loc, c.ty, v, drv);
        }
        if let Some(r) = done.ret_to {
            let caller = frames.last_mut().expect("caller");
            let ty = caller.body.values[r].ty;
            caller.vals[r.index()] = coerce(&self.d.types, ty, val);
        }
        Ok(None)
    }

    fn do_fork(
        &mut self,
        tid: usize,
        frames: &mut [Frame<'d>],
        branches: &[BlockId],
        join: JoinKind,
        resume: BlockId,
    ) -> bool {
        let top = frames.len() - 1;
        let gid = self.groups.len();
        self.groups.push(Group {
            remaining: branches.len(),
            join,
            parent: tid,
            woke: false,
        });
        let (program, driver) = (self.meta[tid].program, self.meta[tid].driver);
        for &b in branches {
            let mut f = Self::snapshot(&frames[top]);
            f.block = b;
            f.pc = 0;
            f.fork_resume = Some(resume);
            let cid = self.new_thread(Meta {
                alive: true,
                program,
                driver,
                group: Some(gid),
                ..Meta::default()
            });
            self.frames[cid] = vec![f];
            self.meta[tid].children.push(cid);
            self.wake(cid);
        }
        frames[top].block = resume;
        frames[top].pc = 0;
        join != JoinKind::JoinNone && !branches.is_empty()
    }

    fn do_disable(
        &mut self,
        tid: usize,
        frames: &mut Vec<Frame<'d>>,
        t: Target,
    ) -> Res<Option<Outcome>> {
        match t {
            Target::ForkChildren => {
                let kids = std::mem::take(&mut self.meta[tid].children);
                for k in kids {
                    self.kill(k);
                }
                Ok(None)
            }
            Target::Process(p) => {
                let inst = frames.last().expect("frame").inst;
                let victim = (1..self.meta.len()).find(|&i| {
                    self.meta[i].alive && self.meta[i].proc_key == Some((inst, p.index()))
                });
                match victim {
                    Some(v) if v == tid => Ok(Some(Outcome::Done(Value::Void))),
                    Some(v) => {
                        self.kill(v);
                        Ok(None)
                    }
                    None => Ok(None),
                }
            }
            Target::Func(f) => {
                if let Some(i) = frames
                    .iter()
                    .rposition(|fr| fr.func.is_some_and(|(_, ff)| ff == f))
                {
                    frames.truncate(i + 1);
                    return self.do_return(tid, frames, Value::Void);
                }
                Ok(None)
            }
        }
    }

    // ----------------------------------------------------------------------------------
    // Ops with effects
    // ----------------------------------------------------------------------------------

    fn exec_op(&mut self, tid: usize, frames: &mut Vec<Frame<'d>>, vid: ValueId) -> Res<OpRes> {
        let top = frames.len() - 1;
        let body: &'d Body = frames[top].body;
        let vd = &body.values[vid];
        match &vd.op {
            Op::Write { place, value, kind } => {
                self.exec_write(tid, &frames[top], place, *value, *kind)?;
            }
            Op::Call { callee, args } => {
                self.do_call(tid, frames, vid, callee, args)?;
                return Ok(OpRes::Pushed);
            }
            Op::SysCall(f, args) => {
                let v = self.exec_sys(tid, &frames[top], vd, f, args)?;
                frames[top].vals[vid.index()] = v;
            }
            Op::Trigger(p) | Op::NbTrigger(p) => {
                let env = frames[top].env();
                if let Some((loc, pty)) = self.resolve(&env, p)? {
                    let prev = match self.get_loc(&loc) {
                        Value::Event { count, .. } => count,
                        _ => 0,
                    };
                    let ev = Value::Event {
                        count: prev + 1,
                        time: self.ctx.time,
                    };
                    if matches!(vd.op, Op::Trigger(_)) {
                        self.store(&loc, pty, ev, None);
                    } else {
                        let w = PendingWrite {
                            loc,
                            ty: pty,
                            value: ev,
                            driver: None,
                        };
                        self.queue_nba(tid, w);
                    }
                }
            }
            Op::Agg { .. } => {
                return Err("unsupported: queue / dynamic array / associative array".into());
            }
            Op::New { .. } => return Err("unsupported: new (classes, dynamic arrays)".into()),
            Op::Dpi(..) => return Err("unsupported: DPI import call".into()),
            _ => {
                let v = self.eval_pure(&frames[top].env(), vd)?;
                frames[top].vals[vid.index()] = v;
            }
        }
        Ok(OpRes::Next)
    }

    fn queue_nba(&mut self, tid: usize, w: PendingWrite) {
        if self.meta[tid].program {
            self.regions.re_nba.push_back(Item::Write(w));
        } else {
            self.regions.nba.push_back(Item::Write(w));
        }
    }

    fn exec_write(
        &mut self,
        tid: usize,
        fr: &Frame<'d>,
        place: &Place,
        value: ValueId,
        kind: WriteKind,
    ) -> Res<()> {
        let env = fr.env();
        let val = fr.vals[value.index()].clone();
        let drv = self.meta[tid].driver;
        // Concatenation lvalue: split the value, first element most significant.
        if let Place::Concat(parts) = place {
            let b = val.bits()?.clone();
            let mut resolved = Vec::new();
            for p in parts {
                resolved.push(self.resolve(&env, p)?);
            }
            let mut at: i64 = resolved
                .iter()
                .map(|r| r.as_ref().map_or(0, |(_, t)| i64::from(self.pty_width(*t))))
                .sum();
            for (loc, t) in resolved.into_iter().flatten() {
                let w = self.pty_width(t);
                at -= i64::from(w);
                self.apply_write(tid, kind, &env, loc, t, Value::Bits(b.sel(at, w)), drv)?;
            }
            return Ok(());
        }
        let Some((loc, pty)) = self.resolve(&env, place)? else {
            return Ok(());
        };
        self.apply_write(tid, kind, &env, loc, pty, val, drv)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_write(
        &mut self,
        tid: usize,
        kind: WriteKind,
        env: &Env,
        loc: Loc,
        pty: PTy,
        val: Value,
        drv: Option<usize>,
    ) -> Res<()> {
        match kind {
            WriteKind::Blocking | WriteKind::ProcAssign => self.store(&loc, pty, val, drv),
            WriteKind::ProcDeassign => {}
            WriteKind::Force => self.force_loc(&loc, pty, val),
            WriteKind::Release => self.release_loc(&loc),
            WriteKind::NonBlocking { delay } => {
                let w = PendingWrite {
                    loc,
                    ty: pty,
                    value: val,
                    driver: drv,
                };
                let ticks = match delay {
                    Some(d) => self.delay_ticks(env.inst, &env.vals[d.index()]),
                    None => 0,
                };
                if ticks == 0 {
                    self.queue_nba(tid, w);
                } else {
                    let t = self.ctx.time + ticks;
                    self.timeq.entry(t).or_default().push(Item::Write(w));
                }
            }
        }
        Ok(())
    }

    fn do_call(
        &mut self,
        tid: usize,
        frames: &mut Vec<Frame<'d>>,
        vid: ValueId,
        callee: &Callee,
        args: &[carc_ir::Arg],
    ) -> Res<()> {
        let top = frames.len() - 1;
        let (owner, inst, fid) = match callee {
            Callee::Func(f) => (frames[top].owner, frames[top].inst, *f),
            Callee::Pkg(p, f) => (Owner::Pkg(*p), frames[top].inst, *f),
            Callee::Hier(path, f) => {
                let i = self
                    .walk(frames[top].inst, path)
                    .ok_or("unresolvable hierarchical call")?;
                (Owner::Def(self.d.insts[i].def), i, *f)
            }
            Callee::Method(..) => return Err("unsupported: class method call".into()),
        };
        let func: &'d Func = match owner {
            Owner::Def(d) => &self.d.defs[d].funcs[fid],
            Owner::Pkg(p) => &self.d.packages[p].funcs[fid],
        };
        let body = self.body_of(owner, func.body);
        let locals = match func.lifetime {
            Lifetime::Automatic => Rc::new(RefCell::new(self.local_defaults(body))),
            Lifetime::Static => {
                let code = match owner {
                    Owner::Def(d) => d.index() * 2,
                    Owner::Pkg(p) => p.index() * 2 + 1,
                };
                let key = (inst.index(), code, fid.index());
                if !self.statics.contains_key(&key) {
                    let l = Rc::new(RefCell::new(self.local_defaults(body)));
                    self.statics.insert(key, l);
                }
                self.statics[&key].clone()
            }
        };
        let mut copyout = Vec::new();
        {
            let env = frames[top].env();
            for (k, a) in args.iter().enumerate() {
                let Some(&param) = body.params.get(k) else {
                    return Err(format!("call to {} passes too many arguments", func.name));
                };
                let pty = body.locals[param].ty;
                match a {
                    carc_ir::Arg::Val(v) => {
                        let val = coerce(&self.d.types, pty, env.vals[v.index()].clone());
                        locals.borrow_mut()[param.index()] = val;
                    }
                    carc_ir::Arg::Place(p) => {
                        if let Some((loc, t)) = self.resolve(&env, p)? {
                            if body.locals[param].dir != Some(ArgDir::Output) {
                                let cur = self.get_loc(&loc);
                                locals.borrow_mut()[param.index()] =
                                    coerce(&self.d.types, pty, cur);
                            }
                            copyout.push(CopyOut {
                                loc,
                                ty: t,
                                local: param.index(),
                            });
                        }
                    }
                }
            }
        }
        let mut f = self.fresh_frame_with(owner, inst, body, locals);
        f.func = Some((owner, fid));
        f.ret_to = Some(vid);
        f.copyout = copyout;
        let _ = tid;
        frames.push(f);
        Ok(())
    }

    fn fresh_frame_with(
        &self,
        owner: Owner,
        inst: InstId,
        body: &'d Body,
        locals: Rc<RefCell<Vec<Value>>>,
    ) -> Frame<'d> {
        Frame {
            owner,
            body,
            inst,
            func: None,
            block: body.entry,
            pc: 0,
            vals: vec![Value::Void; body.values.len()],
            locals,
            ret_to: None,
            copyout: Vec::new(),
            fork_resume: None,
        }
    }

    // ----------------------------------------------------------------------------------
    // Top level
    // ----------------------------------------------------------------------------------

    /// Run the design to completion.
    pub fn run(&mut self) -> ExitStatus {
        match self.run_inner() {
            Err(e) => ExitStatus::Error(e),
            Ok(()) => self.finish.clone().unwrap_or(ExitStatus::Quiescent),
        }
    }

    fn run_inner(&mut self) -> Res<()> {
        self.init_vars()?;
        self.spawn_all()?;
        loop {
            self.settle()?;
            self.postponed()?;
            if self.finish.is_some() {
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
                    Item::Run(tid) => {
                        if self.meta[tid].program {
                            self.regions.reactive.push_back(Item::Run(tid));
                        } else {
                            self.regions.active.push_back(Item::Run(tid));
                        }
                    }
                    Item::Write(w) => self.regions.nba.push_back(Item::Write(w)),
                }
            }
        }
        self.run_finals()
    }

    fn init_vars(&mut self) -> Res<()> {
        let d = self.d;
        for (pid, p) in d.packages.iter_enumerated() {
            for (vid, v) in p.vars.iter_enumerated() {
                if let Some(b) = v.init {
                    let inst = d.tops.first().copied().ok_or("design has no top")?;
                    let val = self.run_sync(Owner::Pkg(pid), inst, &p.bodies[b])?;
                    let c = self.pkg_cells[pid.index()][vid.index()];
                    self.cells[c].value = coerce(&d.types, v.ty, val);
                }
            }
        }
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            for (vid, v) in def.vars.iter_enumerated() {
                if let Some(b) = v.init {
                    let val = self.run_sync(Owner::Def(inst.def), iid, &def.bodies[b])?;
                    let c = self.inst_cells[iid.index()][vid.index()];
                    self.cells[c].value = coerce(&d.types, v.ty, val);
                }
            }
        }
        Ok(())
    }

    fn spawn_all(&mut self) -> Res<()> {
        let d = self.d;
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            let program = def.kind == DefKind::Program;
            for (pid, p) in def.procs.iter_enumerated() {
                let (kind, sens) = match (&p.kind, &p.sens) {
                    (ProcKind::Initial, _) => (ProcKindX::Initial, None),
                    (ProcKind::Final, _) => (ProcKindX::Final, None),
                    (ProcKind::ContAssign, _) => (ProcKindX::Comb, None),
                    (_, Sensitivity::Explicit(ev)) => (ProcKindX::Always, Some(ev)),
                    (ProcKind::Always | ProcKind::AlwaysFF, Sensitivity::None) => {
                        (ProcKindX::Always, None)
                    }
                    _ => (ProcKindX::Comb, None),
                };
                let body = &def.bodies[p.body];
                let excl = p.kind == ProcKind::AlwaysComb;
                let driver = (p.kind == ProcKind::ContAssign).then(|| self.fresh_driver());
                self.spawn(
                    iid,
                    inst.def,
                    body,
                    kind,
                    sens,
                    excl,
                    program,
                    driver,
                    Some((iid, pid.index())),
                )?;
            }
            for pb in &inst.ports {
                if let PortBinding::Connect { conn, .. } = pb {
                    let Some(parent) = inst.parent else {
                        return Err("port connection on an instance without a parent".into());
                    };
                    let pdef = d.insts[parent].def;
                    let body = &d.defs[pdef].bodies[*conn];
                    let driver = Some(self.fresh_driver());
                    let pprog = d.defs[pdef].kind == DefKind::Program;
                    self.spawn(
                        parent,
                        pdef,
                        body,
                        ProcKindX::Comb,
                        None,
                        false,
                        pprog,
                        driver,
                        None,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn fresh_driver(&mut self) -> usize {
        self.next_driver += 1;
        self.next_driver
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &mut self,
        inst: InstId,
        def: DefId,
        body: &'d Body,
        kind: ProcKindX,
        sens: Option<&'d EventExpr>,
        exclude_writes: bool,
        program: bool,
        driver: Option<usize>,
        key: Option<(InstId, usize)>,
    ) -> Res<()> {
        let mut implicit_cells = Vec::new();
        if kind == ProcKindX::Comb {
            let (mut r, mut w, mut s) = (HashSet::new(), HashSet::new(), HashSet::new());
            self.collect_rw(Owner::Def(def), inst, body, &mut r, &mut w, &mut s);
            if exclude_writes {
                r.retain(|c| !w.contains(c));
            }
            implicit_cells = r.into_iter().collect();
            implicit_cells.sort_unstable();
        }
        let pi = ProcInfo {
            inst,
            def,
            body,
            kind,
            sens,
            implicit_cells,
        };
        let tid = self.new_thread(Meta {
            alive: true,
            program,
            driver,
            proc_info: Some(pi.clone()),
            proc_key: key,
            ..Meta::default()
        });
        match (kind, sens) {
            (ProcKindX::Final, _) => {
                self.meta[tid].alive = false;
                self.finals.push(tid);
                self.meta[tid].proc_info = Some(pi);
            }
            (ProcKindX::Always, Some(ev)) => self.arm_explicit(tid, &pi, ev)?,
            _ => self.wake(tid),
        }
        Ok(())
    }

    fn run_finals(&mut self) -> Res<()> {
        self.ctx.executing_final = true;
        for tid in std::mem::take(&mut self.finals) {
            let Some(pi) = self.meta[tid].proc_info.clone() else {
                continue;
            };
            self.meta[tid].alive = true;
            let mut frames = vec![self.fresh_frame(Owner::Def(pi.def), pi.inst, pi.body)];
            self.exec(tid, &mut frames)?;
        }
        Ok(())
    }

    fn settle(&mut self) -> Res<()> {
        loop {
            if let Some(it) = self.regions.active.pop_front() {
                self.exec_item(it)?;
            } else if !self.regions.inactive.is_empty() {
                let q = std::mem::take(&mut self.regions.inactive);
                self.regions.active.extend(q);
            } else if !self.regions.nba.is_empty() {
                let q = std::mem::take(&mut self.regions.nba);
                for it in q {
                    self.exec_item(it)?;
                }
            } else if let Some(it) = self.regions.reactive.pop_front() {
                self.exec_item(it)?;
            } else if !self.regions.re_inactive.is_empty() {
                let q = std::mem::take(&mut self.regions.re_inactive);
                self.regions.reactive.extend(q);
            } else if !self.regions.re_nba.is_empty() {
                let q = std::mem::take(&mut self.regions.re_nba);
                for it in q {
                    self.exec_item(it)?;
                }
            } else {
                return Ok(());
            }
        }
    }

    fn exec_item(&mut self, it: Item) -> Res<()> {
        match it {
            Item::Run(tid) => self.run_thread(tid),
            Item::Write(w) => {
                self.store(&w.loc, w.ty, w.value, w.driver);
                Ok(())
            }
        }
    }
}

/// Resolve the drivers of a net bit by bit (IEEE 1800-2023 section 28.12 for the strength-free
/// subset: `wire`/`tri`, `wand`, `wor`, `tri0`, `tri1`, `trireg`).
pub(crate) fn resolve_net(res: Resolution, drivers: &[(usize, BitVec)], prev: &BitVec) -> BitVec {
    let w = prev.width();
    let mut out = BitVec::zero(w);
    for i in 0..w {
        let bits: Vec<Bit> = drivers.iter().map(|d| d.1.bit(i)).collect();
        let has = |b: Bit| bits.contains(&b);
        let any_unknown = has(Bit::X);
        let b = match res {
            Resolution::Wand => {
                if has(Bit::Zero) {
                    Bit::Zero
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::One) {
                    Bit::One
                } else {
                    Bit::Z
                }
            }
            Resolution::Wor => {
                if has(Bit::One) {
                    Bit::One
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::Zero) {
                    Bit::Zero
                } else {
                    Bit::Z
                }
            }
            _ => {
                let known: Vec<Bit> = bits.iter().copied().filter(|b| *b != Bit::Z).collect();
                if known.is_empty() {
                    Bit::Z
                } else if known.iter().all(|b| *b == known[0]) && known[0] != Bit::X {
                    known[0]
                } else {
                    Bit::X
                }
            }
        };
        let b = match (res, b) {
            (Resolution::Tri0, Bit::Z) => Bit::Zero,
            (Resolution::Tri1, Bit::Z) => Bit::One,
            (Resolution::Trireg, Bit::Z) => prev.bit(i),
            (_, b) => b,
        };
        out.set_bit(i, b);
    }
    out
}
