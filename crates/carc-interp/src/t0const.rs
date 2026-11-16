// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Nets that settle to a known constant at time 0 and stay there (lane v9-t0e).
//!
//! IEEE 1800-2023 6.6 gives a net the value z until a driver says otherwise, 4.9.1 evaluates
//! every continuous assignment once at time 0 to propagate constant values, and 9.4.2 Table 9-2
//! makes z -> 0 and x -> 0 a negedge, z -> 1 and x -> 1 a posedge. 4.7 does not order that update
//! against the start of the `always` blocks that wait on the net, so both outcomes are legal; the
//! rule of this lane picks "the block was armed first": an edge control armed at time 0 on such a
//! net sees the edge once.
//!
//! This module only finds the nets. A net is *settled constant* when it is a four-state net (or a
//! port, or a variable without initialiser: x -> const is an edge too) whose every driver is a
//! continuous assignment or port connection that evaluates, with the operator evaluator of the
//! interpreter, to the same known constant once the nets it reads are settled constants
//! themselves (gate primitives and gate-cell instances reduce to this after elaboration). The
//! analysis is demand driven and only follows the cone of the nets asked for.
//!
//! Excluded: variables with a declaration initialiser (6.8: initialised before any process
//! starts, so no edge), nets of other kinds (`wand`, `supply0`, `trireg`, user nettypes, ...),
//! `public` / `proc_tri` storage, anything force or release touches, port aliases (`inout`,
//! `ref`, interfaces), partial drivers, and bodies with control flow or any effect but the store.

use crate::{BitVec, Value, coerce, from_const};
use carc_analyze::{Analysis, SlotId, UnitOrigin, slots::Ctx};
use carc_ir::{
    Const, Design, NetKind, Op, PortBinding, Resolution, Terminator, VarKind, WriteKind,
};
use carc_ir::{Idx, Place};
use std::collections::{HashMap, HashSet};

/// `CARC_NO_T0_CONST_EDGE=1` turns the rule off (interpreter and generator).
pub fn disabled() -> bool {
    std::env::var_os("CARC_NO_T0_CONST_EDGE").is_some()
}

fn foldable(op: &Op) -> bool {
    matches!(
        op,
        Op::Un(..)
            | Op::Bin(..)
            | Op::Inside(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..)
    )
}

/// The settled-constant nets of a design, asked for by cell.
pub struct SettledConst<'a> {
    d: &'a Design,
    an: &'a Analysis,
    /// Cells that may not be treated as constants (aliases and what they alias).
    excluded: HashSet<usize>,
    memo: HashMap<usize, Option<BitVec>>,
    busy: HashSet<usize>,
    forced: Option<HashSet<usize>>,
}

impl<'a> SettledConst<'a> {
    pub fn new(d: &'a Design, an: &'a Analysis) -> Self {
        let g = &an.global;
        let mut excluded = HashSet::new();
        for (iid, inst) in d.insts.iter_enumerated() {
            for pb in &inst.ports {
                if let PortBinding::Alias { port, target } = pb {
                    excluded.insert(g.var_cell(iid, *port).index());
                    let parent = inst.parent.unwrap_or(iid);
                    if let Some(ti) = carc_analyze::slots::resolve_path(d, parent, &target.path) {
                        excluded.insert(g.var_cell(ti, target.var).index());
                    }
                }
            }
        }
        SettledConst {
            d,
            an,
            excluded,
            memo: HashMap::new(),
            busy: HashSet::new(),
            forced: None,
        }
    }

    /// Bit 0 of the constant the cell settles to, or `None` when it is not a settled constant.
    pub fn bit0(&mut self, cell: usize) -> Option<u8> {
        if !self.starts_unknown(cell) {
            return None;
        }
        let v = self.value(cell)?;
        Some(u8::from(v.bit(0) == crate::bitvec::Bit::One))
    }

    /// The constant a cell settles to.
    pub fn value(&mut self, cell: usize) -> Option<BitVec> {
        if let Some(m) = self.memo.get(&cell) {
            return m.clone();
        }
        if !self.busy.insert(cell) {
            return None;
        }
        let r = self.compute(cell);
        self.busy.remove(&cell);
        self.memo.insert(cell, r.clone());
        r
    }

    /// The variable of a cell, when it is one of an instance.
    fn var_of(&self, cell: usize) -> Option<(&'a carc_ir::Var, carc_ir::InstId)> {
        if cell >= self.an.global.cells.len() {
            return None;
        }
        let carc_analyze::global::CellKind::Var(inst, var) =
            self.an.global.cells[carc_analyze::global::CellId::new(cell)].kind
        else {
            return None;
        };
        Some((&self.d.defs[self.d.insts[inst].def].vars[var], inst))
    }

    /// Does the cell start at z or x, so that the constant arrives as an edge? A net or port does; a variable only
    /// without an initialiser (6.8: an initialised variable already holds its value when the processes start).
    fn starts_unknown(&self, cell: usize) -> bool {
        let Some((v, _)) = self.var_of(cell) else {
            return false;
        };
        let ok = match &v.kind {
            VarKind::Net { kind, resolution } => {
                matches!(kind, NetKind::Wire | NetKind::Tri) && *resolution == Resolution::Wire
            }
            VarKind::Port { .. } => true,
            VarKind::Variable { .. } => v.init.is_none(),
            _ => false,
        };
        ok && !v.attrs.public
            && !v.attrs.proc_tri
            && !self.excluded.contains(&cell)
            && self.d.types.bits_info(v.ty).is_some_and(|i| i.four_state)
    }

    /// Cells some unit forces, releases or assigns procedurally.
    fn forced_cells(&mut self) -> &HashSet<usize> {
        let g = &self.an.global;
        self.forced.get_or_insert_with(|| {
            let mut set = HashSet::new();
            for u in g.units.iter() {
                for a in u.forced.iter() {
                    set.insert(a.slot.index());
                }
            }
            set
        })
    }

    fn compute(&mut self, cell: usize) -> Option<BitVec> {
        let (d, an) = (self.d, self.an);
        let g = &an.global;
        if self.excluded.contains(&cell) {
            return None;
        }
        let (v, vinst) = self.var_of(cell)?;
        let bi = d.types.bits_info(v.ty)?;
        let slot = SlotId::new(cell);
        let drivers = g.drivers.of_slot(slot);
        if drivers.is_empty() {
            // a variable with a constant initialiser that nothing ever writes holds it for the whole run (the net
            // `wire rst = zero_v;` of a testbench); as a source only: it starts with that value, no edge
            if matches!(v.kind, VarKind::Variable { .. })
                && !v.attrs.public
                && !v.attrs.public_rd
                && !v.attrs.forceable
                && !v.attrs.proc_tri
                && !self.forced_cells().contains(&cell)
                && let Some(ib) = v.init
            {
                let b = &d.defs[d.insts[vinst].def].bodies[ib];
                if b.blocks.len() == 1
                    && let Terminator::Return(Some(r)) = b.blocks[b.entry].term
                    && let Op::Const(Const::Bits(cb)) = &b.values[r].op
                    && cb.width == bi.width
                    && cb.unknown.iter().all(|u| *u == 0)
                {
                    return Some(BitVec::from_const(cb));
                }
            }
            return None;
        }
        if !self.starts_unknown(cell) {
            return None;
        }
        let mut result: Option<BitVec> = None;
        for e in drivers {
            if e.nba || e.acc.lo != 0 || e.acc.hi != u64::from(bi.width) || !e.acc.exact {
                return None;
            }
            let u = &g.units[e.unit];
            if u.incomplete || u.forced.touches(slot) {
                return None;
            }
            let r = g.unit_ref(e.unit);
            let def = d.insts[r.inst].def;
            let dd = &d.defs[def];
            let body = match u.origin {
                UnitOrigin::Proc(p) => {
                    if dd.procs[p].kind != carc_ir::ProcKind::ContAssign {
                        return None;
                    }
                    dd.procs[p].body
                }
                UnitOrigin::Conn { body, .. } => body,
            };
            let val = self.eval_write(r.inst, def, body, cell)?;
            if val.width() != bi.width {
                return None;
            }
            match &result {
                None => result = Some(val),
                Some(prev) if *prev == val => {}
                Some(_) => return None,
            }
        }
        result
    }

    /// Run a straight-line driver body on constants and return the whole-variable value it
    /// stores into `target`.
    fn eval_write(
        &mut self,
        inst: carc_ir::InstId,
        def: carc_ir::DefId,
        body: carc_ir::BodyId,
        target: usize,
    ) -> Option<BitVec> {
        let (d, an) = (self.d, self.an);
        let b = &d.defs[def].bodies[body];
        if b.blocks.len() != 1 || !matches!(b.blocks[b.entry].term, Terminator::Return(None)) {
            return None;
        }
        let slots = &an.defs[def].slots;
        let cell_of = |p: &Place| -> Option<usize> {
            if !matches!(p, Place::Var(_) | Place::Hier(..)) {
                return None;
            }
            let s = slots.root_slot(Ctx::Def, p)?;
            if an.global.is_variant(inst, s) {
                return None;
            }
            Some(an.global.cell(inst, s).index())
        };
        let mut vals: Vec<Value> = vec![Value::Void; b.values.len()];
        let mut out: Option<BitVec> = None;
        for &vid in &b.blocks[b.entry].ops {
            let vd = &b.values[vid];
            match &vd.op {
                Op::Const(c @ Const::Bits(_)) => {
                    vals[vid.index()] = coerce(&d.types, vd.ty, from_const(c));
                }
                Op::Read(p) => {
                    let c = cell_of(p)?;
                    let v = self.value(c)?;
                    vals[vid.index()] = coerce(&d.types, vd.ty, Value::Bits(v));
                }
                Op::Write {
                    place,
                    value,
                    kind: WriteKind::Blocking,
                } => {
                    let c = cell_of(place)?;
                    let Value::Bits(v) = &vals[value.index()] else {
                        return None;
                    };
                    if c == target {
                        out = Some(v.clone());
                    }
                }
                op if foldable(op) => {
                    let mut all = true;
                    op.operands(&mut |o| all &= !matches!(vals[o.index()], Value::Void));
                    if !all {
                        return None;
                    }
                    let r = crate::pure::eval_pure_op(&d.types, b, &vals, vd).ok()?;
                    vals[vid.index()] = coerce(&d.types, vd.ty, r);
                }
                _ => return None,
            }
        }
        let v = out?;
        // known bits only, whole width of the target
        if v.has_unknown() {
            return None;
        }
        Some(v)
    }
}

/// Every `(instance, variable, bit 0)` that an edge control armed at time 0 (`always @(posedge a or negedge b)`, an explicit
/// sensitivity list) watches whole, that settles to a known constant, and whose edge z/x -> constant is one of Table 9-2: the
/// `negedge` of a net that settles to 0, the `posedge` of one that settles to 1. Empty when the design is not four-state with X
/// initial values or `CARC_NO_T0_CONST_EDGE` is set. Ports that alias another variable never appear.
pub fn time0_edge_cells(d: &Design, an: &Analysis) -> Vec<(usize, usize, u8)> {
    use carc_ir::{Edge, Sensitivity};
    let mut out: Vec<(usize, usize, u8)> = Vec::new();
    if !d.x_initial || disabled() {
        return out;
    }
    let mut sc: Option<SettledConst> = None;
    let (mut terms, mut edge_terms) = (0usize, 0usize);
    for (iid, inst) in d.insts.iter_enumerated() {
        let def = &d.defs[inst.def];
        for p in def.procs.iter() {
            let Sensitivity::Explicit(e) = &p.sens else {
                continue;
            };
            for t in &e.terms {
                if !matches!(t.edge, Edge::Pos | Edge::Neg) {
                    continue;
                }
                let slots = &an.defs[inst.def].slots;
                let Some(s) = (match &t.place {
                    Place::Var(_) | Place::Hier(..) => slots.root_slot(Ctx::Def, &t.place),
                    _ => None,
                }) else {
                    continue;
                };
                let cell = an.global.cell(iid, s);
                let carc_analyze::global::CellKind::Var(ci, cv) = an.global.cells[cell].kind else {
                    continue;
                };
                let sc = sc.get_or_insert_with(|| SettledConst::new(d, an));
                let Some(b) = sc.bit0(cell.index()) else {
                    continue;
                };
                edge_terms += 1;
                if (t.edge == Edge::Pos && b == 1) || (t.edge == Edge::Neg && b == 0) {
                    terms += 1;
                    out.push((ci.index(), cv.index(), b));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        for (i, v, b) in out.iter().take(12) {
            let inst = &d.insts[carc_ir::InstId::new(*i)];
            eprintln!(
                "carc-native:   t0 const net {}.{} = {b}",
                inst.name.as_str(),
                d.defs[inst.def].vars[carc_ir::VarId::new(*v)].name.as_str()
            );
        }
        eprintln!(
            "carc-native: time-0 constant-net edges (v9-t0e): {terms} edge controls fire ({} distinct nets); {edge_terms} edge terms on settled-constant nets",
            out.len()
        );
    }
    out
}
