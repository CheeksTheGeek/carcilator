// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `mem2reg` for mutable locals, without phis: store-to-load forwarding by an *availability*
//! data-flow, and dead local store elimination by a backward *liveness* data-flow.
//!
//! CIR has no phi nodes or block arguments, so a local that is assigned on several paths cannot be
//! promoted to a value everywhere. What can be done is the part of mem2reg that does not need
//! phis: a load whose reaching definition is the *same SSA value on every path* is replaced by
//! that value, which is exactly what Verilator's `V3Life` does (`LifeVarEntry::simpleAssign`,
//! `V3Life.cpp`: "the variable still has the value of that assignment, so a read can use it" and
//! "a store that is overwritten before any read is dead") and what `V3Gate` does for single-driver
//! temporaries. Unlike `V3Life`, which is a tree walk with conservative "unknown" at joins, the
//! lattice here is solved to a fixpoint over the CFG, so it also forwards across diamonds and
//! loops when both arms agree.
//!
//! Lattice per local: `Top` (not yet reached) / `Val(v)` (holds SSA value `v`) / `Bot`.
//! Entry is `Bot`: a read with no dominating store depends on `x_initial`, so it stays a `Read`.
//! `Val(v)` is dropped when `v` is *redefined* (loops: the store captured the previous
//! iteration's `v`).
//!
//! What counts as a clobber (anything not a whole-local blocking store drops the local to `Bot`):
//! partial writes (`Index`/`Slice`/`Field`/`Concat` rooted at the local), `Arg::Place` call
//! arguments (copy-out), aggregate targets, system-call places, non-blocking/force writes. In
//! static-lifetime function bodies, calls and suspending terminators clobber everything (the
//! locals are shared by every activation). Bodies containing a `Fork` are skipped: children share
//! the parent's locals.

use crate::cfg::{Cfg, has_fork};
use crate::util::{op_places, place_locals, replace_uses, resolve};
use crate::{Cx, Pass, Stats};
use carc_ir::*;

/// Forward stores to loads.
pub struct Forward;
/// Remove dead stores to locals.
pub struct DeadStores;

const TOP: u32 = 0;
const BOT: u32 = 1;
fn enc(v: ValueId) -> u32 {
    v.index() as u32 + 2
}

fn kill_places(op: &Op, state: &mut [u32]) {
    op_places(op, &mut |p| {
        place_locals(p, &mut |l| state[l.index()] = BOT)
    });
}

struct Fwd<'a> {
    body: &'a Body,
    stored: Vec<bool>,
    static_fn: bool,
}

impl Fwd<'_> {
    /// Apply one op to `state`. Returns `Some(x)` if the op is a read replaceable by `x`.
    fn step(&self, v: ValueId, state: &mut [u32]) -> Option<ValueId> {
        if self.stored[v.index()] {
            let e = enc(v);
            for s in state.iter_mut() {
                if *s == e {
                    *s = BOT;
                }
            }
        }
        let vd = &self.body.values[v];
        match &vd.op {
            Op::Read(Place::Local(l)) => {
                let s = state[l.index()];
                if s >= 2 {
                    let x = ValueId::new((s - 2) as usize);
                    if self.body.values[x].ty == vd.ty {
                        return Some(x);
                    }
                } else if self.body.locals[*l].ty == vd.ty {
                    state[l.index()] = enc(v);
                }
            }
            Op::Write {
                place: Place::Local(l),
                value,
                kind: WriteKind::Blocking,
            } => {
                state[l.index()] = if self.body.values[*value].ty == self.body.locals[*l].ty {
                    enc(*value)
                } else {
                    BOT
                };
            }
            Op::Read(_) | Op::Triggered(_) => {}
            op if op.has_effect() => {
                kill_places(op, state);
                if self.static_fn && matches!(op, Op::Call { .. }) {
                    state.iter_mut().for_each(|s| *s = BOT);
                }
            }
            _ => {}
        }
        None
    }
}

fn meet(a: u32, b: u32) -> u32 {
    match (a, b) {
        (TOP, x) | (x, TOP) => x,
        (x, y) if x == y => x,
        _ => BOT,
    }
}

impl Pass for Forward {
    fn name(&self) -> &'static str {
        "mem2reg-forward"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        let nl = body.locals.len();
        if nl == 0 || has_fork(body) {
            return false;
        }
        let cfg = Cfg::new(body);
        let mut stored = vec![false; body.values.len()];
        let mut any_store = false;
        for b in body.blocks.iter() {
            for &v in &b.ops {
                match &body.values[v].op {
                    Op::Write {
                        place: Place::Local(_),
                        value,
                        kind: WriteKind::Blocking,
                    } => {
                        stored[value.index()] = true;
                        any_store = true;
                    }
                    Op::Read(Place::Local(_)) => {
                        stored[v.index()] = true;
                    }
                    _ => {}
                }
            }
        }
        if !any_store {
            return false;
        }
        let fwd = Fwd {
            body,
            stored,
            static_fn: cx.info.static_fn,
        };
        let nb = body.blocks.len();
        let mut ins: Vec<Option<Vec<u32>>> = vec![None; nb];
        let mut outs: Vec<Option<Vec<u32>>> = vec![None; nb];
        ins[body.entry.index()] = Some(vec![BOT; nl]);
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &cfg.rpo {
                let mut state: Option<Vec<u32>> = if b == body.entry {
                    ins[b.index()].clone()
                } else {
                    None
                };
                for &p in &cfg.preds[b.index()] {
                    if let Some(po) = &outs[p.index()] {
                        state = Some(match state {
                            None => po.clone(),
                            Some(mut s) => {
                                for (x, y) in s.iter_mut().zip(po) {
                                    *x = meet(*x, *y);
                                }
                                s
                            }
                        });
                    }
                }
                let Some(mut state) = state else { continue };
                ins[b.index()] = Some(state.clone());
                for &v in &body.blocks[b].ops {
                    fwd.step(v, &mut state);
                }
                if cx.info.static_fn && body.blocks[b].term.is_suspending() {
                    state.iter_mut().for_each(|s| *s = BOT);
                }
                if outs[b.index()].as_ref() != Some(&state) {
                    outs[b.index()] = Some(state);
                    changed = true;
                }
            }
        }
        // Apply.
        let mut repl: Vec<Option<ValueId>> = vec![None; body.values.len()];
        let mut removed = vec![false; body.values.len()];
        for &b in &cfg.rpo {
            let Some(mut state) = ins[b.index()].clone() else {
                continue;
            };
            for &v in &body.blocks[b].ops {
                if let Some(x) = fwd.step(v, &mut state) {
                    repl[v.index()] = Some(x);
                    removed[v.index()] = true;
                }
            }
        }
        let n = removed.iter().filter(|r| **r).count();
        if n == 0 {
            return false;
        }
        stats.forwarded += n as u64;
        // Chains: a read replaced by `x` where `x` is itself a replaced read.
        for i in 0..repl.len() {
            if let Some(x) = repl[i] {
                repl[i] = Some(resolve(&repl, x));
            }
        }
        for b in body.blocks.iter_mut() {
            b.ops.retain(|v| !removed[v.index()]);
        }
        replace_uses(body, &repl);
        true
    }
}

impl Pass for DeadStores {
    fn name(&self) -> &'static str {
        "dead-local-stores"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        let nl = body.locals.len();
        if nl == 0 || has_fork(body) {
            return false;
        }
        let words = nl.div_ceil(64);
        let cfg = Cfg::new(body);
        let nb = body.blocks.len();
        let mut always = vec![0u64; words];
        for (i, l) in body.locals.iter().enumerate() {
            if matches!(l.dir, Some(ArgDir::Output | ArgDir::Inout | ArgDir::Ref)) {
                always[i / 64] |= 1 << (i % 64);
            }
        }
        let all_live = |w: usize| -> Vec<u64> {
            let mut v = vec![u64::MAX; w];
            let r = nl % 64;
            if r != 0 {
                *v.last_mut().expect("word") = (1u64 << r) - 1;
            }
            v
        };
        let persist = cx.info.locals_persist || cx.info.static_fn;
        let exit_live = if persist {
            all_live(words)
        } else {
            always.clone()
        };
        let mut live_in: Vec<Vec<u64>> = vec![vec![0; words]; nb];
        let static_fn = cx.info.static_fn;
        // Backward transfer over one block; `dead` collects removable stores when `Some`.
        let transfer = |body: &Body,
                        b: BlockId,
                        mut live: Vec<u64>,
                        mut dead: Option<&mut Vec<ValueId>>|
         -> Vec<u64> {
            let blk = &body.blocks[b];
            if static_fn && blk.term.is_suspending() {
                live = all_live(words);
            }
            let tp = |p: &Place, live: &mut Vec<u64>| {
                place_locals(p, &mut |l| live[l.index() / 64] |= 1 << (l.index() % 64));
            };
            crate::util::term_places(&blk.term, &mut |p| tp(p, &mut live));
            for &v in blk.ops.iter().rev() {
                match &body.values[v].op {
                    Op::Write {
                        place: Place::Local(l),
                        kind: WriteKind::Blocking,
                        ..
                    } => {
                        let (w, m) = (l.index() / 64, 1u64 << (l.index() % 64));
                        if live[w] & m == 0 {
                            if let Some(d) = dead.as_deref_mut() {
                                d.push(v);
                            }
                        } else if always[w] & m == 0 {
                            live[w] &= !m;
                        }
                    }
                    op => {
                        op_places(op, &mut |p| tp(p, &mut live));
                        if static_fn && matches!(op, Op::Call { .. }) {
                            live = all_live(words);
                        }
                    }
                }
            }
            for (l, a) in live.iter_mut().zip(&always) {
                *l |= a;
            }
            live
        };
        let live_out = |live_in: &Vec<Vec<u64>>, body: &Body, b: BlockId| -> Vec<u64> {
            let mut out = vec![0u64; words];
            let mut has_succ = false;
            body.blocks[b].term.for_each_successor(&mut |s| {
                has_succ = true;
                for (o, i) in out.iter_mut().zip(&live_in[s.index()]) {
                    *o |= i;
                }
            });
            if !has_succ {
                for (o, e) in out.iter_mut().zip(&exit_live) {
                    *o |= e;
                }
            }
            for (o, a) in out.iter_mut().zip(&always) {
                *o |= a;
            }
            out
        };
        let mut changed = true;
        while changed {
            changed = false;
            for &b in cfg.rpo.iter().rev() {
                let out = live_out(&live_in, body, b);
                let inn = transfer(body, b, out, None);
                if inn != live_in[b.index()] {
                    live_in[b.index()] = inn;
                    changed = true;
                }
            }
        }
        let mut dead: Vec<ValueId> = Vec::new();
        for &b in &cfg.rpo {
            let out = live_out(&live_in, body, b);
            transfer(body, b, out, Some(&mut dead));
        }
        if dead.is_empty() {
            return false;
        }
        stats.dead_stores += dead.len() as u64;
        let mut kill = vec![false; body.values.len()];
        for d in dead {
            kill[d.index()] = true;
        }
        for b in body.blocks.iter_mut() {
            b.ops.retain(|v| !kill[v.index()]);
        }
        true
    }
}
