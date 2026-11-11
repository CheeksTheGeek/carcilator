// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Copy forwarding: static readers of a plain copy `assign b = a;` read `a` instead
//! (`docs/skipping.md`, "trick 3" as the measurements shaped it).
//!
//! The clock-network logic of the XuanTie cores (E902: 17% of the unit evaluations, the clusters
//! the activity counters showed woken by every clock edge) is made of *copies of the clock*
//! through the hierarchy (`child.clk_in = parent.clk`), not of gates: of E902's unit evaluations
//! 28.6% are pure copies. Evaluating a copy costs a function, a store, a compare and a dirty mark;
//! its readers could read the source. Verilator does that in `V3Gate`; the existing `alias`
//! machinery of `stat.rs` does it for trigger sources only.
//!
//! # Exactness
//!
//! `b` has exactly one writer, the copy unit `U` (so nothing else, event-driven code included,
//! stores to it), is not observable (no top port, `public`, `forceable`, initialiser), and has
//! the very type of `a`. A statically scheduled reader `R` runs after `U` in the levelized order
//! (the comb graph has the edge `a -> U -> b -> R` and the schedule is not changed), and `U` has
//! run on the settled `a` by then, so `b == a` at every instant `R` runs: reading `a` instead
//! gives the same value, bit for bit, in two- and four-state alike (a copy of equal types does
//! not convert). Three things could still make the two reads differ and are excluded:
//!
//! * a reader that *writes* `a` blockingly (inside one unit the read of `b` would see the old
//!   value, the read of `a` the new one);
//! * a reader that is not a plain combinational or clocked unit (an `initial`/`final`
//!   body can read before the first settle; a level-sensitive or latch body keeps previous
//!   terms of its own): then no reader of `b` is forwarded;
//! * `a` or `b` of unequal width or type (wider than 64 bits only with `CARC_FWD_WIDE=1`; packed structs are bit vectors with a view).
//!
//! The change detection stays exact: the readers are marked when `a` changes (they are readers of
//! `a` now), which is when `b` would have changed. `U` is dropped by the planner only when no
//! emitted read, trigger or event-driven reference of `b` is left.

use crate::{CombStep, Schedule, UnitRef};
use carc_analyze::Analysis;
use carc_analyze::footprint::Flags;
use carc_analyze::global::CellKind;
use carc_analyze::units::{UnitClass, UnitOrigin};
use carc_ir::*;
use std::collections::HashMap;

/// The forwarding decided for a design.
#[derive(Clone, Debug, Default)]
pub struct CopyFwd {
    /// Variable `b` (index in the top Definition) -> the variable it forwards to (chains
    /// resolved).
    pub map: HashMap<usize, usize>,
    /// The copy unit of each forwarded variable.
    pub unit: HashMap<usize, UnitRef>,
    /// The forwarded variables some unit other than the copy read before the forwarding.
    pub was_read: std::collections::HashSet<usize>,
}

/// `CARC_NO_FWD=1` (read when the pass runs) keeps every read as it is, for an A/B run.
pub fn enabled() -> bool {
    std::env::var_os("CARC_NO_FWD").is_none()
}

/// Copies of more than 64 bits (wide vectors, packed structs: equal types are bit-identical
/// whatever the width, so the exactness argument above does not depend on it) are forwarded
/// too with `CARC_FWD_WIDE=1` (read when the pass runs). Opt in: the final plans of BlackParrot
/// and Vortex are byte-identical with it (the copies the first plan still has are gone by then,
/// docs/spikes/v8-bpperf4.md), so it has no measured benefit to put against the unvalidated
/// change on other designs.
pub fn wide_enabled() -> bool {
    std::env::var_os("CARC_FWD_WIDE").is_some()
}

/// Decide the copy forwarding of a single-instance design (a plain top or a flattened hierarchy).
pub fn copy_forwards(sch: &Schedule, d: &Design, a: &Analysis) -> CopyFwd {
    let mut out = CopyFwd::default();
    if d.insts.len() != 1 || d.tops.len() != 1 {
        return out;
    }
    let g = &a.global;
    let inst = d.tops[0];
    let def = d.insts[inst].def;
    // writers and readers per cell
    let n = g.ncells();
    let mut writers = vec![0u32; n];
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (gid, u) in g.units.iter_enumerated() {
        for w in u
            .writes
            .iter()
            .chain(u.writes_nba.iter())
            .chain(u.forced.iter())
        {
            writers[w.slot.index()] += 1;
        }
        let mut seen = std::collections::BTreeSet::new();
        for r in u.reads.iter().chain(u.trigger.iter()) {
            seen.insert(r.slot.index());
        }
        for w in &u.watches {
            for r in w.acc.iter().chain(w.iff_reads.iter()) {
                seen.insert(r.slot.index());
            }
        }
        if let Some(c) = &u.control_reads {
            for r in c.iter() {
                seen.insert(r.slot.index());
            }
        }
        for c in seen {
            readers[c].push(gid.index());
        }
    }
    let var_of = |c: usize| -> Option<VarId> {
        match g.cells[carc_analyze::global::CellId::new(c)].kind {
            CellKind::Var(i, v) if i == inst => Some(v),
            _ => None,
        }
    };
    let cell_name = |c: usize| -> String {
        match var_of(c) {
            Some(v) => d.defs[def].vars[v].name.as_str().to_string(),
            None => format!("cell{c}"),
        }
    };
    let observable = |v: VarId| -> bool {
        let var = &d.defs[def].vars[v];
        matches!(var.kind, VarKind::Port { .. })
            || var.attrs.public
            || var.attrs.public_rd
            || var.attrs.forceable
            || var.init.is_some()
    };
    let log = std::env::var_os("CARC_FWD_LOG").is_some();
    let mut cand: HashMap<usize, (usize, UnitRef)> = HashMap::new();
    let steps = sch.ico.iter().chain(sch.comb.iter());
    for st in steps {
        let CombStep::Unit(ur) = st else { continue };
        let gid = g.gid(*ur);
        let u = &g.units[gid];
        if u.class != UnitClass::Comb
            || u.flags != Flags::default()
            || u.incomplete
            || !u.writes_nba.is_empty()
            || !u.forced.is_empty()
            || g.is_nonlocal(gid)
            || u.writes.len() != 1
            || u.reads.len() != 1
        {
            if log && u.writes.len() == 1 && u.reads.len() == 1 {
                eprintln!(
                    "fwd: reject unit {gid:?}: class {:?} flags {:?} incomplete {} nonlocal {}",
                    u.class,
                    u.flags,
                    u.incomplete,
                    g.is_nonlocal(gid)
                );
            }
            continue;
        }
        let (w, r) = (u.writes.as_slice()[0], u.reads.as_slice()[0]);
        let (bc, ac) = (w.slot.index(), r.slot.index());
        if bc == ac {
            continue;
        }
        let (Some(bv), Some(av)) = (var_of(bc), var_of(ac)) else {
            continue;
        };
        let (bi, ai) = (&g.cells[w.slot], &g.cells[r.slot]);
        if !(w.lo == 0 && w.hi == bi.bits && r.lo == 0 && r.hi == ai.bits && w.exact && r.exact)
            || bi.bits != ai.bits
            || (bi.bits > 64 && !wide_enabled())
            || bi.ty != ai.ty
            || !bi
                .ty
                .is_some_and(|t| matches!(d.types.get(t), Type::Bits { .. }))
            || observable(bv)
            || writers[bc] != 1
        {
            if log {
                eprintln!(
                    "fwd: reject copy {} <- {}: bits {} {} ty {:?} {:?} exact {} {} observable {} writers {}",
                    cell_name(bc),
                    cell_name(ac),
                    bi.bits,
                    ai.bits,
                    bi.ty,
                    ai.ty,
                    w.exact,
                    r.exact,
                    observable(bv),
                    writers[bc]
                );
            }
            continue;
        }
        let plain_net = |c: &carc_analyze::global::CellInfo| match &c.var_kind {
            Some(VarKind::Net { resolution, .. }) => *resolution == Resolution::Wire,
            Some(VarKind::Variable { .. }) => true,
            _ => false,
        };
        // (a top input is plain storage the host writes: a fine source)
        let src_ok = plain_net(ai)
            || matches!(
                ai.var_kind,
                Some(VarKind::Port {
                    dir: PortDir::Input
                })
            );
        if !plain_net(bi) || !src_ok {
            continue;
        }
        // the body is exactly `b = a` (constants aside)
        let unit = &a.defs[d.insts[ur.inst].def].units[ur.unit];
        let bid = match unit.origin {
            UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let body = &d.defs[def].bodies[bid];
        let mut read_id = None;
        let mut ok = true;
        let mut wrote = false;
        for (vid, vd) in body.values.iter_enumerated() {
            match &vd.op {
                Op::Const(_) => {}
                Op::Read(Place::Var(x)) if *x == av && read_id.is_none() => read_id = Some(vid),
                Op::Write {
                    place: Place::Var(x),
                    value,
                    kind: WriteKind::Blocking,
                } if *x == bv && Some(*value) == read_id && !wrote => wrote = true,
                _ => ok = false,
            }
        }
        if !ok || !wrote {
            continue;
        }
        cand.insert(bc, (ac, *ur));
    }
    // readers must all be plain comb or clocked units that do not write the source
    // (a clock-gate latch promoted from a Level unit, `carc_analyze::units::promote_level_latches`,
    // has no memo of its terms: it reads like a comb unit)
    let class_ok = |u: &carc_analyze::units::Unit| {
        matches!(u.class, UnitClass::Comb | UnitClass::Clocked)
            || (u.class == UnitClass::Latch
                && u.kind == Some(ProcKind::Always)
                && std::env::var_os("CARC_NO_LATCH_FWD").is_none())
    };
    let mut ok_set: HashMap<usize, (usize, UnitRef)> = HashMap::new();
    'cand: for (bc, (ac, ur)) in &cand {
        for &r in &readers[*bc] {
            let ru = &g.units[carc_analyze::global::GUnitId::new(r)];
            let is_copy = g.gid(*ur).index() == r;
            if is_copy {
                continue;
            }
            if !class_ok(ru) || ru.flags.suspends || ru.flags.forks {
                continue 'cand;
            }
            if ru.writes.iter().any(|w| w.slot.index() == *ac) {
                continue 'cand;
            }
        }
        ok_set.insert(*bc, (*ac, *ur));
    }
    // resolve chains (`c = b`, `b = a`), guarding cycles
    for (&bc, &(ac, ur)) in &ok_set {
        // the cells the chain passes through: a reader of `bc` may write none of them (it would
        // read the new value of the cell it forwards to; the check above only saw the first link)
        let mut chain = vec![ac];
        let mut src = ac;
        for _ in 0..64 {
            match ok_set.get(&src) {
                Some(&(next, _)) => {
                    src = next;
                    chain.push(next);
                }
                None => break,
            }
        }
        if src == bc || chain.contains(&bc) {
            continue;
        }
        let me = g.gid(ur).index();
        if readers[bc].iter().any(|&r| {
            r != me
                && g.units[carc_analyze::global::GUnitId::new(r)]
                    .writes
                    .iter()
                    .any(|w| chain.contains(&w.slot.index()))
        }) {
            continue;
        }
        let (Some(bv), Some(sv)) = (var_of(bc), var_of(src)) else {
            continue;
        };
        out.map.insert(bv.index(), sv.index());
        out.unit.insert(bv.index(), ur);
        if readers[bc].iter().any(|r| *r != g.gid(ur).index()) {
            out.was_read.insert(bv.index());
        }
    }
    // bisect knob: keep the forwards of the N lowest-numbered variables
    // (`CARC_FWD_LIMIT=N`, `CARC_FWD_FROM=M` skips the first M)
    let lim: usize = std::env::var("CARC_FWD_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let from: usize = std::env::var("CARC_FWD_FROM")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if lim != usize::MAX || from != 0 {
        let mut keys: Vec<usize> = out.map.keys().copied().collect();
        keys.sort_unstable();
        for (i, k) in keys.into_iter().enumerate() {
            if i < from || i >= from.saturating_add(lim) {
                out.map.remove(&k);
                out.unit.remove(&k);
                out.was_read.remove(&k);
            }
        }
    }
    if std::env::var_os("CARC_FWD_LOG").is_some() {
        let mut keys: Vec<usize> = out.map.keys().copied().collect();
        keys.sort_unstable();
        let all = std::env::var("CARC_FWD_LOG").is_ok_and(|v| v == "all");
        for k in keys.into_iter().take(if all { usize::MAX } else { 12 }) {
            let nm = |v: usize| d.defs[def].vars[VarId::new(v)].name.as_str().to_string();
            eprintln!(
                "fwd: v{k} {} <- v{} {}",
                nm(k),
                out.map[&k],
                nm(out.map[&k])
            );
        }
    }
    out
}
