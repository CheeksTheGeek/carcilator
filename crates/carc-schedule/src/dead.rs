// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dead-logic elimination by observer reachability (`docs/skipping.md`, trick 2).
//!
//! A statically scheduled combinational step whose outputs reach no *observer* is removed from
//! the schedule: nothing can ever see the values it computes, so evaluating it is unobservable
//! (LRM 10.3.2 only requires the value an observation sees, and an unobserved variable has none;
//! the step is a pure function of its inputs, so skipping it cannot change what another step
//! computes).
//!
//! # Observers (what keeps a cell alive)
//!
//! * every read, trigger term, `iff` guard and event watch of a unit that is *not* a removal
//!   candidate (initial/final/clocked/dynamic/side-effecting units, anything the analysis cannot
//!   bound), and of every candidate that is itself live;
//! * the ports of the top instances (the host reads and drives them), and every variable
//!   attributed `public`, `public_flat_rd` or `forceable` (VPI, the model API, `force` from
//!   outside);
//! * package variables, class storage, unresolved hierarchical places and variants (storage the
//!   analysis cannot attribute to one instance).
//!
//! The whole pass is skipped when something can observe state the access sets do not show: a DPI
//! export or inline `$c` in the design, a unit whose access sets are incomplete or that calls
//! into DPI or code the analysis cannot see, `$dumpvars`/`$dumpfile` (dump every variable), and
//! the caller's own `observe_all` (tracing, VPI). With one of these the logic returns, as the
//! design note says: tracing/VPI make every variable an observer again.
//!
//! # Candidates
//!
//! A step is a candidate when every unit in it is a pure combinational unit: class `Comb`, no
//! side effect, suspension, force, DPI, opaque call or non-blocking write, no access to package,
//! class or unresolved storage, and a body with no function call, system call or `Triggered`
//! operation (a call may have effects the footprint does not show; `$random` advances a stream).
//! A settle loop is removed or kept whole. Coverage points are `SysFn::Cov` calls, so a unit that
//! contains one is never a candidate and what it reads stays needed.
//!
//! The pass is a backward liveness: cells needed by observers, a candidate step that writes a
//! needed cell is live and its reads become needed, to a fixpoint; the other candidates are dead.
//! Cell granularity (not bits): coarser than necessary, never unsound.
//!
//! # Verilator code read
//!
//! `V3Dead.cpp` (header comment, `DeadVertex`): removes unreferenced modules and *variables* by a
//! reference graph. That is the static half of this pass; it works on variables, so the
//! assignment that drives an unreferenced variable goes with the variable. Departures: the
//! graph here is over combinational *steps* and cells of the schedule (a step is removed when
//! nothing it writes is needed, transitively), and the roots are named above (Verilator's are
//! its public/port/trace flags). Not done here: the dynamic half of the design note (logic whose
//! observers are switched off at run time: `$dumpoff`, a disabled assertion, a VPI callback not
//! registered); that needs a live/dead bit per step tested on the hot path. The switch
//! `CARC_NO_DEAD` is read at generation time for the same reason (a run-time switch would cost
//! what the pass saves).
//!
//! The interpreter (`carc-interp`) ignores the result: it keeps evaluating every process as the
//! event-driven oracle, so interpreter and native output equal exactly when the removal is
//! unobservable, which the parity tests check.

use crate::{CombStep, Schedule, UnitRef};
use carc_analyze::Analysis;
use carc_analyze::footprint::Flags;
use carc_analyze::global::CellKind;
use carc_analyze::units::{UnitClass, UnitOrigin};
use carc_ir::*;

/// What the pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeadReport {
    /// Why nothing was removed (a design-wide observer the pass cannot see through).
    pub skipped: Option<&'static str>,
    /// Combinational steps in the schedule before the pass.
    pub steps: usize,
    /// Candidate steps (pure combinational, removable if unobserved).
    pub candidates: usize,
    /// Steps removed.
    pub dead_steps: usize,
    /// Units in the removed steps.
    pub dead_units: usize,
}

/// `CARC_NO_DEAD=1` (read when the pass runs) keeps every step, for an A/B run.
pub fn enabled() -> bool {
    std::env::var_os("CARC_NO_DEAD").is_none()
}

fn bodies_have(d: &Design, f: &dyn Fn(&Op) -> bool) -> bool {
    let any = |b: &Body| b.values.iter().any(|v| f(&v.op));
    d.defs.iter().any(|def| def.bodies.iter().any(any))
        || d.packages.iter().any(|p| p.bodies.iter().any(any))
}

/// Remove the combinational steps nothing observes from `sch.ico` and `sch.comb`, and list their
/// units in `sch.dead`. `observe_all`: every variable is an observer (tracing, VPI): remove
/// nothing.
pub fn prune_dead(sch: &mut Schedule, d: &Design, a: &Analysis, observe_all: bool) -> DeadReport {
    let mut rep = DeadReport {
        steps: sch.ico.len() + sch.comb.len(),
        ..Default::default()
    };
    let g = &a.global;
    let skip = |rep: &mut DeadReport, why: &'static str| {
        rep.skipped = Some(why);
    };
    if observe_all {
        skip(&mut rep, "tracing or VPI observes every variable");
        return rep;
    }
    if !d.exports.is_empty() || !d.inline_c.is_empty() {
        skip(&mut rep, "DPI export or inline $c");
        return rep;
    }
    if bodies_have(d, &|op| {
        matches!(
            op,
            Op::SysCall(
                SysFn::DumpVars { .. }
                    | SysFn::DumpFile
                    | SysFn::DumpCtl(_)
                    | SysFn::DumpPorts { .. }
                    | SysFn::DumpPortsCtl { .. },
                _
            )
        )
    }) {
        skip(&mut rep, "$dumpvars dumps every variable");
        return rep;
    }
    if g.units
        .iter()
        .any(|u| u.incomplete || u.flags.dpi || u.flags.dpi_call || u.flags.opaque_calls)
    {
        skip(&mut rep, "a unit reaches state the access sets do not show");
        return rep;
    }

    // ---- candidates ----------------------------------------------------------------------
    let pure_body = |r: UnitRef| -> bool {
        let def = d.insts[r.inst].def;
        let unit = &a.defs[def].units[r.unit];
        let bid = match unit.origin {
            UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        !d.defs[def].bodies[bid].values.iter().any(|vd| {
            matches!(
                vd.op,
                Op::Triggered(_) | Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. }
            )
        })
    };
    let cand_unit = |r: UnitRef| -> bool {
        let gid = g.gid(r);
        let u = &g.units[gid];
        u.class == UnitClass::Comb
            && u.flags == Flags::default()
            && !u.incomplete
            && u.writes_nba.is_empty()
            && u.forced.is_empty()
            && !g.is_nonlocal(gid)
            && pure_body(r)
    };
    // steps: (is_ico, index)
    let all: Vec<(bool, usize)> = (0..sch.ico.len())
        .map(|i| (true, i))
        .chain((0..sch.comb.len()).map(|i| (false, i)))
        .collect();
    let step_of =
        |s: (bool, usize)| -> &CombStep { if s.0 { &sch.ico[s.1] } else { &sch.comb[s.1] } };
    let is_cand: Vec<bool> = all
        .iter()
        .map(|s| step_of(*s).units().iter().all(|u| cand_unit(*u)))
        .collect();
    rep.candidates = is_cand.iter().filter(|c| **c).count();
    // units that are not members of a candidate step: always live
    let mut in_cand = vec![false; g.units.len()];
    for (s, c) in all.iter().zip(&is_cand) {
        if *c {
            for u in step_of(*s).units() {
                in_cand[g.gid(*u).index()] = true;
            }
        }
    }

    // ---- observers ------------------------------------------------------------------------
    let ncells = g.ncells();
    let mut needed = vec![false; ncells];
    let mut queue: Vec<usize> = Vec::new();
    let need = |c: usize, needed: &mut Vec<bool>, queue: &mut Vec<usize>| {
        if !needed[c] {
            needed[c] = true;
            queue.push(c);
        }
    };
    for (ci, info) in g.cells.iter_enumerated() {
        if matches!(
            info.kind,
            CellKind::Pkg(..) | CellKind::Heap | CellKind::Unresolved
        ) {
            need(ci.index(), &mut needed, &mut queue);
        }
    }
    for (iid, inst) in d.insts.iter_enumerated() {
        let top = d.tops.contains(&iid);
        for (vid, var) in d.defs[inst.def].vars.iter_enumerated() {
            let port = top && matches!(var.kind, VarKind::Port { .. });
            let attr = var.attrs.public || var.attrs.public_rd || var.attrs.forceable;
            if port || attr {
                need(g.var_cell(iid, vid).index(), &mut needed, &mut queue);
            }
        }
    }
    let reads_of = |u: &carc_analyze::Unit, out: &mut Vec<usize>| {
        out.extend(u.reads.iter().map(|x| x.slot.index()));
        out.extend(u.trigger.iter().map(|x| x.slot.index()));
        if let Some(c) = &u.control_reads {
            out.extend(c.iter().map(|x| x.slot.index()));
        }
        for w in &u.watches {
            out.extend(w.acc.iter().map(|x| x.slot.index()));
            out.extend(w.iff_reads.iter().map(|x| x.slot.index()));
        }
    };
    let mut buf = Vec::new();
    for (gid, u) in g.units.iter_enumerated() {
        if !in_cand[gid.index()] {
            buf.clear();
            reads_of(u, &mut buf);
            for c in &buf {
                need(*c, &mut needed, &mut queue);
            }
        }
    }

    // ---- liveness fixpoint ---------------------------------------------------------------
    let mut writers: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for (si, s) in all.iter().enumerate() {
        if !is_cand[si] {
            continue;
        }
        for u in step_of(*s).units() {
            for w in g.units[g.gid(*u)].writes.iter() {
                writers.entry(w.slot.index()).or_default().push(si);
            }
        }
    }
    let mut live = vec![false; all.len()];
    while let Some(c) = queue.pop() {
        let Some(ws) = writers.get(&c) else { continue };
        for &si in ws {
            if live[si] {
                continue;
            }
            live[si] = true;
            for u in step_of(all[si]).units() {
                buf.clear();
                reads_of(&g.units[g.gid(*u)], &mut buf);
                for r in &buf {
                    need(*r, &mut needed, &mut queue);
                }
            }
        }
    }

    // ---- removal --------------------------------------------------------------------------
    let dead: Vec<(bool, usize)> = all
        .iter()
        .zip(is_cand.iter().zip(&live))
        .filter(|(_, (c, l))| **c && !**l)
        .map(|(s, _)| *s)
        .collect();
    rep.dead_steps = dead.len();
    let mut dead_units: Vec<UnitRef> = Vec::new();
    for s in &dead {
        dead_units.extend_from_slice(step_of(*s).units());
    }
    rep.dead_units = dead_units.len();
    let mut gone_ico = vec![false; sch.ico.len()];
    let mut gone_comb = vec![false; sch.comb.len()];
    for (is_ico, i) in &dead {
        if *is_ico {
            gone_ico[*i] = true
        } else {
            gone_comb[*i] = true
        }
    }
    let mut keep_ico = Vec::new();
    for (i, st) in std::mem::take(&mut sch.ico).into_iter().enumerate() {
        if !gone_ico[i] {
            keep_ico.push(st);
        }
    }
    let mut keep_comb = Vec::new();
    for (i, st) in std::mem::take(&mut sch.comb).into_iter().enumerate() {
        if !gone_comb[i] {
            keep_comb.push(st);
        }
    }
    sch.ico = keep_ico;
    sch.comb = keep_comb;
    sch.dead.extend(dead_units);
    rep
}
