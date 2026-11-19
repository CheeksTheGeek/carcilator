// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The stratified event scheduler, threads, waits and stores.
//!
//! Regions (IEEE 1800-2023 section 4.4): Active, Inactive, NBA, Observed (no events are ever
//! scheduled here: assertions are evaluated inline), Reactive, Re-Inactive, Re-NBA, Postponed.
//! The scan always restarts from the first non-empty region in that order, so Reactive events that
//! trigger design events go back to Active.

use crate::bitvec::{Bit, BitVec};
use crate::interp::*;
use crate::pure::eval_pure_op;
use crate::value::*;
use carc_ir::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(crate) enum Outcome {
    Suspended,
    Done(Value),
}

/// Bound on execution-loop iterations in one time step; an infinite loop without a delay or event
/// control fails with an error instead of hanging.
const MAX_STEPS_PER_TIME_STEP: u64 = 400_000_000;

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
            Owner::Class(c) => &self.d.classes[c].bodies[id],
        }
    }

    pub(crate) fn func_of(&self, owner: Owner, id: FuncId) -> &'d Func {
        match owner {
            Owner::Def(d) => &self.d.defs[d].funcs[id],
            Owner::Pkg(p) => &self.d.packages[p].funcs[id],
            Owner::Class(c) => &self.d.classes[c].funcs[id],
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
            code: self.code_for(body),
        }
    }

    /// Evaluate the constants of a body so event expressions with constant indices resolve.
    /// Compute the plain reads of a body that an event term depends on, in order; reads whose
    /// operands are not available yet are skipped.
    fn prefill_reads(&self, fr: &mut Frame<'d>) {
        for (id, vd) in fr.body.values.iter_enumerated() {
            if let Op::Read(p) = &vd.op
                && let Ok(Some((loc, _))) = self.resolve(&fr.env(), p)
            {
                fr.vals[id.index()] = self.get_loc(&loc);
            }
        }
    }

    fn prefill_consts(&self, fr: &mut Frame<'d>) {
        for (id, vd) in fr.body.values.iter_enumerated() {
            match &vd.op {
                Op::Const(c) => {
                    fr.vals[id.index()] = coerce(&self.d.types, vd.ty, from_const(c));
                }
                // Arithmetic on constants (a part-select bound such as `msb - lsb`) is not
                // folded by the elaborator; compute it when every operand is already known.
                Op::Un(_, a) | Op::ZExt(a) | Op::SExt(a) | Op::Trunc(a) | Op::Cast(a)
                    if !matches!(fr.vals[a.index()], Value::Void) =>
                {
                    if let Ok(v) = eval_pure_op(&self.d.types, fr.body, &fr.vals, vd) {
                        fr.vals[id.index()] = v;
                    }
                }
                Op::Bin(_, a, b)
                    if !matches!(fr.vals[a.index()], Value::Void)
                        && !matches!(fr.vals[b.index()], Value::Void) =>
                {
                    if let Ok(v) = eval_pure_op(&self.d.types, fr.body, &fr.vals, vd) {
                        fr.vals[id.index()] = v;
                    }
                }
                _ => {}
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
            code: fr.code,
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
            Root::Local(rc, i) => {
                set_steps(&mut rc.borrow_mut()[*i], &loc.steps, v);
                let h = self.heap_cell;
                if !self.cells[h].waiters.is_empty() {
                    let old = self.cells[h].value.clone();
                    self.heap_ctr += 1;
                    self.cells[h].value = Value::Bits(BitVec::from_u64(64, self.heap_ctr));
                    self.notify(h, Some(old));
                }
            }
            Root::Cell(c) => self.store_cell(*c, &loc.steps, v, driver),
        }
    }

    fn store_cell(&mut self, c: usize, steps: &[Step], v: Value, driver: Option<usize>) {
        // A process's store is a driver only of a variable the processes drive with Z.
        let driver = driver
            .filter(|d| d & PROC_DRIVER == 0 || self.cells[c].net.as_ref().is_some_and(|n| n.proc));
        let old = (!self.cells[c].waiters.is_empty()).then(|| self.cells[c].value.clone());
        let cell = &mut self.cells[c];
        if cell.forced && cell.force_mask.is_none() {
            // A net driver's value is still kept (the forced value stays): a release re-resolves
            // to what the drivers drove meanwhile (Verilator `__VforceRd`).
            if let (Some(drv), Some(net), Value::Bits(cur)) =
                (driver, cell.net.as_mut(), &cell.value)
                && !matches!(net.resolution, Resolution::User(_))
                && steps.iter().all(|s| matches!(s, Step::Bits(..)))
            {
                let w = cur.width();
                let pos = match net.drivers.iter().position(|d| d.0 == drv) {
                    Some(p) => p,
                    None => {
                        net.drivers.push((drv, BitVec::all_z(w)));
                        net.drivers.len() - 1
                    }
                };
                let mut sv = Value::Bits(net.drivers[pos].1.clone());
                set_steps(&mut sv, steps, v.clone());
                if let Value::Bits(b) = sv {
                    net.drivers[pos].1 = b;
                }
            }
            let cur = cell.value.clone();
            set_steps(cell.shadow.get_or_insert(cur), steps, v);
            return;
        }
        // Partly forced: the write lands, then the forced bits are put back.
        let held = cell
            .force_mask
            .clone()
            .filter(|_| cell.forced)
            .map(|m| (m, cell.value.clone()));
        if let (Some(drv), Some(net)) = (driver, cell.net.as_mut())
            && let Resolution::User(f) = net.resolution
            && let Some(home) = net.home
        {
            // LRM 6.6.7: the resolution function sees every driver's value.
            let pos = match net.user.iter().position(|d| d.0 == drv) {
                Some(p) => p,
                None => {
                    net.user
                        .push((drv, default_value(&self.d.types, cell.ty, XInitial::X)));
                    net.user.len() - 1
                }
            };
            set_steps(&mut net.user[pos].1, steps, v);
            let all: Vec<Value> = net.user.iter().map(|d| d.1.clone()).collect();
            let ty = cell.ty;
            match self.call_user_res(home, f, all) {
                Ok(r) => self.cells[c].value = coerce(&self.d.types, ty, r),
                Err(e) => {
                    self.finish.get_or_insert(ExitStatus::Error(e));
                }
            }
            self.restore_forced(c, held);
            self.notify(c, old);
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
                let r = resolve_net(
                    net.resolution,
                    net.two_state,
                    &net.drivers,
                    &self.strengths,
                    cur,
                );
                let ty = cell.ty;
                cell.value = coerce(&self.d.types, ty, Value::Bits(r));
            }
            _ => set_steps(&mut cell.value, steps, v),
        }
        self.restore_forced(c, held);
        self.notify(c, old);
    }

    /// Put the forced bits of a partly forced cell back after a write.
    fn restore_forced(&mut self, c: usize, held: Option<(BitVec, Value)>) {
        if let Some((mask, Value::Bits(h))) = held
            && let Value::Bits(nv) = &self.cells[c].value
        {
            self.cells[c].value = Value::Bits(nv.merge_masked(&h, &mask));
        }
    }

    /// The bits of cell `c` that `steps` selects, as a mask of the cell's width (`None` when the
    /// cell is not a bit vector or the steps do not select bits of it).
    fn step_mask(&self, c: usize, steps: &[Step], sel_w: u32) -> Option<BitVec> {
        let Value::Bits(cur) = &self.cells[c].value else {
            return None;
        };
        if steps.is_empty() || !steps.iter().all(|s| matches!(s, Step::Bits(..))) {
            return None;
        }
        let mut m = Value::Bits(BitVec::zero(cur.width()));
        set_steps(&mut m, steps, Value::Bits(BitVec::ones(sel_w)));
        match m {
            Value::Bits(b) => Some(b),
            _ => None,
        }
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

    /// `--x-initial-edge` (V3SchedTrigger): wake every process waiting on a trigger once, as if
    /// each had seen an edge at initialisation.
    pub(crate) fn fire_initial_edges(&mut self) {
        for wid in 0..self.waiters.len() {
            let Some(w) = self.waiters[wid].take() else {
                continue;
            };
            let m = &self.meta[w.thread];
            if !m.alive || m.epoch != w.epoch {
                continue;
            }
            self.meta[w.thread].snap = Some(w.terms.iter().map(|t| t.last.clone()).collect());
            self.meta[w.thread].snap_locs = Some(w.terms.iter().map(|t| t.loc.clone()).collect());
            self.meta[w.thread].epoch += 1;
            self.wake(w.thread);
        }
    }

    /// Lane v9-t0e (IEEE 1800-2023 6.6, 4.9.1, 4.7, 9.4.2 Table 9-2): the edge controls armed at
    /// time 0 on a net that settles to a known constant. The net starts at z (x for a variable a
    /// continuous assignment drives), the constant arrives with the time-0 settle, and z/x -> 0 is a
    /// negedge, z/x -> 1 a posedge: the block is taken to have been armed before the assignment ran.
    /// Returns `(waiter, thread, epoch, term)` of every such term; call before the first settle.
    /// `CARC_NO_T0_CONST_EDGE=1` and `--x-initial 0` turn it off.
    pub(crate) fn t0_const_edges(&mut self) -> Vec<(usize, usize, u64, usize)> {
        if !matches!(self.opts.x_initial, XInitial::X) || crate::t0const::disabled() {
            return Vec::new();
        }
        let mut cand: Vec<(usize, usize, u64, usize, usize, Edge)> = Vec::new();
        for (wid, w) in self.waiters.iter().enumerate() {
            let Some(w) = w else { continue };
            for (ti, t) in w.terms.iter().enumerate() {
                if matches!(t.edge, Edge::Pos | Edge::Neg)
                    && t.loc.steps.is_empty()
                    && matches!(t.loc.root, Root::Cell(c) if c == t.cell)
                {
                    cand.push((wid, w.thread, w.epoch, ti, t.cell, t.edge));
                }
            }
        }
        if cand.is_empty() {
            return Vec::new();
        }
        let an = carc_analyze::analyze_design(self.d, carc_analyze::AnalysisOptions::lean());
        // the analysis names cells like this interpreter (packages, then every instance's variables)
        let same = self.d.insts.iter_enumerated().all(|(iid, inst)| {
            (0..self.d.defs[inst.def].vars.len()).all(|v| {
                an.global.inst_cells[iid.index()][v].index() == self.inst_cells[iid.index()][v]
            })
        });
        if !same {
            return Vec::new();
        }
        let mut sc = crate::t0const::SettledConst::new(self.d, &an);
        let mut out = Vec::new();
        for (wid, thread, epoch, ti, cell, edge) in cand {
            let Some(b) = sc.bit0(cell) else { continue };
            if (edge == Edge::Pos && b == 1) || (edge == Edge::Neg && b == 0) {
                out.push((wid, thread, epoch, ti));
            }
        }
        out
    }

    /// Wake the waiters [`Interp::t0_const_edges`] found, after the first settle, unless something
    /// woke them already (their epoch moved) or their `iff` guard is false.
    pub(crate) fn fire_t0_const_edges(&mut self, due: Vec<(usize, usize, u64, usize)>) {
        for (wid, thread, epoch, ti) in due {
            let Some(w) = self.waiters.get(wid).and_then(|w| w.as_ref()) else {
                continue;
            };
            if w.thread != thread || w.epoch != epoch {
                continue;
            }
            let m = &self.meta[thread];
            if !m.alive || m.epoch != epoch {
                continue;
            }
            if let Some((body, inst, owner)) = w.terms[ti].iff {
                let b = self.body_of(owner, body);
                let hit = match self.run_sync(owner, inst, b) {
                    Ok(Value::Bits(v)) => v.truth() == Bit::One,
                    _ => false,
                };
                if !hit {
                    continue;
                }
            }
            let Some(w) = self.waiters[wid].take() else {
                continue;
            };
            self.meta[w.thread].snap = Some(w.terms.iter().map(|t| t.last.clone()).collect());
            self.meta[w.thread].snap_locs = Some(w.terms.iter().map(|t| t.loc.clone()).collect());
            self.meta[w.thread].epoch += 1;
            self.wake(w.thread);
        }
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
        if fire && w.rearm {
            self.meta[w.thread].epoch += 1;
            let tid = w.thread;
            if let Some(pi) = self.meta[tid].proc_info.clone()
                && let Some(ev) = pi.sens
                && let Err(e) = self.arm_explicit(tid, &pi, ev)
            {
                self.finish.get_or_insert(ExitStatus::Error(e));
            }
        } else if fire {
            self.meta[w.thread].snap = Some(w.terms.iter().map(|t| t.last.clone()).collect());
            self.meta[w.thread].snap_locs = Some(w.terms.iter().map(|t| t.loc.clone()).collect());
            self.meta[w.thread].epoch += 1;
            self.wake(w.thread);
        } else {
            self.waiters[wid] = Some(w);
        }
    }

    /// Wake a parent whose `join`/`join_any` a finishing child satisfied. Verilator resumes the
    /// joining parent inline, before the sibling threads of the same trigger run, so an active
    /// thread goes to the front of the queue.
    fn wake_joined(&mut self, tid: usize) {
        let m = &self.meta[tid];
        let plain = m.alive
            && !m.queued
            && m.sched_key.is_none()
            && !m.observed
            && !m.program
            && m.proc_info
                .as_ref()
                .is_none_or(|p| p.kind != ProcKindX::Comb);
        if plain {
            let g = m.run_gen;
            self.meta[tid].queued = true;
            self.regions.active.push_front(Item::Run(tid, g));
        } else {
            self.wake(tid);
        }
    }

    pub(crate) fn wake(&mut self, tid: usize) {
        let m = &mut self.meta[tid];
        if !m.alive || m.queued {
            return;
        }
        m.queued = true;
        if let Some(k) = m.sched_key {
            self.pending_static.insert(k, tid);
        } else if m.observed {
            self.regions.observed.push_back(Item::Run(tid, m.run_gen));
        } else if m.program {
            self.regions.reactive.push_back(Item::Run(tid, m.run_gen));
        } else if m
            .proc_info
            .as_ref()
            .is_some_and(|p| p.kind == ProcKindX::Comb)
        {
            let late = m.proc_info.as_ref().is_some_and(|p| p.always_comb);
            let q = if late {
                &mut self.regions.comb_late
            } else {
                &mut self.regions.comb
            };
            q.push_back(Item::Run(tid, m.run_gen));
        } else {
            self.regions.active.push_back(Item::Run(tid, m.run_gen));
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
            rearm: false,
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
            let c = match loc.root {
                Root::Cell(c) => c,
                // A frame local or an object field: woken by any local store (`store`).
                Root::Local(..) => self.heap_cell,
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
        self.collect_rw_ex(owner, inst, body, reads, writes, seen, false);
    }

    /// [`Self::collect_rw`]; with `heap`, a read through an object handle (a class property, an
    /// event of an object) adds the heap cell, which every store into the heap notifies, so a
    /// condition over an object is re-evaluated when any object changes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect_rw_ex(
        &self,
        owner: Owner,
        inst: InstId,
        body: &'d Body,
        reads: &mut HashSet<usize>,
        writes: &mut HashSet<usize>,
        seen: &mut HashSet<usize>,
        heap: bool,
    ) {
        if !seen.insert(body as *const Body as usize) {
            return;
        }
        let pkg = match owner {
            Owner::Pkg(p) => Some(p),
            Owner::Def(_) | Owner::Class(_) => None,
        };
        for (_, vd) in body.values.iter_enumerated() {
            let mut roots = Vec::new();
            match &vd.op {
                Op::Read(p) | Op::Triggered(p) => {
                    Self::place_roots(p, &mut roots);
                    for r in roots {
                        if let Some(c) = self.root_cell_of(inst, pkg, r) {
                            reads.insert(c);
                        } else if heap {
                            reads.insert(self.heap_cell);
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
                        Callee::Method(_, c, f) | Callee::Static(c, f) => {
                            Some((Owner::Class(*c), inst, *f))
                        }
                        // Dispatch target unknown statically: reads through handles are not tracked.
                        Callee::Virtual(..) => None,
                    };
                    if let Some((o, i, f)) = target {
                        let func = self.func_of(o, f);
                        let b = self.body_of(o, func.body);
                        self.collect_rw_ex(o, i, b, reads, writes, seen, heap);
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
                let sel_w = match &v {
                    Value::Bits(b) => Some(b.width()),
                    _ => None,
                };
                let region = sel_w.and_then(|w| self.step_mask(*c, &loc.steps, w));
                let cell = &mut self.cells[*c];
                // A select of a bit vector forces only those bits; anything else the whole cell.
                cell.force_mask = match (region, cell.forced, cell.force_mask.take()) {
                    (Some(r), true, Some(m)) => Some(m.or_mask(&r)),
                    (Some(_), true, None) => None,
                    (Some(r), false, _) => Some(r),
                    (None, _, _) => None,
                };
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
        if !self.cells[c].forced {
            return;
        }
        // Releasing a select of a bit vector frees only those bits.
        let w = match &self.cells[c].value {
            Value::Bits(b) => b.width(),
            _ => 0,
        };
        let sel_w = loc_width(&loc.steps).unwrap_or(w);
        if let Some(region) = self.step_mask(c, &loc.steps, sel_w) {
            let cell = &mut self.cells[c];
            let all = BitVec::ones(w);
            let rest = cell.force_mask.take().unwrap_or(all).and_not_mask(&region);
            if !rest.is_zero() {
                // Still partly forced: a net re-resolves its released bits; a variable keeps its
                // value until the next write (LRM 10.6.2).
                let held = cell.value.clone();
                cell.force_mask = Some(rest.clone());
                if let (Some(net), Value::Bits(cur)) = (&cell.net, &cell.value)
                    && !net.drivers.is_empty()
                {
                    let r = resolve_net(
                        net.resolution,
                        net.two_state,
                        &net.drivers,
                        &self.strengths,
                        cur,
                    );
                    cell.value = Value::Bits(r);
                    self.restore_forced(c, Some((rest, held)));
                }
                self.notify(c, old);
                return;
            }
        }
        let cell = &mut self.cells[c];
        cell.force_mask = None;
        cell.forced = false;
        let shadow = cell.shadow.take();
        if let (Some(net), Value::Bits(cur)) = (&cell.net, &cell.value)
            && !net.drivers.is_empty()
        {
            let r = resolve_net(
                net.resolution,
                net.two_state,
                &net.drivers,
                &self.strengths,
                cur,
            );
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
            // A finished thread's own forked children keep running (LRM 9.3.2); a kill of
            // its ancestor (`disable fork`) still reaches them.
            let kids = std::mem::take(&mut self.meta[tid].children);
            for k in kids {
                self.kill(k);
            }
            return;
        }
        self.meta[tid].alive = false;
        self.prog_dirty |= self.meta[tid].prog_inst.is_some();
        self.meta[tid].killed = true;
        self.meta[tid].epoch += 1;
        let kids = std::mem::take(&mut self.meta[tid].children);
        for k in kids {
            self.kill(k);
        }
        self.proc_ended(tid);
        self.child_finished(tid);
    }

    fn child_finished(&mut self, tid: usize) {
        // A parent in `wait fork` goes on when its last child ends.
        if let Some(p) = self.meta[tid].parent
            && self.meta[p].wait_fork
            && !self.meta[p]
                .children
                .iter()
                .any(|&c| c != tid && self.meta[c].alive)
        {
            self.meta[p].wait_fork = false;
            self.wake_joined(p);
        }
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
                self.wake_joined(parent);
            }
        }
    }

    pub(crate) fn run_thread(&mut self, tid: usize) -> Res<()> {
        self.meta[tid].queued = false;
        if !self.meta[tid].alive {
            return Ok(());
        }
        if self.meta[tid].suspended {
            self.meta[tid].susp_pending = true;
            return Ok(());
        }
        // a violation report flush point (LRM 12.5.3.1): the process resumes
        if !self.viol.is_empty() {
            self.viol.retain(|e| e.0 != tid);
        }
        if let Some(locs) = self.meta[tid].snap_locs.take() {
            self.meta[tid].snap = Some(locs.iter().map(|l| self.get_loc(l)).collect());
        }
        self.activations += 1;
        if let Some(st) = self.stat_runs.as_mut() {
            *st.runs.entry(tid).or_insert(0) += 1;
            st.total += 1;
            if st.total.is_multiple_of(1 << 18) {
                self.stat_dump("activations");
            }
        }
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
            self.meta[tid].scopes.clear();
            frames.push(self.fresh_frame(Owner::Def(pi.def), pi.inst, pi.body));
        }
        self.meta[tid].running = true;
        self.finish_at_entry = self.finish.is_some();
        let outer_rng = self.ctx.rng_enter(tid as u32 + 1);
        let out = self.exec(tid, &mut frames);
        self.ctx.cur_rng = outer_rng;
        let out = out.map_err(|e| {
            // Name the process the error came from (the last op it ran).
            let Some(f) = frames.last() else { return e };
            let blk = &f.body.blocks[f.block];
            let vid = blk.ops[f.pc.saturating_sub(1).min(blk.ops.len().saturating_sub(1))..]
                .first()
                .copied();
            match vid {
                Some(v) if !e.contains("(at ") => {
                    let (file, line) = self.fileline(f.body.values[v].loc);
                    format!("{e} (near {file}:{line})")
                }
                _ => e,
            }
        });
        self.meta[tid].running = false;
        match out? {
            Outcome::Suspended => {
                self.meta[tid].snap = None;
                self.meta[tid].snap_locs = None;
                self.frames[tid] = frames;
            }
            Outcome::Done(_) => self.thread_done(tid)?,
        }
        Ok(())
    }

    /// A thread with a `process` object ended: bump the object's version so `await` re-checks.
    fn proc_ended(&mut self, tid: usize) {
        let Some(Value::Handle(Some(o))) = self.meta[tid].proc_obj.clone() else {
            return;
        };
        let cur = match o.fields.borrow().get(1) {
            Some(Value::Bits(b)) => b.to_i64(true).unwrap_or(0),
            _ => return,
        };
        let loc = Loc {
            root: Root::Local(o.fields.clone(), 1),
            steps: vec![],
        };
        self.store(
            &loc,
            PTy::Raw(32, true),
            Value::Bits(BitVec::from_i64(32, cur + 1)),
            None,
        );
    }

    /// LRM 24.3: when every `initial` procedure of a program instance has reached its end, the
    /// program terminates all descendant threads of those procedures (a root thread has no
    /// parent; a fork branch has one).
    fn prog_reap(&mut self) {
        let mut done: Vec<usize> = Vec::new();
        for m in self.meta.iter().filter(|m| m.alive) {
            if let Some(pi) = m.prog_inst
                && !done.contains(&pi)
                && !self
                    .meta
                    .iter()
                    .any(|r| r.alive && r.prog_inst == Some(pi) && r.parent.is_none())
            {
                done.push(pi);
            }
        }
        for pi in done {
            for t in 1..self.meta.len() {
                if self.meta[t].prog_inst == Some(pi) && self.meta[t].alive {
                    self.kill(t);
                }
            }
        }
    }

    fn thread_done(&mut self, tid: usize) -> Res<()> {
        self.prog_dirty |= self.meta[tid].prog_inst.is_some();
        if self.meta[tid].group.is_some() {
            self.meta[tid].alive = false;
            self.proc_ended(tid);
            // `$finish` in a fork branch ends it without its `done()`: the joining parent is
            // never resumed (Verilator `AstFinishFork`).
            if !std::mem::take(&mut self.meta[tid].finished_in_fork) {
                self.child_finished(tid);
            }
            return Ok(());
        }
        let Some(pi) = self.meta[tid].proc_info.clone() else {
            self.meta[tid].alive = false;
            self.proc_ended(tid);
            return Ok(());
        };
        match pi.kind {
            ProcKindX::Initial | ProcKindX::Final => {
                self.meta[tid].alive = false;
                self.proc_ended(tid);
            }
            ProcKindX::Always if self.finish.is_some() => self.meta[tid].alive = false,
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
        let mut terms = match self.event_terms(&fr.env(), ev, Owner::Def(pi.def)) {
            Ok(t) => t,
            Err(_) => {
                // A term through a class handle (`always @ec.e`) needs the handle read first.
                self.prefill_reads(&mut fr);
                // pure arithmetic on what was just read (`@(posedge v[ix])`: the index is a cast
                // of the variable `ix`)
                self.prefill_consts(&mut fr);
                match self.event_terms(&fr.env(), ev, Owner::Def(pi.def)) {
                    Ok(t) => t,
                    Err(e) if e.contains("null object") => {
                        // Wait for the handle to be set, then evaluate the terms (`always
                        // @(h.ev)` before `h = new`).
                        let mut cells: Vec<usize> = fr
                            .body
                            .values
                            .iter()
                            .filter_map(|vd| match &vd.op {
                                Op::Read(p) => self.root_cell_of(pi.inst, None, p),
                                _ => None,
                            })
                            .collect();
                        cells.sort_unstable();
                        cells.dedup();
                        self.subscribe_cells(tid, &cells);
                        if let Some(Some(w)) = self.waiters.last_mut() {
                            w.rearm = true;
                        }
                        return Ok(());
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        let snap = self.meta[tid].snap.take();
        // `always @*` (LRM 9.2.2.2.2) re-arms on the values it has now: what its own body wrote
        // while it ran is not an event for it, as for the implicit sensitivity of `always_comb`.
        let snap = snap.filter(|_| !pi.body.no_time0);
        let mut cells = Vec::new();
        if let Some(snap) = snap
            && snap.len() == terms.len()
        {
            for (t, v) in terms.iter_mut().zip(snap) {
                t.last = v;
                cells.push(t.cell);
            }
        }
        self.subscribe(tid, terms);
        if !cells.is_empty() {
            let wid = self.waiters.len() - 1;
            cells.sort_unstable();
            cells.dedup();
            for c in cells {
                self.check_waiter(wid, c);
            }
        }
        Ok(())
    }

    /// Run a body to completion in the calling context (initialisers, `iff` guards, `wait`
    /// conditions). Blocking constructs are an error.
    /// Run a user nettype resolution function on the driver values (LRM 6.6.7).
    pub(crate) fn call_user_res(
        &mut self,
        (owner, inst): (Owner, InstId),
        f: FuncId,
        drivers: Vec<Value>,
    ) -> Res<Value> {
        let func = self.func_of(owner, f);
        let body = self.body_of(owner, func.body);
        let fr = self.fresh_frame(owner, inst, body);
        if let Some(p) = body.params.first() {
            fr.locals.borrow_mut()[p.index()] = Value::Array(drivers);
        }
        let mut frames = vec![fr];
        match self.exec(0, &mut frames)? {
            Outcome::Done(v) => Ok(v),
            Outcome::Suspended => Err("blocking construct in a resolution function".into()),
        }
    }

    /// Time-zero activation of every user nettype resolution function (an empty driver array
    /// for undriven nets, LRM 6.6.7).
    pub(crate) fn init_user_nets(&mut self) -> Res<()> {
        for c in 0..self.cells.len() {
            let Some(NetInfo {
                resolution: Resolution::User(f),
                home: Some(home),
                ..
            }) = self.cells[c].net
            else {
                continue;
            };
            let r = self.call_user_res(home, f, Vec::new())?;
            let ty = self.cells[c].ty;
            self.cells[c].value = coerce(&self.d.types, ty, r);
        }
        Ok(())
    }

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
            if tid != 0 && !self.meta[tid].alive {
                return Ok(Outcome::Done(Value::Void));
            }
            self.steps += 1;
            if self.steps > MAX_STEPS_PER_TIME_STEP {
                return Err(format!(
                    "time step at {} executed more than {MAX_STEPS_PER_TIME_STEP} statements \
                     without advancing time (zero-delay loop?)",
                    self.ctx.time
                ));
            }
            let top = frames.len() - 1;
            if let Some(seg) = frames[top]
                .code
                .and_then(|c| c.seg(frames[top].block, frames[top].pc))
            {
                match seg(&mut crate::native::Exec::new(self, tid, frames))? {
                    crate::native::SegExit::Next => {}
                    crate::native::SegExit::ThreadDone => return Ok(Outcome::Done(Value::Void)),
                }
                continue;
            }
            let body: &'d Body = frames[top].body;
            let blk = &body.blocks[frames[top].block];
            if frames[top].pc < blk.ops.len() {
                let vid = blk.ops[frames[top].pc];
                frames[top].pc += 1;
                let had_finish = self.finish.is_some();
                let r = self.exec_op(tid, frames, vid).map_err(|e| {
                    let (f, l) = self.fileline(body.values[vid].loc);
                    format!("{e} (at {f}:{l})")
                })?;
                match r {
                    OpRes::Next | OpRes::Pushed => {}
                }
                // `$finish` outside a loop lets the rest of the straight-line code run, but in a
                // loop Verilator leaves it (the loop tests `gotFinish`; t_while_finish,
                // t_timing_finish2), so a thread that finishes inside a cycle ends at once.
                if !had_finish && self.finish.is_some() && self.meta[tid].finished_in_fork {
                    return Ok(Outcome::Done(Value::Void));
                }
                if !had_finish
                    && tid != 0
                    && !self.finish_at_entry
                    && self.finish.is_some()
                    && frames.iter().any(|f| on_cycle(f.body, f.block))
                {
                    return Ok(Outcome::Done(Value::Void));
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
                    if check.checks_overlap()
                        && carc_ir::switch_may_overlap(frames[top].body, cases, *mode)
                        && self.count_case_hits(&frames[top], *value, cases, *mode)? > 1
                        && self.ctx.assert_ctl_get(
                            carcilator_rt::assertctl::AssertQuery::AnyOn,
                            0,
                            0,
                        ) != 0
                    {
                        let fl = self.fileline(loc);
                        self.report_viol(tid, &fl, check.overlap_msg());
                    }
                    let target = match go {
                        Some(b) => b,
                        None => {
                            // A VIOLATION_CASE check runs only while any assertion is on
                            // (`VerilatedContext::assertOn()`).
                            if check.reports_no_match()
                                && self.ctx.assert_ctl_get(
                                    carcilator_rt::assertctl::AssertQuery::AnyOn,
                                    0,
                                    0,
                                ) != 0
                            {
                                let fl = self.fileline(loc);
                                self.report_viol(tid, &fl, check.no_match_msg());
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
                    let (prog, run_gen) = (m.program, m.run_gen);
                    if ticks == 0 {
                        let q = if prog {
                            &mut self.regions.re_inactive
                        } else {
                            &mut self.regions.inactive
                        };
                        q.push_back(Item::Run(tid, run_gen));
                    } else if let Some(t) = self.ctx.time.checked_add(ticks) {
                        self.timeq
                            .entry(t)
                            .or_default()
                            .push(Item::Run(tid, run_gen));
                    }
                    // else: a delay past the end of simulated time (LRM 9.4.1: a negative amount
                    // is a huge unsigned one) never expires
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
                        self.collect_rw_ex(owner, inst, b, &mut r, &mut w, &mut s, true);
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
                Terminator::WaitFork { resume } => {
                    if self.meta[tid].children.iter().any(|&c| self.meta[c].alive) {
                        self.meta[tid].wait_fork = true;
                        frames[top].block = *resume;
                        frames[top].pc = 0;
                        return Ok(Outcome::Suspended);
                    }
                    if self.enter(frames, *resume) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Disable(t) => {
                    if let Some(out) = self.do_disable(tid, frames, *t)? {
                        return Ok(out);
                    }
                }
                Terminator::ScopeEnter { scope, body, exit } => {
                    let depth = frames.len() - 1;
                    let inst = frames[depth].inst;
                    let sc = &mut self.meta[tid].scopes;
                    sc.retain(|e| !(e.scope == *scope && e.depth == depth && e.inst == inst));
                    sc.push(ScopeEntry {
                        scope: *scope,
                        depth,
                        exit: *exit,
                        inst,
                    });
                    if self.enter(frames, *body) {
                        return Ok(Outcome::Done(Value::Void));
                    }
                }
                Terminator::Finish(k) => {
                    self.finish_in_fork(tid, &frames[top]);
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
    pub(crate) fn enter(&mut self, frames: &mut [Frame<'d>], b: BlockId) -> bool {
        let fr = frames.last_mut().expect("frame");
        fr.block = b;
        fr.pc = 0;
        fr.fork_resume == Some(b)
    }

    /// A `unique`/`priority` violation of process `tid`: pending until the time step ends.
    fn report_viol(&mut self, tid: usize, fl: &(String, i32), msg: &'static str) {
        if std::env::var_os("CARC_IMMEDIATE_UNIQUE").is_some() {
            self.ctx
                .warn(carcilator_rt::context::FileLine::new(&fl.0, fl.1), msg);
        } else {
            self.viol.push((tid, fl.0.to_string(), fl.1, msg));
        }
    }

    /// How many arms of the switch match `value` (an arm with several matching items counts once).
    fn count_case_hits(
        &self,
        fr: &Frame<'d>,
        value: ValueId,
        cases: &[(CaseLabel, BlockId)],
        mode: CaseMode,
    ) -> Res<usize> {
        let mut n = 0;
        for c in cases {
            if self
                .pick_case(fr, value, std::slice::from_ref(c), mode)?
                .is_some()
            {
                n += 1;
            }
        }
        Ok(n)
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
        let depth = frames.len();
        self.meta[tid].scopes.retain(|e| e.depth < depth);
        if frames.is_empty() || done.func.is_none() {
            frames.clear();
            return Ok(Some(Outcome::Done(val)));
        }
        let drv = self.meta[tid].driver;
        for c in &done.copyout {
            let v = done.locals.borrow()[c.local].clone();
            let v = self.widen_signed(v, done.body.locals[carc_ir::LocalId::new(c.local)].ty, c.ty);
            self.store(&c.loc, c.ty, v, drv);
        }
        if let Some(r) = done.ret_to {
            let caller = frames.last_mut().expect("caller");
            let ty = caller.body.values[r].ty;
            caller.vals[r.index()] = coerce(&self.d.types, ty, val);
        }
        Ok(None)
    }

    /// A value copied out of a formal argument of type `src` into a place: it extends by the
    /// signedness of the formal, the source of the assignment (LRM 11.8.2), not of the place.
    pub(crate) fn widen_signed(&self, v: Value, src: TypeId, place: crate::interp::PTy) -> Value {
        let pw = match place {
            crate::interp::PTy::T(t) => self.d.types.bits_info(t).map(|i| i.width),
            crate::interp::PTy::Raw(w, _) => Some(w),
        };
        match (&v, pw, self.d.types.bits_info(src)) {
            (Value::Bits(b), Some(pw), Some(li)) if li.signed && pw > b.width() => {
                Value::Bits(b.sext(pw))
            }
            _ => v,
        }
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
        let prog_inst = self.meta[tid].prog_inst;
        let mut anc = self.meta[tid].anc.clone();
        anc.extend(self.meta[tid].scopes.iter().map(|e| (e.scope, e.inst)));
        for &b in branches {
            let mut f = Self::snapshot(&frames[top]);
            if join != JoinKind::Join && !branch_writes_locals(frames[top].body, b, resume) {
                // Verilator passes the enclosing function's locals to the branches of a
                // `join_any`/`join_none` fork by value (V3SchedTiming remapLocals), so a
                // branch outliving the parent's loop iteration sees the values of the fork.
                let copy = f.locals.borrow().clone();
                f.locals = Rc::new(RefCell::new(copy));
            }
            f.block = b;
            f.pc = 0;
            f.fork_resume = Some(resume);
            let cid = self.new_thread(Meta {
                alive: true,
                program,
                prog_inst,
                driver,
                parent: Some(tid),
                group: Some(gid),
                anc: anc.clone(),
                ..Meta::default()
            });
            self.frames[cid] = vec![f];
            // The branch's RNG is seeded from the forking process's (18.14.1).
            self.ctx.rng_fork(cid as u32 + 1);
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
            Target::Scope(_) => {
                Err("a disable of a named block must be an op, not a terminator".into())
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

    /// `Op::Disable`: the executing thread continues after the op unless the disable ended or
    /// redirected it (then `OpRes::Pushed` makes the execution loop re-read its state).
    fn disable_op(&mut self, tid: usize, frames: &mut Vec<Frame<'d>>, t: Target) -> Res<OpRes> {
        match t {
            Target::ForkChildren => {
                let kids = self.meta[tid].children.clone();
                for k in kids {
                    self.kill(k);
                }
                Ok(OpRes::Next)
            }
            Target::Process(_) => match self.do_disable(tid, frames, t)? {
                Some(_) => {
                    self.kill(tid);
                    Ok(OpRes::Pushed)
                }
                None => Ok(OpRes::Next),
            },
            Target::Scope(s) => {
                let inst = frames.last().expect("frame").inst;
                let n = self.meta.len();
                // Threads forked from inside the block end.
                let doomed: Vec<usize> = (1..n)
                    .filter(|&t| {
                        self.meta[t].alive
                            && self.meta[t]
                                .anc
                                .iter()
                                .any(|(sc, i)| *sc == s && *i == inst)
                    })
                    .collect();
                for t in doomed {
                    self.kill(t);
                }
                // Threads inside the block continue at its exit.
                let mut me = false;
                for t in 1..n {
                    if !self.meta[t].alive {
                        continue;
                    }
                    let Some(p) = self.meta[t]
                        .scopes
                        .iter()
                        .position(|e| e.scope == s && e.inst == inst)
                    else {
                        continue;
                    };
                    let e = self.meta[t].scopes[p].clone();
                    self.meta[t].scopes.truncate(p);
                    if t == tid {
                        redirect(frames, &e);
                        me = true;
                    } else {
                        redirect(&mut self.frames[t], &e);
                        self.cancel_and_wake(t);
                    }
                }
                Ok(if me || !self.meta[tid].alive {
                    OpRes::Pushed
                } else {
                    OpRes::Next
                })
            }
            Target::Func(f) => {
                let inst = frames.last().expect("frame").inst;
                let mut me = false;
                for t in 1..self.meta.len() {
                    if !self.meta[t].alive {
                        continue;
                    }
                    let is_me = t == tid;
                    let fr: &Vec<Frame<'d>> = if is_me { frames } else { &self.frames[t] };
                    let Some(i) = fr
                        .iter()
                        .position(|x| x.inst == inst && x.func.is_some_and(|(_, ff)| ff == f))
                    else {
                        continue;
                    };
                    if i == 0 {
                        // A fork branch of the task body: it ends with the task.
                        self.kill(t);
                        me |= is_me;
                        continue;
                    }
                    if is_me {
                        frames.truncate(i + 1);
                        if self.do_return(t, frames, Value::Void)?.is_some() {
                            self.kill(t);
                        }
                        me = true;
                    } else {
                        let mut fr = std::mem::take(&mut self.frames[t]);
                        fr.truncate(i + 1);
                        if self.do_return(t, &mut fr, Value::Void)?.is_some() {
                            self.kill(t);
                        } else {
                            self.frames[t] = fr;
                            self.cancel_and_wake(t);
                        }
                    }
                }
                Ok(if me || !self.meta[tid].alive {
                    OpRes::Pushed
                } else {
                    OpRes::Next
                })
            }
        }
    }

    /// Drop everything a suspended thread is waiting for and run it from its (rewritten) state.
    fn cancel_and_wake(&mut self, t: usize) {
        let m = &mut self.meta[t];
        m.queued = false;
        m.run_gen += 1;
        m.epoch += 1;
        if let Some(k) = m.sched_key
            && self.pending_static.get(&k) == Some(&t)
        {
            self.pending_static.remove(&k);
        }
        self.wake(t);
    }

    // ----------------------------------------------------------------------------------
    // Ops with effects
    // ----------------------------------------------------------------------------------

    /// Run one op for compiled code; true if the op pushed a frame or otherwise changed the stack.
    pub(crate) fn exec_op_native(
        &mut self,
        tid: usize,
        frames: &mut Vec<Frame<'d>>,
        vid: ValueId,
    ) -> Res<bool> {
        Ok(matches!(self.exec_op(tid, frames, vid)?, OpRes::Pushed))
    }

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
            Op::Disable(t) => return self.disable_op(tid, frames, *t),
            Op::ScopeLeave(s) => {
                let depth = frames.len() - 1;
                let inst = frames[depth].inst;
                let sc = &mut self.meta[tid].scopes;
                if let Some(p) = sc
                    .iter()
                    .rposition(|e| e.scope == *s && e.depth == depth && e.inst == inst)
                {
                    sc.truncate(p);
                }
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
            Op::Agg {
                op,
                target,
                args,
                with,
            } => {
                let v = self.exec_agg(&frames[top], vd, *op, target, args, *with)?;
                frames[top].vals[vid.index()] = v;
            }
            Op::Build(items) => {
                let v = self.exec_build(&frames[top], vd, items);
                frames[top].vals[vid.index()] = v;
            }
            Op::New { ty, args } => {
                if let Type::Class(c) = self.d.types.get(*ty) {
                    self.new_object(tid, frames, vid, *c, args)?;
                    return Ok(OpRes::Pushed);
                }
                let v = self.new_dynamic(&frames[top], *ty, args)?;
                frames[top].vals[vid.index()] = v;
            }
            Op::Dpi(i, vs) => {
                let args: Vec<carc_ir::Arg> = vs.iter().map(|v| carc_ir::Arg::Val(*v)).collect();
                let v = self.exec_dpi(&frames[top], *i, &args, vd.loc)?;
                frames[top].vals[vid.index()] = v;
            }
            Op::DpiCall { import, args } => {
                let v = self.exec_dpi(&frames[top], *import, args, vd.loc)?;
                frames[top].vals[vid.index()] = v;
            }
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
                    if let (Some(d), Root::Cell(c)) =
                        (drv.filter(|d| d & PROC_DRIVER == 0), &w.loc.root)
                    {
                        // A delayed continuous assignment is inertial: a new evaluation
                        // supersedes the update still pending from the same driver.
                        for q in self.timeq.values_mut() {
                            q.retain(|it| {
                                !matches!(it, Item::Write(p) if p.driver == Some(d)
                                    && matches!(&p.loc.root, Root::Cell(pc) if pc == c)
                                    && p.loc.steps == w.loc.steps)
                            });
                        }
                    }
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
        let mut this: Option<Value> = None;
        let (owner, inst, fid) = match callee {
            Callee::Func(f) => (frames[top].owner, frames[top].inst, *f),
            Callee::Pkg(p, f) => (Owner::Pkg(*p), frames[top].inst, *f),
            Callee::Hier(path, f) => {
                let i = self
                    .walk(frames[top].inst, path)
                    .ok_or("unresolvable hierarchical call")?;
                (Owner::Def(self.d.insts[i].def), i, *f)
            }
            Callee::Method(h, c, f) => {
                let hv = frames[top].vals[h.index()].clone();
                Self::live_object(&hv)?;
                this = Some(hv);
                (Owner::Class(*c), frames[top].inst, *f)
            }
            Callee::Virtual(h, slot) => {
                let hv = frames[top].vals[h.index()].clone();
                let class = Self::live_object(&hv)?;
                let (c, f) = *self.d.classes[class]
                    .vtable
                    .get(*slot as usize)
                    .ok_or_else(|| format!("class {class} has no virtual slot {slot}"))?;
                this = Some(hv);
                (Owner::Class(c), frames[top].inst, f)
            }
            Callee::Static(c, f) => (Owner::Class(*c), frames[top].inst, *f),
        };
        let func: &'d Func = self.func_of(owner, fid);
        let body = self.body_of(owner, func.body);
        let locals = match func.lifetime {
            Lifetime::Automatic => Rc::new(RefCell::new(self.local_defaults(body))),
            Lifetime::Static => {
                let code = match owner {
                    Owner::Def(d) => d.index() * 3,
                    Owner::Pkg(p) => p.index() * 3 + 1,
                    Owner::Class(c) => c.index() * 3 + 2,
                };
                let key = (inst.index(), code, fid.index());
                if !self.statics.contains_key(&key) {
                    let l = Rc::new(RefCell::new(self.local_defaults(body)));
                    self.statics.insert(key, l);
                }
                self.statics[&key].clone()
            }
        };
        let mut off = 0;
        if let Some(h) = this {
            let Some(&p0) = body.params.first() else {
                return Err(format!("method {} has no `this` parameter", func.name));
            };
            locals.borrow_mut()[p0.index()] = h;
            off = 1;
        }
        let mut copyout = Vec::new();
        {
            let env = frames[top].env();
            for (k, a) in args.iter().enumerate() {
                let Some(&param) = body.params.get(k + off) else {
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

    /// The class of a non-null handle, or the null-dereference error.
    pub(crate) fn live_object(v: &Value) -> Res<ClassId> {
        match v {
            Value::Handle(Some(o)) => Ok(o.class),
            Value::Handle(None) => Err("null object dereference".into()),
            other => Err(format!("expected a class handle, found {other:?}")),
        }
    }

    /// `new` of a class: allocate, then run the constructor (pushed as a frame) with `this`.
    fn new_object(
        &mut self,
        _tid: usize,
        frames: &mut Vec<Frame<'d>>,
        vid: ValueId,
        c: ClassId,
        args: &[ValueId],
    ) -> Res<()> {
        let top = frames.len() - 1;
        let fields: Vec<Value> = self
            .d
            .class_fields(c)
            .iter()
            .map(|(_, t)| default_value(&self.d.types, *t, self.opts.x_initial))
            .collect();
        let obj = Value::Handle(Some(Rc::new(Object {
            class: c,
            fields: Rc::new(RefCell::new(fields)),
            boxed: false,
            refs: std::cell::Cell::new(0),
        })));
        frames[top].vals[vid.index()] = obj.clone();
        // The constructor: this class's, else the nearest base class's that takes no arguments.
        let mut k = Some(c);
        let mut found = None;
        while let Some(cc) = k {
            if let Some(f) = self.d.classes[cc].ctor {
                found = Some((cc, f));
                break;
            }
            k = self.d.classes[cc].base;
        }
        let Some((cc, f)) = found else {
            return if args.is_empty() {
                Ok(())
            } else {
                Err(format!("class {c} has no constructor taking arguments"))
            };
        };
        let owner = Owner::Class(cc);
        let func = self.func_of(owner, f);
        let body = self.body_of(owner, func.body);
        if body.params.len() != args.len() + 1 {
            return Err(format!(
                "constructor of {c} takes {} arguments, {} given",
                body.params.len().saturating_sub(1),
                args.len()
            ));
        }
        let locals = Rc::new(RefCell::new(self.local_defaults(body)));
        {
            let mut l = locals.borrow_mut();
            l[body.params[0].index()] = obj;
            for (k, a) in args.iter().enumerate() {
                let p = body.params[k + 1];
                l[p.index()] = coerce(
                    &self.d.types,
                    body.locals[p].ty,
                    frames[top].vals[a.index()].clone(),
                );
            }
        }
        let mut fr = self.fresh_frame_with(owner, frames[top].inst, body, locals);
        fr.func = Some((owner, f));
        frames.push(fr);
        Ok(())
    }

    /// `new[n]` / `new[n](src)` of a dynamic array.
    fn new_dynamic(&self, fr: &Frame<'d>, ty: TypeId, args: &[ValueId]) -> Res<Value> {
        let Type::Dynamic { elem } = self.d.types.get(ty) else {
            return Err(format!("`new` of a non-class, non-dynamic-array type {ty}"));
        };
        let n = match args.first() {
            Some(a) => fr.vals[a.index()].bits()?.to_i64(true).unwrap_or(0).max(0) as usize,
            None => 0,
        };
        let mut v = vec![default_value(&self.d.types, *elem, self.opts.x_initial); n];
        if let Some(Value::Array(src)) = args.get(1).map(|a| &fr.vals[a.index()]) {
            for (d, s) in v.iter_mut().zip(src) {
                *d = s.clone();
            }
        }
        Ok(Value::Array(v))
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
            code: self.code_for(body),
        }
    }

    // ----------------------------------------------------------------------------------
    // Top level
    // ----------------------------------------------------------------------------------

    /// Run the design to completion.
    pub fn run(&mut self) -> ExitStatus {
        let r = self.run_inner();
        // The dump file is complete when the run is (a `$finish` may end the process next).
        self.lrm.close();
        self.ports.close(self.ctx.time);
        match r {
            Err(e) => ExitStatus::Error(e),
            Ok(()) => self.finish.clone().unwrap_or(ExitStatus::Quiescent),
        }
    }

    fn run_inner(&mut self) -> Res<()> {
        self.init_pkg_vars()
            .map_err(|e| format!("{e} (initialising variables)"))?;
        self.init_class_statics()?;
        self.init_vars()
            .map_err(|e| format!("{e} (initialising variables)"))?;
        self.init_user_nets()
            .map_err(|e| format!("{e} (initialising nets)"))?;
        self.collect_preponed();
        self.run_preponed()?;
        self.spawn_all()
            .map_err(|e| format!("{e} (starting processes)"))?;
        if self.opts.x_initial_edge {
            self.settle()?;
            self.fire_initial_edges();
        } else {
            let due = self.t0_const_edges();
            if !due.is_empty() {
                self.settle()?;
                self.fire_t0_const_edges(due);
            }
        }
        loop {
            self.settle()?;
            self.postponed()?;
            if !self.postponed_procs.is_empty() {
                self.run_postponed_procs()?;
                self.settle()?;
            }
            self.lrm_step();
            if self.prog_dirty {
                // LRM 24.3: the simulation ends once every thread that originates in a program
                // `initial` procedure has ended (an implicit `$finish`).
                self.prog_dirty = false;
                self.prog_reap();
                self.prog_dirty = false;
                if self.finish.is_none()
                    && !self.meta.iter().any(|m| m.prog_inst.is_some() && m.alive)
                {
                    self.ctx.got_finish = true;
                    self.finish = Some(ExitStatus::Finish);
                }
            }
            if self.finish.is_some() {
                break;
            }
            let Some(t) = self.timeq.keys().next().copied() else {
                break;
            };
            let items = self.timeq.remove(&t).unwrap_or_default();
            self.stat_step();
            self.ctx.time = t;
            self.activations = 0;
            self.steps = 0;
            self.run_preponed()?;
            self.release_items(items);
        }
        self.run_finals()
    }

    /// `CARC_RT_STATS`: record the end of a time step; every `CARC_RT_STATS` window of 500 steps print the
    /// busiest processes and the time stamps.
    pub(crate) fn stat_step(&mut self) {
        let Some(mut st) = self.stat_runs.take() else {
            return;
        };
        st.times.push((self.ctx.time, self.activations));
        self.stat_runs = Some(st);
        if self
            .stat_runs
            .as_ref()
            .is_some_and(|st| st.times.len() as u64 >= self.stat_window)
        {
            self.stat_dump("window");
        }
    }

    fn stat_dump(&mut self, why: &str) {
        let Some(mut st) = self.stat_runs.take() else {
            return;
        };
        {
            let tot: u64 = st.times.iter().map(|x| x.1).sum();
            eprintln!(
                "STAT {why}: steps={} activations={} t_now={} act_in_step={} steps_in_step={}",
                st.times.len(),
                tot,
                self.ctx.time,
                self.activations,
                self.steps
            );
            let mut v: Vec<(usize, u64)> = st.runs.iter().map(|(a, b)| (*a, *b)).collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            for (tid, n) in v.into_iter().take(14) {
                let what = match self.meta[tid].proc_info.as_ref() {
                    Some(pi) => {
                        let b = pi.body;
                        let loc = b.blocks[b.entry].ops.first().map(|v| b.values[*v].loc);
                        let (f, l) = loc.map(|x| self.fileline(x)).unwrap_or_default();
                        format!("inst={} {}:{} {:?}", pi.inst.index(), f, l, pi.kind)
                    }
                    None => "(no proc)".to_string(),
                };
                eprintln!("STAT   tid={tid} runs={n} {what}");
            }
            let tv: Vec<String> = st
                .times
                .iter()
                .take(24)
                .map(|x| format!("{}:{}", x.0, x.1))
                .collect();
            eprintln!("STAT   first steps (time:activations) {}", tv.join(" "));
            st.times.clear();
            st.runs.clear();
        }
        self.stat_runs = Some(st);
    }

    /// Move the items of a time slot into the regions they run in.
    pub(crate) fn release_items(&mut self, items: Vec<Item>) {
        for it in items {
            match it {
                Item::Run(tid, g) => {
                    if self.meta[tid].observed {
                        self.regions.observed.push_back(Item::Run(tid, g));
                    } else if self.meta[tid].program {
                        self.regions.reactive.push_back(Item::Run(tid, g));
                    } else if self.meta[tid]
                        .proc_info
                        .as_ref()
                        .is_some_and(|p| p.kind == ProcKindX::Comb)
                    {
                        if self.meta[tid]
                            .proc_info
                            .as_ref()
                            .is_some_and(|p| p.always_comb)
                        {
                            self.regions.comb_late.push_back(Item::Run(tid, g));
                        } else {
                            self.regions.comb.push_back(Item::Run(tid, g));
                        }
                    } else {
                        self.regions.active.push_back(Item::Run(tid, g));
                    }
                }
                Item::Write(w) => self.regions.nba.push_back(Item::Write(w)),
            }
        }
    }

    /// Gather the `Preponed` processes of every instance; `spawn_all` skips them.
    pub(crate) fn collect_preponed(&mut self) {
        let d = self.d;
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            for p in def.procs.iter() {
                if p.kind == ProcKind::Preponed {
                    self.preponed.push((iid, inst.def, &def.bodies[p.body]));
                }
                if p.kind == ProcKind::Postponed {
                    self.postponed_procs
                        .push((iid, inst.def, &def.bodies[p.body]));
                }
            }
        }
    }

    /// The Postponed-region processes (clocking-block output skew), after `$strobe`/`$monitor`.
    pub(crate) fn run_postponed_procs(&mut self) -> Res<()> {
        for k in 0..self.postponed_procs.len() {
            let (inst, def, body) = self.postponed_procs[k];
            self.run_sync(Owner::Def(def), inst, body)?;
        }
        Ok(())
    }

    /// The Preponed region (LRM 4.4.2.1): sample before the time step's first event.
    pub(crate) fn run_preponed(&mut self) -> Res<()> {
        for k in 0..self.preponed.len() {
            let (inst, def, body) = self.preponed[k];
            self.run_sync(Owner::Def(def), inst, body)?;
        }
        Ok(())
    }

    pub(crate) fn init_class_statics(&mut self) -> Res<()> {
        let d = self.d;
        for (cid, c) in d.classes.iter_enumerated() {
            for (i, b) in &c.static_inits {
                let inst = d.tops.first().copied().ok_or("design has no top")?;
                let val = self.run_sync(Owner::Class(cid), inst, &c.bodies[*b])?;
                let ty = c.statics[*i as usize].1;
                self.class_statics[cid.index()].borrow_mut()[*i as usize] =
                    coerce(&d.types, ty, val);
            }
        }
        Ok(())
    }

    pub(crate) fn init_vars(&mut self) -> Res<()> {
        let d = self.d;
        let init_keys = d.var_init_rng_keys();
        self.init_inst_vars(init_keys)
    }

    /// Package variable initialisers, before the class statics (which may read them).
    pub(crate) fn init_pkg_vars(&mut self) -> Res<()> {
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
        Ok(())
    }

    fn init_inst_vars(
        &mut self,
        init_keys: std::collections::HashMap<(usize, usize), u64>,
    ) -> Res<()> {
        let d = self.d;
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            for (vid, v) in def.vars.iter_enumerated() {
                if let Some(b) = v.init {
                    // an object made by the initializer is seeded from the instance's
                    // initialization RNG (18.14.1)
                    let key = init_keys.get(&(iid.index(), vid.index()));
                    let outer_rng = key.map(|k| {
                        let slot = self.ctx.rng_init_slot(*k);
                        self.ctx.rng_enter(slot)
                    });
                    let val = self.run_sync(Owner::Def(inst.def), iid, &def.bodies[b]);
                    if let Some(o) = outer_rng {
                        self.ctx.rng_enter(o);
                    }
                    let val = val?;
                    let c = self.inst_cells[iid.index()][vid.index()];
                    self.cells[c].value = coerce(&d.types, v.ty, val);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn spawn_all(&mut self) -> Res<()> {
        let d = self.d;
        // Continuous assignments and port connections of constants are spawned (and so run at
        // time 0) before everything else: Verilator folds them into the design, so an `initial`
        // block reads the constant (`input bit x` connected to `1'b1`).
        // Pass 1 adds the pure continuous assignments and port connections and settles them, so
        // an `initial` block at time 0 reads the settled nets (V3Gate and V3Inline substitute
        // such wires into their readers, `t_interface_array_nocolon`); pass 2 is everything else.
        // `initial` blocks of different instances run in Verilator's order (`Design::vl_order`):
        // the n-th `initial` spawned takes the place of the n-th in instance order, so every
        // other process keeps its position.
        let initial_at = d.vl_initial_slots();
        for pass in 0..3 {
            for (iid, inst) in d.insts.iter_enumerated() {
                let def = &d.defs[inst.def];
                for (pid, p) in def.procs.iter_enumerated() {
                    if matches!(p.kind, ProcKind::Preponed | ProcKind::Postponed) {
                        continue;
                    }
                    let (iid, inst, def, pid, p) = match initial_at.get(&(iid, pid.index())) {
                        Some(&(i2, p2)) if p.kind == ProcKind::Initial => {
                            let inst2 = &d.insts[i2];
                            let def2 = &d.defs[inst2.def];
                            let pid2 = carc_ir::id::<carc_ir::ProcId>(p2);
                            (i2, inst2, def2, pid2, &def2.procs[pid2])
                        }
                        _ => (iid, inst, def, pid, p),
                    };
                    // the seed belongs to the process that runs, whatever slot it took (18.14.1)
                    self.next_rng_key = self.rng_keys.get(&(iid.index(), pid.index())).copied();
                    let program = def.kind == DefKind::Program;
                    let class = if p.kind != ProcKind::ContAssign {
                        2
                    } else if reads_nothing(&def.bodies[p.body]) {
                        0
                    } else if calls_nothing(&def.bodies[p.body]) {
                        1
                    } else {
                        2
                    };
                    if pass != class {
                        continue;
                    }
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
                    if p.kind == ProcKind::Always
                        && p.sens == Sensitivity::Implicit
                        && reads_nothing(body)
                    {
                        // `always @*` that reads nothing has an empty event list: it never
                        // wakes (LRM 9.4.2.2).
                        continue;
                    }
                    let excl = p.kind == ProcKind::AlwaysComb;
                    let driver = Some(if p.kind == ProcKind::ContAssign {
                        self.fresh_driver()
                    } else {
                        self.fresh_driver() | PROC_DRIVER
                    });
                    if let (Some(dr), Some((_, ds))) =
                        (driver, def.drives.iter().find(|(q, _)| *q == pid))
                    {
                        self.strengths.insert(dr, *ds);
                    }
                    self.next_observed = p.kind == ProcKind::Observed;
                    self.spawn(
                        iid,
                        inst.def,
                        body,
                        kind,
                        sens,
                        excl,
                        program || p.kind == ProcKind::Reactive,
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
                        let class = if reads_nothing(body) {
                            0
                        } else if calls_nothing(body) {
                            1
                        } else {
                            2
                        };
                        if pass != class {
                            continue;
                        }
                        let driver = Some(self.fresh_driver());
                        let pprog = d.defs[pdef].kind == DefKind::Program;
                        self.next_rng_key = None;
                        self.spawn(
                            parent,
                            pdef,
                            body,
                            ProcKindX::Comb,
                            None,
                            false,
                            pprog,
                            driver,
                            // After the Definition's processes, so no `disable` matches it; the
                            // schedule finds the unit of the connection by its body.
                            Some((parent, d.defs[pdef].procs.len() + conn.index())),
                        )?;
                    }
                }
            }
            // Statically scheduled units do not run before the active region: run the
            // constant ones now so the other processes (pass 1) see the constants.
            while pass == 0 && !self.pending_static.is_empty() {
                self.run_static_one()?;
            }
            if pass == 1 {
                self.settle()?;
            }
        }
        // After every other process was queued, so they see what the `initial` blocks wrote and
        // the combinational logic those writes drive (the settle region precedes the first
        // trigger evaluation, `V3Sched.cpp` `createSettle`).
        loop {
            // Statically scheduled combinational units settle before the `initial` blocks run
            // (`createSettle`); clocked units stay behind the active region.
            if self
                .pending_static
                .first_key_value()
                .is_some_and(|(k, _)| k.0 == 0)
            {
                self.run_static_one()?;
            } else if let Some(it) = self
                .regions
                .comb
                .pop_front()
                .or_else(|| self.regions.comb_late.pop_front())
                .or_else(|| self.regions.active.pop_front())
            {
                self.exec_item(it)?;
            } else if !self.regions.inactive.is_empty() {
                let q = std::mem::take(&mut self.regions.inactive);
                self.regions.active.extend(q);
            } else if !self.pending_static.is_empty() {
                self.run_static_one()?;
            } else {
                break;
            }
        }
        for tid in std::mem::take(&mut self.time0_fire) {
            self.wake(tid);
        }
        Ok(())
    }

    /// Whether `always @(ev) body` runs once at time 0 (divergences.md, "Value-change event
    /// controls at time 0"): Verilator makes it combinational (`carc_ir::runs_at_time0`); every
    /// other `always @(x)` waits for a change (LRM 9.4.2).
    fn fires_at_time0(&self, def: DefId, body: &Body, ev: &EventExpr) -> bool {
        let d = self.d;
        carc_ir::runs_at_time0(&d.defs[def], body, ev, |callee| match callee {
            Callee::Func(f) => d.defs[def].funcs[*f].kind == FuncKind::Task,
            Callee::Pkg(p, f) => d.packages[*p].funcs[*f].kind == FuncKind::Task,
            _ => true,
        })
    }

    /// A process's driver id carries [`PROC_DRIVER`]: its stores count as drivers only for a
    /// variable converted to a net (`NetInfo::proc`).
    pub(crate) fn fresh_driver(&mut self) -> usize {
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
                // LRM 9.2.2.2.1 excludes a written expression by longest static prefix: a
                // written element of an unpacked aggregate does not exclude the other
                // elements the block reads, so aggregates stay in the sensitivity list.
                r.retain(|c| !w.contains(c) || matches!(self.cells[*c].value, Value::Array(_)));
                // ... and so does a read of another part of a vector or packed array the block
                // writes (`v[1] = v[0]`): only an expression it also writes is left out.
                for v in body.comb_uncovered_reads() {
                    if let Some(c) = self.root_cell_of(inst, None, &Place::Var(v)) {
                        r.insert(c);
                    }
                }
            } else {
                // `always @*` includes a variable it writes (IEEE 1800-2023 9.4.2.2), but one it
                // assigns before anything reads it cannot change what it computes. Without this,
                // blocks that share a loop variable (`for (i = 0; ...)` on a module-level
                // `integer i`) wake each other for ever.
                for v in body.written_first_vars() {
                    if let Some(c) = self.root_cell_of(inst, None, &Place::Var(v)) {
                        r.remove(&c);
                    }
                }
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
            always_comb: exclude_writes,
        };
        let sched_key = self.static_key(def, key);
        let observed = std::mem::take(&mut self.next_observed);
        let prog_inst = (kind == ProcKindX::Initial && self.d.defs[def].kind == DefKind::Program)
            .then_some(inst.index());
        self.prog_started |= prog_inst.is_some();
        let tid = self.new_thread(Meta {
            alive: true,
            program,
            prog_inst,
            observed,
            driver,
            proc_info: Some(pi.clone()),
            proc_key: key,
            sched_key,
            ..Meta::default()
        });
        if let Some(k) = self.next_rng_key.take() {
            // The stable identity of the process seeds its RNG (18.14.1).
            self.ctx.rng_set_key(tid as u32 + 1, k);
        }
        match (kind, sens) {
            (ProcKindX::Final, _) => {
                self.meta[tid].alive = false;
                self.finals.push(tid);
                self.meta[tid].proc_info = Some(pi);
            }
            (ProcKindX::Always, Some(ev)) if self.fires_at_time0(def, body, ev) => {
                self.time0_fire.push(tid);
            }
            (ProcKindX::Always, Some(ev)) => self.arm_explicit(tid, &pi, ev)?,
            _ => self.wake(tid),
        }
        Ok(())
    }

    pub(crate) fn run_finals(&mut self) -> Res<()> {
        self.ctx.executing_final = true;
        self.finish_at_entry = true;
        for tid in std::mem::take(&mut self.finals) {
            let Some(pi) = self.meta[tid].proc_info.clone() else {
                continue;
            };
            self.meta[tid].alive = true;
            let mut frames = vec![self.fresh_frame(Owner::Def(pi.def), pi.inst, pi.body)];
            let stopped = matches!(self.finish, Some(ExitStatus::Stop));
            let outer_rng = self.ctx.rng_enter(tid as u32 + 1);
            let r = self.exec(tid, &mut frames);
            self.ctx.cur_rng = outer_rng;
            r?;
            // A `$stop` in a `final` block aborts the run (`vl_fatal`): later ones do not run.
            if !stopped && matches!(self.finish, Some(ExitStatus::Stop)) {
                break;
            }
        }
        Ok(())
    }

    /// The next Active-region item: continuous assignments and port connections first, then the
    /// `always_comb` processes, then the rest.
    fn pop_active(&mut self) -> Option<Item> {
        self.regions
            .comb
            .pop_front()
            .or_else(|| self.regions.comb_late.pop_front())
            .or_else(|| self.regions.active.pop_front())
    }

    pub(crate) fn settle(&mut self) -> Res<()> {
        loop {
            if let Some(it) = self.pop_active() {
                self.exec_item(it)?;
            } else if !self.regions.inactive.is_empty() {
                let q = std::mem::take(&mut self.regions.inactive);
                self.regions.active.extend(q);
            } else if !self.pending_static.is_empty() {
                self.run_static_one()?;
            } else if !self.regions.nba.is_empty() {
                self.comb_runs.clear();
                let q = std::mem::take(&mut self.regions.nba);
                for it in q {
                    self.exec_item(it)?;
                }
            } else if let Some(it) = self.regions.observed.pop_front() {
                self.exec_item(it)?;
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
            Item::Run(tid, g) if self.meta[tid].run_gen != g => {
                let _ = tid;
                Ok(())
            }
            Item::Run(tid, _) => self.run_thread(tid),
            Item::Write(w) => {
                self.store(&w.loc, w.ty, w.value, w.driver);
                Ok(())
            }
        }
    }
}

/// Marks the driver id of a procedural process (`initial`, `always`).
/// `CARC_RT_STATS` window counters of the interpreter.
#[derive(Default)]
pub(crate) struct StepStats {
    pub runs: HashMap<usize, u64>,
    pub times: Vec<(u64, u64)>,
    pub total: u64,
}

pub(crate) const PROC_DRIVER: usize = 1 << 41;

/// The resolution kind as `carcilator_rt::native::net` numbers it (with the two-state flag).
pub(crate) fn res_code(r: Resolution, two_state: bool) -> u8 {
    use carcilator_rt::native::net as n;
    let k = match r {
        Resolution::Wand => n::WAND,
        Resolution::Wor => n::WOR,
        Resolution::Tri0 => n::TRI0,
        Resolution::Tri1 => n::TRI1,
        Resolution::Trireg => n::TRIREG,
        _ => n::WIRE,
    };
    if two_state { k | n::TWO_STATE } else { k }
}

/// Resolve the drivers of a net bit by bit (IEEE 1800-2023 section 28.12 for the strength-free
/// subset: `wire`/`tri`, `wand`, `wor`, `tri0`, `tri1`, `trireg`).
pub(crate) fn resolve_net(
    res: Resolution,
    two_state: bool,
    drivers: &[(usize, BitVec)],
    strengths: &HashMap<usize, DriveStrength>,
    prev: &BitVec,
) -> BitVec {
    let graded = !strengths.is_empty()
        && !matches!(res, Resolution::Wand | Resolution::Wor)
        && drivers.iter().any(|d| strengths.contains_key(&d.0));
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
            _ if graded => {
                // LRM 28.12: the strongest contribution wins; equal strengths that disagree (or
                // an unknown at the top level) give X. A `highz` side contributes nothing.
                let mut best: Option<(Strength, Bit)> = None;
                for (id, v) in drivers {
                    let ds = strengths.get(id).copied().unwrap_or(DriveStrength::STRONG);
                    let (st, val) = match v.bit(i) {
                        Bit::Zero => (ds.zero, Bit::Zero),
                        Bit::One => (ds.one, Bit::One),
                        Bit::X => (ds.zero.max(ds.one), Bit::X),
                        Bit::Z => continue,
                    };
                    if st == Strength::HighZ {
                        continue;
                    }
                    best = match best {
                        Some((bs, _)) if bs > st => best,
                        // Equal strengths that disagree: X by the LRM; Verilator's two-state
                        // domain ORs the drivers of one strength (V3Tristate `aggregateTriSameStrength`).
                        Some((bs, bv)) if bs == st => Some((
                            bs,
                            if bv == val {
                                bv
                            } else if two_state && bv != Bit::X && val != Bit::X {
                                Bit::One
                            } else {
                                Bit::X
                            },
                        )),
                        _ => Some((st, val)),
                    };
                }
                best.map_or(Bit::Z, |b| b.1)
            }
            _ => {
                let known: Vec<Bit> = bits.iter().copied().filter(|b| *b != Bit::Z).collect();
                if known.is_empty() {
                    Bit::Z
                } else if known.iter().all(|b| *b == known[0]) && known[0] != Bit::X {
                    known[0]
                } else if two_state && !known.contains(&Bit::X) {
                    // Verilator's two-state model: disagreeing drivers resolve to the OR of the
                    // enabled ones (`carcilator_rt::native::net::TWO_STATE`).
                    Bit::One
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

/// Continue the frame that holds the disabled block at the block's exit.
fn redirect(frames: &mut Vec<Frame<'_>>, e: &ScopeEntry) {
    frames.truncate(e.depth + 1);
    let f = frames.last_mut().expect("frame");
    f.block = e.exit;
    f.pc = 0;
}

/// True if no op of the body calls anything or waits on a trigger (reads of variables are fine).
fn calls_nothing(b: &Body) -> bool {
    b.values.iter().all(|vd| {
        !matches!(
            vd.op,
            Op::Triggered(_) | Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. }
        )
    })
}

/// True if no op of the body reads state or calls anything (a constant driver).
fn reads_nothing(b: &Body) -> bool {
    // A system task reads a variable only through a value operand (its own `Read`) or a place
    // argument; `$display("%m")` alone leaves the event list empty (Verilator ALWNEVER).
    b.values.iter().all(|vd| match &vd.op {
        Op::Read(_) | Op::Triggered(_) | Op::Call { .. } | Op::DpiCall { .. } => false,
        Op::SysCall(_, args) => !args.iter().any(|a| matches!(a, carc_ir::Arg::Place(_))),
        _ => true,
    })
}

/// True if any block reachable from `start` writes a body-local place (directly or through a
/// by-reference call argument).
fn branch_writes_locals(body: &carc_ir::Body, start: BlockId, resume: BlockId) -> bool {
    fn has_local(p: &Place) -> bool {
        match p {
            Place::Local(_) => true,
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => has_local(b),
            Place::Concat(v) => v.iter().any(has_local),
            _ => false,
        }
    }
    let mut seen = vec![false; body.blocks.len()];
    seen[resume.index()] = true;
    let mut stack = vec![start];
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut seen[b.index()], true) {
            continue;
        }
        for &v in &body.blocks[b].ops {
            let w = match &body.values[v].op {
                Op::Write { place, .. } => has_local(place),
                Op::Agg { target, .. } => has_local(target),
                Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => args
                    .iter()
                    .any(|a| matches!(a, carc_ir::Arg::Place(p) if has_local(p))),
                _ => false,
            };
            if w {
                return true;
            }
        }
        stack.extend(body.successors(b));
    }
    false
}

/// True when `start` can reach itself through the control-flow graph of `body`.
fn on_cycle(body: &carc_ir::Body, start: BlockId) -> bool {
    let mut seen = vec![false; body.blocks.len()];
    let mut stack = body.successors(start);
    while let Some(b) = stack.pop() {
        if b == start {
            return true;
        }
        if !std::mem::replace(&mut seen[b.index()], true) {
            stack.extend(body.successors(b));
        }
    }
    false
}

/// The width of the bits the last step of `steps` selects.
fn loc_width(steps: &[Step]) -> Option<u32> {
    match steps.last()? {
        Step::Bits(_, w) => Some(*w),
        _ => None,
    }
}
