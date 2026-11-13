// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit-level copy chains: which bit of which variable a net bit is a copy of.
//!
//! `copy_forwards` follows whole-variable copies (`assign b = a;`, `child.clk_in = parent.clk`).
//! The clock networks of the XuanTie cores also route clocks through *bits*: a gate cell drives
//! `ie_wr_clk[i][j]` (an element of an unpacked array of vectors), a replication
//! `{32{kids_regs_clk[g]}}` fans one clock out to a vector, a flop's `.clk` takes one bit of
//! it. Each of those is a copy unit of one bit (or of a replicated bit), and a trigger on the
//! destination can sample the source: C906 has 773 clock triggers of which 295 are such bit
//! copies of the root clock, each sampled (and each its own clocked group) on every evaluation.
//!
//! # Exactness
//!
//! A bit `b` of cell `B` is *copy of* bit `a` of cell `A` when exactly one unit writes any bit of
//! the range `U` stores (no other unit's write interval, event-driven code and forces included,
//! overlaps it), `U` is a plain combinational unit whose whole body is
//! `B[lo..hi] = A[k..k+n]` (or `= {n{A[k]}}`; constants and index arithmetic aside), and the
//! destination variable is plain storage that nothing observes or forces. As for `fwd`, a
//! statically scheduled `U` has run on the settled `A` before any sampling point, so `b == a`
//! whenever a trigger samples it: sampling `a` instead gives the same value and the same edge.
//! Only chains whose every cell is a variable of the top instance are followed, all two-state or all
//! four-state (a four-state copy of equal type moves both planes: the planes of the destination are the
//! source's at every sampling point, unknown bits included).

use crate::{CombStep, Schedule, UnitRef};
use carc_analyze::Analysis;
use carc_analyze::footprint::Flags;
use carc_analyze::global::{CellId, CellKind};
use carc_analyze::units::UnitClass;
use carc_ir::*;
use std::collections::{HashMap, HashSet};

/// A bit: (cell index, bit offset in the cell's footprint layout).
pub type Bit = (usize, u64);

/// The end of a copy chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Variable of the top Definition holding the source bit.
    pub var: usize,
    /// Bit offset of the source in that variable (a one-bit variable: 0).
    pub bit: u64,
    /// The copy units of the chain, destination first.
    pub units: Vec<UnitRef>,
    /// The variables the chain passes through (the destination first, the source last).
    pub vars: Vec<usize>,
}

/// The bit copies decided for a design.
#[derive(Clone, Debug, Default)]
pub struct BitCopies {
    links: HashMap<Bit, (Bit, UnitRef)>,
    cell_var: HashMap<usize, usize>,
    var_cell: HashMap<usize, usize>,
    var_bits: HashMap<usize, u64>,
}

/// `CARC_NO_BIT_COPIES=1` (read when the pass runs) turns the pass off, for an A/B run.
pub fn enabled() -> bool {
    std::env::var_os("CARC_NO_BIT_COPIES").is_none()
}

impl BitCopies {
    /// Number of bit copies found.
    pub fn len(&self) -> usize {
        self.links.len()
    }

    /// No copy found.
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// The copy units, each with the variable it writes.
    pub fn units(&self) -> HashMap<UnitRef, usize> {
        let mut m = HashMap::new();
        for ((c, _), (_, u)) in &self.links {
            if let Some(&v) = self.cell_var.get(c) {
                m.insert(*u, v);
            }
        }
        m
    }

    /// Width in bits of top variable `v` as the footprint layout counts it.
    pub fn var_bits(&self, v: usize) -> Option<u64> {
        self.var_bits.get(&v).copied()
    }

    /// Follow the copies of bit `bit` of top variable `var` to their source. `None` when there is
    /// none (the bit is not a copy) or the chain ends in a cell that is no variable of the top
    /// instance.
    pub fn resolve(&self, var: usize, bit: u64) -> Option<Resolved> {
        let mut cur: Bit = (*self.var_cell.get(&var)?, bit);
        let mut units = Vec::new();
        let mut vars = vec![var];
        for _ in 0..64 {
            let Some(&(next, u)) = self.links.get(&cur) else {
                if units.is_empty() {
                    return None;
                }
                return Some(Resolved {
                    var: *self.cell_var.get(&cur.0)?,
                    bit: cur.1,
                    units,
                    vars,
                });
            };
            units.push(u);
            vars.push(*self.cell_var.get(&next.0)?);
            cur = next;
        }
        None
    }
}

/// `CARC_NO_BITFWD_X=1` (read when the pass runs): bit copies of four-state variables are not followed
/// (as before lane v9-xsched), only those of two-state ones.
pub fn four_state_enabled() -> bool {
    std::env::var_os("CARC_NO_BITFWD_X").is_none()
}

/// The state kind of type `t` when every leaf is a plain bit vector of one kind (arrays of them
/// included): `Some(false)` two-state, `Some(true)` four-state, `None` for any other shape (a view,
/// a mix, a real).
fn leaf_state(d: &Design, t: TypeId) -> Option<bool> {
    match d.types.get(t) {
        Type::Bits {
            four_state, view, ..
        } if view.is_none() => Some(*four_state),
        Type::Unpacked { elem, .. } => leaf_state(d, *elem),
        _ => None,
    }
}

/// Constant value of an index expression of `body` (the `sub`/`add` of constants the elaborator
/// leaves in place of a folded offset).
fn cval(d: &Design, def: DefId, body: &Body, v: ValueId, depth: u8) -> Option<i64> {
    if depth > 12 {
        return None;
    }
    let vd = body.values.get(v)?;
    let fit = |x: i64, w: u32, signed: bool| -> i64 {
        if w >= 64 {
            x
        } else if signed {
            let sh = 64 - w;
            (x << sh) >> sh
        } else {
            x & ((1i64 << w) - 1)
        }
    };
    let info = |v: ValueId| body.values.get(v).and_then(|x| d.types.bits_info(x.ty));
    match &vd.op {
        Op::Const(Const::Bits(c)) => {
            if c.has_unknown() || c.width > 64 {
                return None;
            }
            Some(fit(c.low_u64() as i64, c.width, c.signed))
        }
        Op::Read(Place::Var(p)) => match &d.defs[def].vars.get(*p)?.kind {
            VarKind::Param {
                value: Const::Bits(c),
            } if !c.has_unknown() && c.width <= 64 => {
                Some(fit(c.low_u64() as i64, c.width, c.signed))
            }
            _ => None,
        },
        Op::ZExt(a) => {
            let x = cval(d, def, body, *a, depth + 1)?;
            Some(fit(x, info(*a)?.width, false))
        }
        Op::SExt(a) => {
            let x = cval(d, def, body, *a, depth + 1)?;
            Some(fit(x, info(*a)?.width, true))
        }
        Op::Trunc(a) | Op::Cast(a) => {
            let x = cval(d, def, body, *a, depth + 1)?;
            let t = info(v)?;
            Some(fit(x, t.width, t.signed))
        }
        Op::Bin(op, a, b) => {
            let (x, y) = (
                cval(d, def, body, *a, depth + 1)?,
                cval(d, def, body, *b, depth + 1)?,
            );
            let r = match op {
                BinOp::Add => x.checked_add(y)?,
                BinOp::Sub => x.checked_sub(y)?,
                BinOp::Mul => x.checked_mul(y)?,
                _ => return None,
            };
            let t = info(v)?;
            Some(fit(r, t.width, t.signed))
        }
        _ => None,
    }
}

/// Constant value of value `v` of `body` (an index of a place), when it is one.
pub fn const_value(d: &Design, def: DefId, body: &Body, v: ValueId) -> Option<i64> {
    cval(d, def, body, v, 0)
}

/// Is the whole body `dst[0..n] = src[k..k+n]` or `dst[0..n] = {n{src[k]}}` of a read value of `rw`
/// bits? Everything that is not on the data path must be a constant. Returns `(k, replicated)`,
/// with `k` relative to the read footprint: when the analysis narrowed the read of a constant
/// select to the selected bits (`CARC_NARROW_READS=1`), the footprint already starts at `k`.
fn pure_copy(d: &Design, def: DefId, body: &Body, n: u64, rw: u64) -> Option<(u64, bool)> {
    if body.blocks.len() != 1 {
        return None;
    }
    if !matches!(body.blocks[body.entry].term, Terminator::Return(None)) {
        return None;
    }
    let is_param = |p: &VarId| {
        matches!(
            d.defs[def].vars.get(*p).map(|v| &v.kind),
            Some(VarKind::Param { .. })
        )
    };
    let mut write = None;
    let mut reads = 0;
    for (vid, vd) in body.values.iter_enumerated() {
        match &vd.op {
            Op::Write {
                place,
                value,
                kind: WriteKind::Blocking,
            } if write.is_none() && !matches!(place, Place::Concat(_)) => {
                write = Some((vid, *value));
            }
            Op::Read(Place::Var(p)) if is_param(p) => {}
            Op::Read(_) => reads += 1,
            _ => {}
        }
    }
    let (wid, wval) = write?;
    if reads != 1 {
        return None;
    }
    let width = |v: ValueId| {
        body.values
            .get(v)
            .and_then(|x| d.types.bits_info(x.ty))
            .map(|i| u64::from(i.width))
    };
    let mut on_path: HashSet<ValueId> = HashSet::new();
    on_path.insert(wid);
    let (mut x, mut replicated, mut k, mut ew) = (wval, false, 0u64, None);
    let mut read_id = None;
    for _ in 0..16 {
        on_path.insert(x);
        match &body.values[x].op {
            Op::Concat(vs) if vs.len() == 1 => x = vs[0],
            Op::Replicate(a, r) if !replicated && ew.is_none() && u64::from(*r) == n => {
                replicated = true;
                x = *a;
            }
            Op::Extract {
                value,
                lsb,
                width: w,
            } if ew.is_none() => {
                let c = cval(d, def, body, *lsb, 0)?;
                if c < 0 {
                    return None;
                }
                (k, ew) = (c as u64, Some(u64::from(*w)));
                on_path.insert(*lsb);
                x = *value;
            }
            Op::Read(Place::Var(p)) if is_param(p) => return None,
            Op::Read(_) => {
                read_id = Some(x);
                break;
            }
            _ => return None,
        }
    }
    let read_id = read_id?;
    // the bits copied: the extract's width, or the whole value
    let full = width(read_id)?;
    let w = ew.unwrap_or(full);
    if k + w > full {
        return None;
    }
    // the read footprint is the whole read value, or (a narrowed constant select) exactly the
    // extracted bits, which then start the footprint
    if full != rw {
        if ew != Some(rw) {
            return None;
        }
        k = 0;
    }
    // a replication copies one bit (of a one-bit value) to every bit of the destination range;
    // else the copy has the destination's width; no extension or truncation anywhere
    if replicated {
        if w != 1 {
            return None;
        }
    } else if w != n {
        return None;
    }
    if width(wval)? != n {
        return None;
    }
    // every other value is a constant
    for (vid, vd) in body.values.iter_enumerated() {
        if on_path.contains(&vid) || matches!(vd.op, Op::Write { .. }) {
            continue;
        }
        cval(d, def, body, vid, 0)?;
        let _ = vd;
    }
    Some((k, replicated))
}

/// Decide the bit copies of a single-instance design.
pub fn bit_copies(sch: &Schedule, d: &Design, a: &Analysis) -> BitCopies {
    let mut out = BitCopies::default();
    if d.insts.len() != 1 || d.tops.len() != 1 {
        return out;
    }
    let g = &a.global;
    let inst = d.tops[0];
    let def = d.insts[inst].def;
    for (c, ci) in g.cells.iter_enumerated() {
        if let CellKind::Var(i, v) = ci.kind
            && i == inst
        {
            out.cell_var.insert(c.index(), v.index());
            out.var_bits.insert(v.index(), ci.bits);
        }
    }
    for v in d.defs[def].vars.indices() {
        out.var_cell.insert(v.index(), g.var_cell(inst, v).index());
    }
    // every write interval per cell
    let mut wr_iv: HashMap<usize, Vec<(usize, u64, u64)>> = HashMap::new();
    for (gid, u) in g.units.iter_enumerated() {
        for w in u
            .writes
            .iter()
            .chain(u.writes_nba.iter())
            .chain(u.forced.iter())
        {
            wr_iv
                .entry(w.slot.index())
                .or_default()
                .push((gid.index(), w.lo, w.hi));
        }
    }
    let var_of = |c: usize| -> Option<VarId> {
        match g.cells[CellId::new(c)].kind {
            CellKind::Var(i, v) if i == inst => Some(v),
            _ => None,
        }
    };
    let plain_dst = |v: VarId, ci: &carc_analyze::global::CellInfo| -> bool {
        let var = &d.defs[def].vars[v];
        let kind_ok = match &ci.var_kind {
            Some(VarKind::Net { resolution, .. }) => *resolution == Resolution::Wire,
            Some(VarKind::Variable { .. }) => true,
            _ => false,
        };
        kind_ok
            && !matches!(var.kind, VarKind::Port { .. })
            && !var.attrs.public
            && !var.attrs.public_rd
            && !var.attrs.forceable
            && var.init.is_none()
    };
    let log = std::env::var_os("CARC_BITCOPY_LOG").is_some();
    let mut why: std::collections::BTreeMap<&'static str, usize> = Default::default();
    let classify = |ur: &UnitRef| -> Result<(Bit, Bit, u64, u64), &'static str> {
        let gid = g.gid(*ur);
        let u = &g.units[gid];
        if u.class != UnitClass::Comb {
            return Err("class");
        }
        if u.flags != Flags::default() || u.incomplete || g.is_nonlocal(gid) {
            return Err("flags");
        }
        if !u.writes_nba.is_empty() || !u.forced.is_empty() {
            return Err("nba/forced");
        }
        if u.writes.len() != 1 || u.reads.len() != 1 {
            return Err("not one read and one write");
        }
        let (w, r) = (u.writes.as_slice()[0], u.reads.as_slice()[0]);
        let (bc, ac) = (w.slot.index(), r.slot.index());
        if bc == ac {
            return Err("same cell");
        }
        if !w.exact || !r.exact || w.hi <= w.lo || r.hi <= r.lo {
            return Err("inexact footprint");
        }
        let (n, rw) = (w.hi - w.lo, r.hi - r.lo);
        if n > 1 << 16 {
            return Err("widths differ");
        }
        let (Some(bv), Some(_)) = (var_of(bc), var_of(ac)) else {
            return Err("not top variables");
        };
        let (bi, ai) = (&g.cells[w.slot], &g.cells[r.slot]);
        if !plain_dst(bv, bi) {
            return Err("destination not plain");
        }
        // both ends of a link have the same state kind (a four-state copy of a four-state bit moves
        // both planes, so it is as exact as a two-state one; a copy between kinds converts)
        match (
            bi.ty.and_then(|t| leaf_state(d, t)),
            ai.ty.and_then(|t| leaf_state(d, t)),
        ) {
            (Some(x), Some(y)) if x == y && (!x || four_state_enabled()) => {}
            _ => return Err("type"),
        }
        // nobody else writes any bit of the range
        if wr_iv[&bc]
            .iter()
            .any(|&(o, lo, hi)| o != gid.index() && lo < w.hi && w.lo < hi)
        {
            return Err("other writer");
        }
        let unit = &a.defs[d.insts[ur.inst].def].units[ur.unit];
        let bid = match unit.origin {
            carc_analyze::units::UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
            carc_analyze::units::UnitOrigin::Conn { body, .. } => body,
        };
        let Some((k, repl)) = pure_copy(d, def, &d.defs[def].bodies[bid], n, rw) else {
            return Err("body is not a pure copy");
        };
        Ok(((bc, w.lo), (ac, r.lo + k), n, if repl { 1 } else { n }))
    };
    for st in sch.ico.iter().chain(sch.comb.iter()) {
        let CombStep::Unit(ur) = st else {
            *why.entry("loop").or_default() += 1;
            continue;
        };
        match classify(ur) {
            Ok(((bc, wlo), (ac, rlo), n, m)) => {
                for j in 0..n {
                    let src_bit = if m == 1 { rlo } else { rlo + j };
                    out.links.insert((bc, wlo + j), ((ac, src_bit), *ur));
                }
                *why.entry("copy").or_default() += 1;
            }
            Err(e) => *why.entry(e).or_default() += 1,
        }
    }
    if log {
        eprintln!("BITCOPY units: {why:?}");
        for vs in std::env::var("CARC_BITCOPY_VARS")
            .unwrap_or_default()
            .split(',')
        {
            let Ok(v) = vs.parse::<usize>() else { continue };
            let Some(&c) = out.var_cell.get(&v) else {
                continue;
            };
            eprintln!("BITVAR v{v} cell {c} bits {:?}", out.var_bits.get(&v));
            for (gid, u) in g.units.iter_enumerated() {
                if u.writes.iter().any(|w| w.slot.index() == c) {
                    let ur = g.unit_ref(gid);
                    let in_comb = sch
                        .ico
                        .iter()
                        .chain(sch.comb.iter())
                        .any(|st| matches!(st, CombStep::Unit(x) if *x == ur));
                    eprintln!(
                        "  writer {gid:?} class {:?} in_comb {in_comb} writes {:?} reads {:?} verdict {:?}",
                        u.class,
                        u.writes.as_slice(),
                        u.reads.as_slice().iter().take(4).collect::<Vec<_>>(),
                        classify(&ur).map(|_| "copy")
                    );
                }
            }
        }
    }
    out
}
