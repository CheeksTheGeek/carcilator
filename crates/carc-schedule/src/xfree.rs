// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Structural X-freedom: which variables of a single-instance design can never hold an X or Z bit.
//!
//! A cell is *X-free* when no bit of it is X or Z at any instant. The proof is a greatest fixed
//! point over the cells (as [`crate::zfree`]): every candidate is assumed X-free and is dropped
//! when a store to it might not be, or when its first value might not be known.
//!
//! * **First value.** A four-state variable nothing wrote is X (LRM 6.8, Table 6-7), so a
//!   candidate needs a declaration initialiser that is a known plain value. Nothing weaker counts:
//!   a reset that dominates the reads is dynamic knowledge, not a structural fact.
//! * **Stores.** Every store to the cell is of an X-free value: a constant without X/Z bits, a
//!   parameter likewise, a read of an X-free cell, a value of two-state type, the result of an
//!   operation that maps known operands to a known result (no division or modulo, no `**`, no
//!   select that can leave its operand), `===`/`!==` of anything.
//! * **Nets** are never candidates (a net starts as Z; LRM 6.6).
//!
//! [`census`] prints the numbers of the tiers (`CARC_XFREE_CENSUS=1`), [`x_free`] is the proof.

use carc_analyze::Analysis;
use carc_analyze::global::CellKind;
use carc_analyze::units::UnitOrigin;
use carc_ir::*;
use std::collections::HashMap;

/// The X-free cells of a design (cell index in the global view).
#[derive(Clone, Debug, Default)]
pub struct XFree {
    ok: Vec<bool>,
}

impl XFree {
    /// Is the cell proven X-free?
    pub fn cell(&self, c: usize) -> bool {
        self.ok.get(c).copied().unwrap_or(false)
    }

    /// How many cells are proven X-free.
    pub fn count(&self) -> usize {
        self.ok.iter().filter(|b| **b).count()
    }
}

fn const_known(c: &Const) -> bool {
    match c {
        Const::Bits(b) => b.unknown.iter().all(|u| *u == 0),
        _ => false,
    }
}

fn plain_op(op: &Op) -> bool {
    matches!(
        op,
        Op::Read(_)
            | Op::Write {
                kind: WriteKind::Blocking | WriteKind::NonBlocking { .. },
                ..
            }
            | Op::Const(_)
            | Op::Un(..)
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
    ) || matches!(op, Op::SysCall(_, args) if args.iter().all(|a| matches!(a, Arg::Val(_))))
}

struct UnitInfo<'a> {
    inst: InstId,
    def: DefId,
    body: &'a Body,
    writes: Vec<usize>,
    reads: Vec<usize>,
    plain: bool,
    clocked: bool,
}

fn root_var(p: &Place) -> Option<VarId> {
    match p.root()? {
        Place::Var(v) => Some(*v),
        _ => None,
    }
}

/// Is the place the whole variable, with nothing selected?
fn whole_var(p: &Place) -> Option<VarId> {
    match p {
        Place::Var(v) => Some(*v),
        _ => None,
    }
}

struct Ctx<'a> {
    d: &'a Design,
    g: &'a carc_analyze::global::GlobalView,
}

impl Ctx<'_> {
    fn four(&self, ui: &UnitInfo, v: ValueId) -> bool {
        self.d
            .types
            .bits_info(ui.body.values[v].ty)
            .is_none_or(|i| i.four_state)
    }

    fn value_xfree(
        &self,
        ui: &UnitInfo,
        v: ValueId,
        ok: &[bool],
        memo: &mut Vec<Option<bool>>,
        depth: u32,
    ) -> bool {
        if let Some(r) = memo[v.index()] {
            return r;
        }
        if depth > 200 {
            return false;
        }
        let body = ui.body;
        if self.d.types.bits_info(body.values[v].ty).is_some() && !self.four(ui, v) {
            memo[v.index()] = Some(true);
            return true;
        }
        let rec =
            |x: ValueId, memo: &mut Vec<Option<bool>>| self.value_xfree(ui, x, ok, memo, depth + 1);
        let r = match &body.values[v].op {
            Op::Const(c) => const_known(c),
            Op::Read(p) => match whole_var(p) {
                Some(x) => match &self.d.defs[ui.def].vars[x].kind {
                    VarKind::Param { value } => const_known(value),
                    _ => ok[self.g.var_cell(ui.inst, x).index()],
                },
                None => false,
            },
            Op::Un(..) => {
                let Op::Un(_, a) = &body.values[v].op else {
                    unreachable!()
                };
                rec(*a, memo)
            }
            Op::Bin(op, l, r2) => match op {
                BinOp::CaseEq | BinOp::CaseNe => true,
                BinOp::Div | BinOp::Mod | BinOp::Pow => false,
                _ => rec(*l, memo) && rec(*r2, memo),
            },
            Op::Concat(vs) => vs.iter().all(|x| rec(*x, memo)),
            Op::Replicate(x, _) | Op::ZExt(x) | Op::SExt(x) | Op::Trunc(x) | Op::Cast(x) => {
                rec(*x, memo)
            }
            Op::Mux(c, x, y) => rec(*c, memo) && rec(*x, memo) && rec(*y, memo),
            _ => false,
        };
        memo[v.index()] = Some(r);
        r
    }

    fn stores_xfree(&self, ui: &UnitInfo, c: usize, ok: &[bool]) -> bool {
        let body = ui.body;
        let mut memo: Vec<Option<bool>> = vec![None; body.values.len()];
        for (_, vd) in body.values.iter_enumerated() {
            let Op::Write { place, value, .. } = &vd.op else {
                continue;
            };
            match root_var(place) {
                Some(v) => {
                    if self.g.var_cell(ui.inst, v).index() != c {
                        continue;
                    }
                    // a part or element store keeps the other bits; the value stored is checked
                    // like any other and a select address that may be unknown stores nowhere
                    if whole_var(place).is_none() {
                        return false;
                    }
                    if !self.value_xfree(ui, *value, ok, &mut memo, 0) {
                        return false;
                    }
                }
                None => {
                    if !matches!(place.root(), Some(Place::Local(_))) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// The cells proven X-free. `with_init = false` is the upper bound that ignores the first value
/// (the census prints it beside the sound set).
fn solve(d: &Design, a: &Analysis, with_init: bool) -> Option<(XFree, Vec<UnitCensus>)> {
    let g = &a.global;
    if d.insts.len() != 1 || d.tops.len() != 1 || !d.exports.is_empty() {
        return None;
    }
    let inst = d.tops[0];
    let def = d.insts[inst].def;
    let n = g.ncells();
    let mut ok = vec![false; n];
    let mut inits: Vec<(usize, UnitInfo, ValueId)> = Vec::new();
    for (c, ci) in g.cells.iter_enumerated() {
        let CellKind::Var(i, v) = ci.kind else {
            continue;
        };
        if i != inst || ci.constant {
            continue;
        }
        let var = &d.defs[def].vars[v];
        let four = ci.ty.is_some_and(|t| {
            matches!(
                d.types.get(t),
                Type::Bits {
                    view: None,
                    four_state: true,
                    ..
                }
            )
        });
        if !four || !matches!(var.kind, VarKind::Variable { .. }) {
            continue;
        }
        let mut ok_init = !with_init;
        if let Some(b) = var.init {
            let body = &d.defs[def].bodies[b];
            let ret = body.blocks.iter().find_map(|bl| match &bl.term {
                Terminator::Return(Some(v)) => Some(*v),
                _ => None,
            });
            match ret {
                Some(r)
                    if body.blocks.len() == 1
                        && body
                            .values
                            .iter()
                            .all(|v| plain_op(&v.op) && !matches!(v.op, Op::Write { .. })) =>
                {
                    inits.push((
                        c.index(),
                        UnitInfo {
                            inst,
                            def,
                            body,
                            writes: Vec::new(),
                            reads: Vec::new(),
                            plain: true,
                            clocked: false,
                        },
                        r,
                    ));
                    ok_init = true;
                }
                _ => ok_init = false,
            }
        }
        let a = &var.attrs;
        ok[c.index()] = ok_init && !a.public && !a.public_rd && !a.forceable && !a.proc_tri;
    }
    for (vi, var) in d.defs[def].vars.iter_enumerated() {
        if matches!(var.kind, VarKind::Port { .. }) {
            ok[g.var_cell(inst, vi).index()] = false;
        }
    }
    let mut units: Vec<UnitInfo> = Vec::new();
    for (gid, u) in g.units.iter_enumerated() {
        let ur = g.unit_ref(gid);
        let udef = d.insts[ur.inst].def;
        let au = &a.defs[udef].units[ur.unit];
        let bid = match au.origin {
            UnitOrigin::Proc(p) => d.defs[udef].procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let body = &d.defs[udef].bodies[bid];
        let mut writes: Vec<usize> = Vec::new();
        for w in u
            .writes
            .iter()
            .chain(u.writes_nba.iter())
            .chain(u.forced.iter())
        {
            let c = w.slot.index();
            if !writes.contains(&c) {
                writes.push(c);
            }
        }
        let mut reads: Vec<usize> = Vec::new();
        for r in u.reads.iter().chain(u.trigger.iter()) {
            let c = r.slot.index();
            if !reads.contains(&c) {
                reads.push(c);
            }
        }
        let plain = !u.incomplete
            && u.forced.is_empty()
            && !g.is_nonlocal(gid)
            && !u.flags.opaque_calls
            && !u.flags.dpi
            && !u.flags.dpi_call
            && !u.flags.forces
            && body.values.iter().all(|v| plain_op(&v.op));
        units.push(UnitInfo {
            inst: ur.inst,
            def: udef,
            body,
            writes,
            reads,
            plain,
            clocked: !u.clocks.is_empty(),
        });
    }
    let cx = Ctx { d, g };
    if std::env::var_os("CARC_XFREE_DEBUG").is_some() {
        for (i, ui) in units.iter().enumerate() {
            eprintln!(
                "xfree unit {i}: plain {} writes {:?} reads {:?} ops {}",
                ui.plain,
                ui.writes,
                ui.reads,
                ui.body.values.len()
            );
        }
    }
    loop {
        let mut changed = false;
        for ui in &units {
            for &c in &ui.writes {
                if ok[c] && !(ui.plain && cx.stores_xfree(ui, c, &ok)) {
                    ok[c] = false;
                    changed = true;
                }
            }
        }
        for (c, ui, r) in &inits {
            if ok[*c] && !cx.value_xfree(ui, *r, &ok, &mut vec![None; ui.body.values.len()], 0) {
                ok[*c] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // unsafe variant for the reducer that must fail: every candidate that has a known first value is declared free
    if std::env::var_os("CARC_XFREE_UNSAFE").is_some() {
        for (c, ci) in g.cells.iter_enumerated() {
            if matches!(ci.kind, CellKind::Var(i, _) if i == inst) && !ci.constant {
                ok[c.index()] = true;
            }
        }
    }
    let uc: Vec<UnitCensus> = units
        .iter()
        .map(|ui| UnitCensus {
            clocked: ui.clocked,
            plain: ui.plain,
            all_reads_free: ui.reads.iter().all(|&c| {
                ok[c] || g.cells[carc_ir::id::<carc_analyze::global::CellId>(c)].constant
            }),
            all_writes_free: !ui.writes.is_empty() && ui.writes.iter().all(|&c| ok[c]),
        })
        .collect();
    Some((XFree { ok }, uc))
}

struct UnitCensus {
    clocked: bool,
    plain: bool,
    all_reads_free: bool,
    all_writes_free: bool,
}

/// Decide the X-free cells of a single-instance design.
pub fn x_free(d: &Design, a: &Analysis) -> XFree {
    solve(d, a, true).map(|r| r.0).unwrap_or_default()
}

/// `CARC_XFREE_CENSUS=1`: print the tiers to stderr.
pub fn census(d: &Design, a: &Analysis) {
    if std::env::var_os("CARC_XFREE_CENSUS").is_none() {
        return;
    }
    let g = &a.global;
    let Some((sound, units)) = solve(d, a, true) else {
        eprintln!("xfree census: not a single-instance design");
        return;
    };
    let (upper, uunits) = solve(d, a, false).unwrap();
    let mut four = 0usize;
    let mut nets = 0usize;
    let mut inited = 0usize;
    let inst = d.tops[0];
    let def = d.insts[inst].def;
    for (_, ci) in g.cells.iter_enumerated() {
        let CellKind::Var(i, v) = ci.kind else {
            continue;
        };
        if i != inst || ci.constant {
            continue;
        }
        let four_ty = ci.ty.is_some_and(|t| {
            matches!(
                d.types.get(t),
                Type::Bits {
                    four_state: true,
                    ..
                }
            )
        });
        if !four_ty {
            continue;
        }
        four += 1;
        if matches!(d.defs[def].vars[v].kind, VarKind::Net { .. }) {
            nets += 1;
        }
        if d.defs[def].vars[v].init.is_some() {
            inited += 1;
        }
    }
    let cnt = |u: &[UnitCensus], f: &dyn Fn(&UnitCensus) -> bool| u.iter().filter(|x| f(x)).count();
    let mut by: HashMap<&str, usize> = HashMap::new();
    by.insert("units", units.len());
    eprintln!(
        "xfree census: four-state bit-vector cells {four} (nets {nets}, with a declaration initialiser {inited}); X-free by structure {} ; upper bound without the first value {}",
        sound.count(),
        upper.count()
    );
    for (name, u) in [("sound", &units), ("upper", &uunits)] {
        eprintln!(
            "xfree census [{name}]: units {} (clocked {}); plain {}; every read X-free {} (clocked {}); every write X-free {} (clocked {}); both {} (clocked {})",
            u.len(),
            cnt(u, &|x| x.clocked),
            cnt(u, &|x| x.plain),
            cnt(u, &|x| x.all_reads_free),
            cnt(u, &|x| x.all_reads_free && x.clocked),
            cnt(u, &|x| x.all_writes_free),
            cnt(u, &|x| x.all_writes_free && x.clocked),
            cnt(u, &|x| x.all_writes_free && x.all_reads_free),
            cnt(u, &|x| x.all_writes_free && x.all_reads_free && x.clocked),
        );
    }
}
