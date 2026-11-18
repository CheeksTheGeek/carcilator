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
    /// Variable `b` (index in the top Definition) whose single continuous driver is a pure
    /// select / extension / truncation / concatenation of other variables -> the bits of `b`
    /// that are bits of another variable (lane v9-winl, "selection forwarding", see
    /// [`sel_enabled`]). A read of `b` that lies inside one segment reads the source instead.
    /// The copy unit is in `unit` too.
    pub sel: HashMap<usize, Vec<SelSeg>>,
}

/// Bits `[lo, lo + len)` of a forwarded variable are bits `[src_lo, src_lo + len)` of `src`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelSeg {
    /// First bit in the forwarded variable.
    pub lo: u32,
    /// Number of bits.
    pub len: u32,
    /// The source variable (index in the top Definition).
    pub src: usize,
    /// First bit in the source.
    pub src_lo: u32,
}

/// `CARC_NO_SELFWD=1` (read when the pass runs) keeps every read of a select/extension/concatenation
/// wire as it is, for an A/B run.
pub fn sel_enabled() -> bool {
    std::env::var_os("CARC_NO_SELFWD").is_none()
}

/// A piece of the value a copy unit stores, most significant first.
#[derive(Clone, Copy, Debug)]
enum Piece {
    /// `len` bits of `var` from bit `lo`.
    Src { var: VarId, lo: u32, len: u32 },
    /// `len` bits that are something else (a constant, a gate): not forwardable.
    Hole { len: u32 },
}

/// The constant a value is (through zero-extension and casts), when it is a known 64-bit one.
fn const_idx(body: &Body, v: ValueId) -> Option<i64> {
    match &body.values[v].op {
        Op::Const(Const::Bits(c)) if c.unknown.iter().all(|u| *u == 0) => {
            if c.value.iter().skip(1).any(|x| *x != 0) {
                return None;
            }
            i64::try_from(c.value.first().copied().unwrap_or(0)).ok()
        }
        Op::ZExt(x) | Op::Cast(x) => const_idx(body, *x),
        _ => None,
    }
}

/// The (variable, low bit, width) a read place selects, constant selects inside the variable only.
fn sel_place(d: &Design, def: DefId, body: &Body, p: &Place) -> Option<(VarId, u32, u32)> {
    match p {
        Place::Var(x) => {
            let ty = d.defs[def].vars[*x].ty;
            match d.types.get(ty) {
                Type::Bits {
                    view: None, width, ..
                } => Some((*x, 0, *width)),
                _ => None,
            }
        }
        Place::Slice(b, i, w, _) => {
            let (x, lo, len) = sel_place(d, def, body, b)?;
            let c = u32::try_from(const_idx(body, *i)?).ok()?;
            (c.checked_add(*w)? <= len).then_some((x, lo + c, *w))
        }
        Place::Index(b, i) => {
            let (x, lo, len) = sel_place(d, def, body, b)?;
            let c = u32::try_from(const_idx(body, *i)?).ok()?;
            (c < len).then_some((x, lo + c, 1))
        }
        _ => None,
    }
}

/// Decompose the value `v` of a copy body into pieces, most significant first. `None`: the body
/// does something a pure expression cannot (a call, an unsupported type).
fn pieces(d: &Design, def: DefId, body: &Body, v: ValueId, out: &mut Vec<Piece>) -> Option<()> {
    let vd = &body.values[v];
    let info = d.types.bits_info(vd.ty)?;
    let w = info.width;
    let hole = |out: &mut Vec<Piece>| out.push(Piece::Hole { len: w });
    match &vd.op {
        Op::Read(p) => match sel_place(d, def, body, p) {
            Some((x, lo, len)) if len == w => {
                let vi = d.types.bits_info(d.defs[def].vars[x].ty)?;
                if vi.four_state == info.four_state {
                    out.push(Piece::Src { var: x, lo, len })
                } else {
                    hole(out)
                }
            }
            _ => hole(out),
        },
        Op::Const(_) => hole(out),
        Op::ZExt(x) => {
            let xi = d.types.bits_info(body.values[*x].ty)?;
            if xi.four_state != info.four_state || xi.width > w {
                return None;
            }
            if w > xi.width {
                out.push(Piece::Hole { len: w - xi.width });
            }
            pieces(d, def, body, *x, out)?;
        }
        Op::Trunc(x) => {
            let xi = d.types.bits_info(body.values[*x].ty)?;
            if xi.four_state != info.four_state || xi.width < w {
                return None;
            }
            let mut inner = Vec::new();
            pieces(d, def, body, *x, &mut inner)?;
            slice_pieces(&inner, 0, w, out);
        }
        Op::Extract { value, lsb, width } => {
            let xi = d.types.bits_info(body.values[*value].ty)?;
            let inside = const_idx(body, *lsb)
                .and_then(|c| u32::try_from(c).ok())
                .filter(|c| c.checked_add(*width).is_some_and(|e| e <= xi.width))
                .filter(|_| xi.four_state == info.four_state && *width == w);
            match inside {
                Some(c) => {
                    let mut inner = Vec::new();
                    pieces(d, def, body, *value, &mut inner)?;
                    slice_pieces(&inner, c, w, out);
                }
                // outside the value: X / 0 bits, or a dynamic offset
                None => hole(out),
            }
        }
        Op::Replicate(x, n) => {
            let mut inner = Vec::new();
            pieces(d, def, body, *x, &mut inner)?;
            for _ in 0..*n {
                out.extend(inner.iter().copied());
            }
            let tot: u32 = inner.iter().map(piece_len).sum::<u32>() * *n;
            if tot != w {
                return None;
            }
        }
        Op::Cast(x) => {
            let xi = d.types.bits_info(body.values[*x].ty)?;
            if xi.four_state != info.four_state || xi.width != w {
                hole(out);
            } else {
                pieces(d, def, body, *x, out)?;
            }
        }
        Op::Concat(vs) => {
            let mut tot = 0;
            for x in vs {
                let before = out.len();
                pieces(d, def, body, *x, out)?;
                for p in &out[before..] {
                    tot += match p {
                        Piece::Src { len, .. } | Piece::Hole { len } => *len,
                    };
                }
            }
            if tot != w {
                return None;
            }
        }
        // anything else is a pure value op (or a side effect: refused by the caller's scan)
        _ => hole(out),
    }
    Some(())
}

fn piece_len(p: &Piece) -> u32 {
    match p {
        Piece::Src { len, .. } | Piece::Hole { len } => *len,
    }
}

/// The `len` bits from bit `lo` of the value made of `pieces` (most significant first), as pieces.
fn slice_pieces(pieces: &[Piece], lo: u32, len: u32, out: &mut Vec<Piece>) {
    let mut top: u32 = pieces.iter().map(piece_len).sum();
    for p in pieces {
        let l = piece_len(p);
        let (pl, ph) = (top - l, top); // this piece covers bits [pl, ph)
        top = pl;
        let (a, b) = (pl.max(lo), ph.min(lo + len));
        if a >= b {
            continue;
        }
        match *p {
            Piece::Src { var, lo: slo, .. } => out.push(Piece::Src {
                var,
                lo: slo + (a - pl),
                len: b - a,
            }),
            Piece::Hole { .. } => out.push(Piece::Hole { len: b - a }),
        }
    }
}

/// Is every value of the body a pure value operation, with `Write` only of `b`?
fn pure_body(body: &Body) -> bool {
    if body.blocks.len() != 1 {
        return false;
    }
    body.values.iter().all(|vd| {
        matches!(
            vd.op,
            Op::Read(Place::Var(_) | Place::Slice(..) | Place::Index(..))
                | Op::Write {
                    place: Place::Var(_),
                    kind: WriteKind::Blocking,
                    ..
                }
                | Op::Const(_)
                | Op::Un(..)
                | Op::Bin(..)
                | Op::Concat(_)
                | Op::Replicate(..)
                | Op::Extract { .. }
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
                | Op::Cast(_)
                | Op::Mux(..)
        )
    })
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

/// Is value `op` of `body` a bitwise identity of the read `rid`: `rid | 0`, `rid ^ 0` or
/// `rid & 1...1` with a constant of the full width of the result, which has the type of `rid`?
fn identity_of(d: &Design, body: &Body, op: ValueId, rid: ValueId) -> bool {
    let Op::Bin(bop, x, y) = &body.values[op].op else {
        return false;
    };
    let other = if *x == rid {
        *y
    } else if *y == rid {
        *x
    } else {
        return false;
    };
    if body.values[op].ty != body.values[rid].ty {
        return false;
    }
    let Op::Const(Const::Bits(c)) = &body.values[other].op else {
        return false;
    };
    let Some(info) = d.types.bits_info(body.values[op].ty) else {
        return false;
    };
    if c.width != info.width || c.unknown.iter().any(|u| *u != 0) {
        return false;
    }
    let w = c.width as usize;
    let bit = |i: usize| (c.value[i / 64] >> (i % 64)) & 1;
    match bop {
        BinOp::Or | BinOp::Xor => (0..w).all(|i| bit(i) == 0),
        BinOp::And => (0..w).all(|i| bit(i) == 1),
        _ => false,
    }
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
    let mut zf: Option<crate::zfree::ZFree> = None;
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
            if log {
                eprintln!("fwd: reject kind {} <- {}", cell_name(bc), cell_name(ac));
            }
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
        let mut wrote = None;
        let mut ident = None;
        for (vid, vd) in body.values.iter_enumerated() {
            match &vd.op {
                Op::Const(_) => {}
                Op::Read(Place::Var(x)) if *x == av && read_id.is_none() => read_id = Some(vid),
                Op::Bin(BinOp::Or | BinOp::Xor | BinOp::And, ..) if ident.is_none() => {
                    ident = Some(vid)
                }
                Op::Write {
                    place: Place::Var(x),
                    value,
                    kind: WriteKind::Blocking,
                } if *x == bv && wrote.is_none() => wrote = Some(*value),
                _ => ok = false,
            }
        }
        let (Some(rid), true, Some(wv)) = (read_id, ok, wrote) else {
            continue;
        };
        match ident {
            None => {
                if wv != rid {
                    continue;
                }
            }
            Some(op) => {
                // `a | 0`, `a ^ 0`, `a & 1..1`: a copy exactly when `a` is never `z` (X and
                // the numbers pass through unchanged), see `zfree`
                if wv != op
                    || !crate::zfree::enabled()
                    || !identity_of(d, body, op, rid)
                    || !zf
                        .get_or_insert_with(|| crate::zfree::z_free(d, a))
                        .cell(ac)
                {
                    continue;
                }
            }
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
                if log {
                    eprintln!(
                        "fwd: reject reader-writes {} <- {} (unit {r})",
                        cell_name(*bc),
                        cell_name(*ac)
                    );
                }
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
    // selection forwarding (lane v9-winl): a single-driver wire that is a select / extension /
    // truncation / concatenation of other variables; reads inside one segment read the source
    // Only in designs with at most `CARC_SELFWD_MAX_GROUPS` (default 64) clocked groups. A reader of a
    // forwarded select is woken (a clocked reader is not skipped) by every change of the whole source
    // instead of its own bits. Where the few clock domains run every cycle (Servant 2 groups, EL2 44)
    // that costs nothing and the dropped copy units win (-8.5 % instructions on serv); E902 (95 gated
    // clock domains) lost +2.2 % instructions with all forwards, all in clocked readers, and with the
    // comb readers alone (148 of 394) equal instructions but +1.8 % cycles (branch mispredicts of the
    // dirty-word walk), so it is left as it was.
    let max_groups: usize = std::env::var("CARC_SELFWD_MAX_GROUPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(64);
    if sel_enabled() && sch.clocked.len() <= max_groups {
        let census = std::env::var_os("CARC_FWD_CENSUS").is_some();
        let mut cell_of_var: HashMap<usize, usize> = HashMap::new();
        for c in 0..n {
            if let Some(v) = var_of(c) {
                cell_of_var.insert(v.index(), c);
            }
        }
        let plain_net = |c: &carc_analyze::global::CellInfo| match &c.var_kind {
            Some(VarKind::Net { resolution, .. }) => *resolution == Resolution::Wire,
            Some(VarKind::Variable { .. }) => true,
            _ => false,
        };
        let bits_ty = |c: &carc_analyze::global::CellInfo| {
            c.ty.is_some_and(|t| matches!(d.types.get(t), Type::Bits { view: None, .. }))
        };
        let mut scand: HashMap<usize, (usize, UnitRef, Vec<SelSeg>)> = HashMap::new();
        // census counters: reason -> count
        let mut cen: std::collections::BTreeMap<&'static str, usize> = Default::default();
        let steps = sch.ico.iter().chain(sch.comb.iter());
        for st in steps {
            let CombStep::Unit(ur) = st else { continue };
            let gid = g.gid(*ur);
            let u = &g.units[gid];
            if u.class != UnitClass::Comb || u.writes.len() != 1 {
                continue;
            }
            if u.flags != Flags::default()
                || u.incomplete
                || !u.writes_nba.is_empty()
                || !u.forced.is_empty()
                || g.is_nonlocal(gid)
            {
                *cen.entry("unit not a plain comb unit").or_default() += 1;
                continue;
            }
            let w = u.writes.as_slice()[0];
            let bc = w.slot.index();
            let Some(bv) = var_of(bc) else {
                *cen.entry("target not a top variable").or_default() += 1;
                continue;
            };
            let bi = &g.cells[w.slot];
            if out.map.contains_key(&bv.index()) {
                *cen.entry("forwarded whole copy (old rule)").or_default() += 1;
                continue;
            }
            if !(w.lo == 0 && w.hi == bi.bits && w.exact) {
                if census && std::env::var("CARC_FWD_CENSUS").is_ok_and(|v| v == "3") {
                    let unit = &a.defs[d.insts[ur.inst].def].units[ur.unit];
                    let bid = match unit.origin {
                        UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
                        UnitOrigin::Conn { body, .. } => body,
                    };
                    let body = &d.defs[def].bodies[bid];
                    let ops: Vec<String> = body
                        .values
                        .iter()
                        .map(|vd| format!("{:?}", vd.op))
                        .collect();
                    eprintln!(
                        "fwd-partial: {} [{}..{}) of {} pure={} writers={} <- {}",
                        cell_name(bc),
                        w.lo,
                        w.hi,
                        bi.bits,
                        pure_body(body),
                        writers[bc],
                        ops.join(" ; ")
                    );
                }
                *cen.entry("partial write of the target").or_default() += 1;
                continue;
            }
            if writers[bc] != 1 {
                *cen.entry("multiple writers").or_default() += 1;
                continue;
            }
            if observable(bv) {
                *cen.entry("observable (port/public/forceable/init)")
                    .or_default() += 1;
                continue;
            }
            if bi.bits > 64 || !bits_ty(bi) || !plain_net(bi) {
                *cen.entry("target wide / not a plain bit vector")
                    .or_default() += 1;
                continue;
            }
            let unit = &a.defs[d.insts[ur.inst].def].units[ur.unit];
            let bid = match unit.origin {
                UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
                UnitOrigin::Conn { body, .. } => body,
            };
            let body = &d.defs[def].bodies[bid];
            if !pure_body(body) {
                *cen.entry("body not a pure expression").or_default() += 1;
                continue;
            }
            let mut wrote = None;
            for vd in body.values.iter() {
                if let Op::Write {
                    place: Place::Var(x),
                    value,
                    ..
                } = &vd.op
                    && *x == bv
                    && wrote.is_none()
                {
                    wrote = Some(*value);
                }
            }
            let Some(wv) = wrote else {
                *cen.entry("body not a pure expression").or_default() += 1;
                continue;
            };
            let Some(winfo) = d.types.bits_info(body.values[wv].ty) else {
                continue;
            };
            let Some(binfo) = d.types.bits_info(d.defs[def].vars[bv].ty) else {
                continue;
            };
            if winfo.width != binfo.width || winfo.four_state != binfo.four_state {
                *cen.entry("four-state / width mismatch of the stored value")
                    .or_default() += 1;
                continue;
            }
            let mut ps = Vec::new();
            if pieces(d, def, body, wv, &mut ps).is_none() {
                *cen.entry("body not a pure expression").or_default() += 1;
                continue;
            }
            // segments, most significant piece first
            let mut pos = binfo.width;
            let mut segs: Vec<SelSeg> = Vec::new();
            let (mut nsrc, mut nhole, mut srcs) = (0, 0, std::collections::BTreeSet::new());
            for pc in &ps {
                match *pc {
                    Piece::Hole { len } => {
                        pos -= len.min(pos);
                        nhole += 1;
                    }
                    Piece::Src { var, lo, len } => {
                        pos -= len.min(pos);
                        let ok = var != bv
                            && cell_of_var.get(&var.index()).is_some_and(|&c| {
                                let ci = &g.cells[carc_analyze::global::CellId::new(c)];
                                ci.bits <= 64
                                    && bits_ty(ci)
                                    && (plain_net(ci)
                                        || matches!(
                                            ci.var_kind,
                                            Some(VarKind::Port {
                                                dir: PortDir::Input
                                            })
                                        ))
                            });
                        if !ok {
                            nhole += 1;
                            continue;
                        }
                        nsrc += 1;
                        srcs.insert(var.index());
                        segs.push(SelSeg {
                            lo: pos,
                            len,
                            src: var.index(),
                            src_lo: lo,
                        });
                    }
                }
            }
            // merge adjacent segments of one source (`{a[7:4], a[3:0]}`)
            segs.sort_by_key(|s| s.lo);
            let mut merged: Vec<SelSeg> = Vec::new();
            for sg in segs {
                if let Some(l) = merged.last_mut()
                    && l.src == sg.src
                    && l.lo + l.len == sg.lo
                    && l.src_lo + l.len == sg.src_lo
                {
                    l.len += sg.len;
                    continue;
                }
                merged.push(sg);
            }
            let whole = ps.len() == 1
                && matches!(ps[0], Piece::Src { var, lo: 0, len } if len == binfo.width
                    && d.types.bits_info(d.defs[def].vars[var].ty).is_some_and(|i| i.width == len));
            let kind = if whole {
                "whole copy of unequal type (old rule)"
            } else if nsrc == 0 {
                "no variable bits (constant / gate)"
            } else if ps.len() == 1 {
                "part-select / extension of one variable"
            } else if srcs.len() == 1 && nhole == 0 {
                "concatenation of one variable's bits"
            } else if nhole == 0 {
                "concatenation of variables"
            } else {
                "mixed variable bits and gates"
            };
            *cen.entry(kind).or_default() += 1;
            if census && nsrc == 0 && std::env::var("CARC_FWD_CENSUS").is_ok_and(|v| v == "2") {
                let ops: Vec<String> = body
                    .values
                    .iter()
                    .map(|vd| format!("{:?}", vd.op))
                    .collect();
                eprintln!("fwd-body: {} <- {}", cell_name(bc), ops.join(" ; "));
            }
            if whole || merged.is_empty() {
                continue;
            }
            scand.insert(bv.index(), (bc, *ur, merged));
        }
        // readers: plain comb / clocked units that write none of the cells the reads end at
        let var_succ = |x: usize, scand: &HashMap<usize, (usize, UnitRef, Vec<SelSeg>)>| {
            let mut v = Vec::new();
            if let Some(&m) = out.map.get(&x) {
                v.push(m);
            }
            if let Some((_, _, sg)) = scand.get(&x) {
                v.extend(sg.iter().map(|s| s.src));
            }
            v
        };
        let mut ok_sel: HashMap<usize, (UnitRef, Vec<SelSeg>)> = HashMap::new();
        for (bv, (bc, ur, segs)) in &scand {
            // the variables a read of `bv` can end at, through every forwarding
            let mut reach: std::collections::BTreeSet<usize> = Default::default();
            let mut work: Vec<usize> = segs.iter().map(|s| s.src).collect();
            let mut cyc = false;
            while let Some(x) = work.pop() {
                if x == *bv {
                    cyc = true;
                    break;
                }
                if reach.insert(x) {
                    work.extend(var_succ(x, &scand));
                }
            }
            if cyc || reach.len() > 4096 {
                *cen.entry("rejected: forwarding cycle").or_default() += 1;
                continue;
            }
            let cells: Vec<usize> = reach
                .iter()
                .filter_map(|x| cell_of_var.get(x).copied())
                .collect();
            let mut good = true;
            for &r in &readers[*bc] {
                let ru = &g.units[carc_analyze::global::GUnitId::new(r)];
                if g.gid(*ur).index() == r {
                    continue;
                }
                if !class_ok(ru) || ru.flags.suspends || ru.flags.forks {
                    *cen.entry("rejected: read by a dynamic / level / suspending unit")
                        .or_default() += 1;
                    good = false;
                    break;
                }
                // (a non-blocking store takes effect after every read of the step: only blocking stores matter)
                if ru.writes.iter().any(|w| {
                    cells.contains(&w.slot.index())
                        && !ru.writes_nba.iter().any(|n| n.slot == w.slot)
                }) {
                    *cen.entry("rejected: a reader writes a source").or_default() += 1;
                    good = false;
                    break;
                }
            }
            if good {
                *cen.entry("FORWARDED (selection)").or_default() += 1;
                ok_sel.insert(*bv, (*ur, segs.clone()));
            }
        }
        // A reader of a forwarded select wakes on every change of the whole source, not of its own
        // bits: a source with many forwarded selects (a bus whose bits feed one flop each) would wake
        // all of them (E902's CLIC: 136 selects of `busif_kid_wdata`, +2.2 % instructions). Selects
        // of a source with more than `CARC_SELFWD_FANOUT` forwarded selects stay stored.
        let cap: usize = std::env::var("CARC_SELFWD_FANOUT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(usize::MAX);
        let mut fan: HashMap<usize, usize> = HashMap::new();
        for (_, segs) in ok_sel.values() {
            for s in segs {
                *fan.entry(s.src).or_default() += 1;
            }
        }
        for (bv, (ur, mut segs)) in ok_sel {
            let before = segs.len();
            segs.retain(|s| fan[&s.src] <= cap);
            if segs.len() < before {
                *cen.entry("dropped: source with a large fan-out of selects")
                    .or_default() += 1;
            }
            if segs.is_empty() {
                continue;
            }
            out.unit.insert(bv, ur);
            out.sel.insert(bv, segs);
        }
        if census {
            for (k, v) in &cen {
                eprintln!("fwd-census: {v:5}  {k}");
            }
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
    // the same bisect knob for the selection forwards (`CARC_SEL_LIMIT=N`, `CARC_SEL_FROM=M`)
    let slim: usize = std::env::var("CARC_SEL_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let sfrom: usize = std::env::var("CARC_SEL_FROM")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if slim != usize::MAX || sfrom != 0 {
        let mut keys: Vec<usize> = out.sel.keys().copied().collect();
        keys.sort_unstable();
        for (i, k) in keys.into_iter().enumerate() {
            if i < sfrom || i >= sfrom.saturating_add(slim) {
                out.sel.remove(&k);
                out.unit.remove(&k);
            }
        }
    }
    if std::env::var("CARC_FWD_LOG").is_ok_and(|v| v == "sel") {
        let nm = |v: usize| d.defs[def].vars[VarId::new(v)].name.as_str().to_string();
        let mut keys: Vec<usize> = out.sel.keys().copied().collect();
        keys.sort_unstable();
        for k in keys {
            let segs: Vec<String> = out.sel[&k]
                .iter()
                .map(|s| format!("[{}+:{}]={}[{}]", s.lo, s.len, nm(s.src), s.src_lo))
                .collect();
            eprintln!("fwd-sel: v{k} {} <- {}", nm(k), segs.join(" "));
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
