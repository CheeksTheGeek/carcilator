// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Z-freedom: which variables of a single-instance design can never hold a `z` bit.
//!
//! In four-state `v | 0`, `v ^ 0` and `v & 1...1` are `v` only for a `v` whose bits are 0, 1 or
//! X: a `z` bit comes out as X (LRM 11.4.8, table 11-3), so the two-state fold of a copy through
//! such an identity (`assign en2 = en | 1'b0;`, the clock-gate cells of the VeeR cores) is not a
//! four-state identity unless the operand is proven free of `z`. This is that proof.
//!
//! # The fact
//!
//! A cell is *Z-free* when no bit of it is `z` at any instant. It is proven as a greatest fixed
//! point: every candidate is assumed Z-free, and is dropped when a store to it might not be.
//! Induction over the sequence of stores (the initial value of a variable is X or a number, never
//! `z`) makes the surviving set sound.
//!
//! A candidate is a variable or a `wire`-resolved net of the one instance that nothing outside
//! the units can write or observe the driver of: not a port of the top (the host drives it), not
//! `public`/`public_rd`/`forceable`/`proc_tri`, without an initialiser, a plain bit vector. A net
//! also needs one driver unit that stores the whole of it (an undriven net bit is `z`); resolution
//! of drivers that are never `z` is never `z`.
//!
//! A unit's stores are Z-free when its body is made of operations the analysis understands (below)
//! and every value stored to a variable is Z-free:
//!
//! * a constant without `z` bits;
//! * a read of a Z-free variable (any part of it: an out-of-range select reads X) or of a parameter
//!   that is a constant without `z` bits;
//! * the result of a unary operation, of any binary operation except the shifts (their result
//!   holds the `z` bits of the left operand), of `inside`: those produce 0, 1 or X;
//! * a shift of a Z-free left operand; a concatenation, replication, extract, extension, truncation,
//!   cast or conditional of Z-free operands (the X-merge of a conditional of Z-free arms is Z-free).
//!
//! A system call whose arguments are all values ($display, $finish) stores nothing. Anything else in a unit's body (calls, system calls with places, aggregates, hierarchical or class places,
//! `force`, an unseen callee) makes every cell the unit writes not Z-free. A design with a DPI
//! export has no Z-free cell (C can call an export that writes a variable behind the units' backs).
//!
//! On with `CARC_ZFREE=1` (read when the pass runs). Unsafe variant for the reducer that must fail:
//! `CARC_ZFREE_UNSAFE=1` declares every cell Z-free.

use carc_analyze::Analysis;
use carc_analyze::global::CellKind;
use carc_analyze::units::UnitOrigin;
use carc_ir::*;
use std::collections::HashMap;

/// The Z-free cells of a design (cell index in the global view).
#[derive(Clone, Debug, Default)]
pub struct ZFree {
    ok: Vec<bool>,
}

impl ZFree {
    /// Is the cell proven Z-free?
    pub fn cell(&self, c: usize) -> bool {
        self.ok.get(c).copied().unwrap_or(false)
    }

    /// How many cells are proven Z-free.
    pub fn count(&self) -> usize {
        self.ok.iter().filter(|b| **b).count()
    }
}

/// Opt in: `CARC_ZFREE=1` (read when the pass runs) turns the proof, and the forwarding of identity copies that rests on
/// it, on. Measured on EH1 asic dhry with `--x-initial 0`, where 394 clock-gate `enable` copies are forwarded: 51.49 G
/// instructions without, 51.82 G with (17.49 / 17.53 G cycles, min of 5), the generated code 0.5 % smaller; E902 and EL2
/// unchanged. The copies are comb units inside clusters that skip while their input is unchanged, so removing them saves
/// little (v9-xsched2).
pub fn enabled() -> bool {
    std::env::var_os("CARC_ZFREE").is_some_and(|v| v != "0")
}

fn const_zfree(c: &Const) -> bool {
    match c {
        Const::Bits(b) => b
            .value
            .iter()
            .zip(b.unknown.iter())
            .all(|(v, u)| v & u == 0),
        _ => false,
    }
}

/// The ops a Z-free body may hold besides the stores (reads of locals are allowed but never
/// Z-free; a store to a local is harmless).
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
    /// Cells it writes.
    writes: Vec<usize>,
    /// Understood body (else every written cell is dropped).
    plain: bool,
}

/// The root variable of a place stored to, when it is a variable of this instance.
fn root_var(p: &Place) -> Option<VarId> {
    match p.root()? {
        Place::Var(v) => Some(*v),
        _ => None,
    }
}

/// Decide the Z-free cells of a single-instance design.
pub fn z_free(d: &Design, a: &Analysis) -> ZFree {
    let g = &a.global;
    let mut out = ZFree::default();
    if !enabled() || d.insts.len() != 1 || d.tops.len() != 1 || !d.exports.is_empty() {
        return out;
    }
    let inst = d.tops[0];
    let def = d.insts[inst].def;
    let n = g.ncells();
    let mut ok = vec![false; n];
    let mut inits: Vec<(usize, UnitInfo, ValueId)> = Vec::new();
    // candidates
    for (c, ci) in g.cells.iter_enumerated() {
        let CellKind::Var(i, v) = ci.kind else {
            continue;
        };
        if i != inst || ci.constant {
            continue;
        }
        let var = &d.defs[def].vars[v];
        // a declaration initialiser is a store too: a body returning one plain value
        let mut ok_init = true;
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
                            plain: true,
                        },
                        r,
                    ));
                }
                _ => ok_init = false,
            }
        }
        let plain_kind = match &ci.var_kind {
            Some(VarKind::Variable { .. }) => true,
            Some(VarKind::Net { resolution, .. }) => *resolution == Resolution::Wire,
            _ => false,
        };
        let bits = ci
            .ty
            .is_some_and(|t| matches!(d.types.get(t), Type::Bits { view: None, .. }));
        ok[c.index()] = plain_kind
            && bits
            && matches!(var.kind, VarKind::Variable { .. } | VarKind::Net { .. })
            && !var.attrs.public
            && !var.attrs.public_rd
            && !var.attrs.forceable
            && !var.attrs.proc_tri
            && ok_init;
    }
    // a top port (or anything sharing its cell) is driven by the host
    for (vi, var) in d.defs[def].vars.iter_enumerated() {
        if matches!(var.kind, VarKind::Port { .. }) {
            ok[g.var_cell(inst, vi).index()] = false;
        }
    }
    // units
    let mut units: Vec<UnitInfo> = Vec::new();
    let mut full: HashMap<usize, bool> = HashMap::new();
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
            if w.lo == 0 && w.hi == g.cells[w.slot].bits && w.exact {
                full.insert(c, true);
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
            plain,
        });
    }
    // nets need a driver that stores all of them
    for (c, ci) in g.cells.iter_enumerated() {
        if matches!(ci.var_kind, Some(VarKind::Net { .. }))
            && !full.get(&c.index()).unwrap_or(&false)
        {
            ok[c.index()] = false;
        }
    }
    // greatest fixed point
    loop {
        let mut changed = false;
        for ui in &units {
            for &c in &ui.writes {
                if ok[c] && !(ui.plain && stores_zfree(d, g, ui, c, &ok)) {
                    ok[c] = false;
                    changed = true;
                }
            }
        }
        for (c, ui, r) in &inits {
            if ok[*c] && !value_zfree(d, g, ui, *r, &ok, &mut vec![None; ui.body.values.len()], 0) {
                ok[*c] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // unsafe variant for the reducer that must fail: every cell is declared Z-free
    out.ok = if std::env::var_os("CARC_ZFREE_UNSAFE").is_some() {
        vec![true; n]
    } else {
        ok
    };
    if std::env::var_os("CARC_FWD_LOG").is_some() {
        eprintln!("zfree: {} of {} cells proven Z-free", out.count(), n);
    }
    out
}

/// Is every store of the unit to cell `c` of a Z-free value?
fn stores_zfree(
    d: &Design,
    g: &carc_analyze::global::GlobalView,
    ui: &UnitInfo,
    c: usize,
    ok: &[bool],
) -> bool {
    let body = ui.body;
    let mut memo: Vec<Option<bool>> = vec![None; body.values.len()];
    for (_, vd) in body.values.iter_enumerated() {
        let Op::Write { place, value, .. } = &vd.op else {
            continue;
        };
        match root_var(place) {
            Some(v) => {
                if g.var_cell(ui.inst, v).index() != c {
                    continue;
                }
                if !value_zfree(d, g, ui, *value, ok, &mut memo, 0) {
                    return false;
                }
            }
            None => {
                // a store to a local is harmless; any other place may name the cell
                if !matches!(place.root(), Some(Place::Local(_))) {
                    return false;
                }
            }
        }
    }
    true
}

fn value_zfree(
    d: &Design,
    g: &carc_analyze::global::GlobalView,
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
    let rec =
        |x: ValueId, memo: &mut Vec<Option<bool>>| value_zfree(d, g, ui, x, ok, memo, depth + 1);
    let r = match &body.values[v].op {
        Op::Const(c) => const_zfree(c),
        Op::Read(p) => match p.root() {
            Some(Place::Var(x)) => match &d.defs[ui.def].vars[*x].kind {
                VarKind::Param { value } => const_zfree(value),
                _ => ok[g.var_cell(ui.inst, *x).index()],
            },
            _ => false,
        },
        Op::Un(..) | Op::Inside(..) => true,
        Op::Bin(op, l, _) => match op {
            BinOp::Shl | BinOp::Shr | BinOp::AShr => rec(*l, memo),
            _ => true,
        },
        Op::Concat(vs) => vs.iter().all(|x| rec(*x, memo)),
        Op::Replicate(x, _)
        | Op::ZExt(x)
        | Op::SExt(x)
        | Op::Trunc(x)
        | Op::Cast(x)
        | Op::Extract { value: x, .. } => rec(*x, memo),
        Op::Mux(_, x, y) => rec(*x, memo) && rec(*y, memo),
        _ => false,
    };
    memo[v.index()] = Some(r);
    r
}
