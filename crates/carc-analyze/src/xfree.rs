// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Can a design hold an X or Z bit? ([`analyze`])
//!
//! A `--four-state` run pays for the unknown plane of every value. When no bit of the design can
//! ever be X or Z, the planes are provably zero and the design can be elaborated, scheduled and
//! generated as a two-state one, which is what the driver does with a positive answer. The
//! answer must be sound (a wrong `Ok` changes results silently), so the analysis only accepts a
//! small, easily checked subset and names the first construct that leaves it.
//!
//! **Where an unknown bit can come from.** The operations listed in [`check_op`] give a known
//! result from known operands (a division needs a constant non-zero divisor, a bit select a
//! constant in-range position; `**`, `inside`, reals, strings, calls, DPI and everything else are
//! refused). Literals with an X/Z bit, nets (Z), ports, arrays and every non-bit variable type
//! are refused. That leaves one source: **the initial value** of a four-state variable that has no
//! declaration initialiser (LRM 6.8). It is discharged for a variable `v` that is read when
//!
//! * (R_A) in every process that reads it, every read is dominated by a blocking whole-variable
//!   write in the same process body (forward definite-assignment over the CFG; a non-blocking
//!   write does not count), or
//! * (R_B) the design has exactly one process that can run at time 0 before it waits (an
//!   `initial`, `P`) and a blocking whole write of `v` is in `P`'s straight-line prefix, up to the
//!   first terminator that is not a jump. Every other process starts by waiting for an event or a
//!   delay, and nothing else runs until `P` first suspends, so none reads `v` before that write.
//!
//! **Event terms.** A four-state variable starts as X, so `X -> 0` is a `negedge` and a change of
//! `@(v)`, while a two-state variable that starts at 0 sees nothing. A variable under a `negedge`
//! or change term must therefore have a declaration initialiser. `posedge` agrees in both
//! (`X -> 1` and `0 -> 1` are edges, `X -> 0` and `0 -> 0` are not).
//!
//! Departure from `V3Fourstate` (#7193): that pass splits every value and keeps the planes; this
//! one proves the planes zero and removes them (`wsnyder`: "optimize run-time type of variables
//! that are provably constant in only one of the A/Bs"), for the whole design only.

use carc_ir::{
    BinOp, Block, BlockId, Body, Const, Definition, Design, Edge, Idx, Op, Place, ProcKind,
    Sensitivity, SysFn, Terminator, Type, VarKind, WriteKind,
};
use std::collections::{BTreeMap, BTreeSet};

/// A storage slot whose first value may be X: a variable (`0..`) or a body local.
type Slot = (bool, usize);

/// `Ok` when no bit of `d` can ever be X or Z; `Err` names the first reason it cannot be proved.
///
/// # Errors
/// The description of the first construct outside the accepted subset (see the module doc).
pub fn analyze(d: &Design) -> Result<(), String> {
    if d.insts.len() != 1 || d.tops.len() != 1 {
        return Err("more than one instance".into());
    }
    if !d.classes.is_empty() || !d.imports.is_empty() || !d.exports.is_empty() {
        return Err("classes or DPI".into());
    }
    if !d.inline_c.is_empty() || d.packages.iter().any(|p| !p.vars.is_empty()) {
        return Err("inline code or package variables".into());
    }
    let inst = &d.insts[d.tops[0]];
    if !inst.ports.is_empty() {
        return Err("port connections".into());
    }
    let def = &d.defs[inst.def];
    if !def.funcs.is_empty() || !def.drives.is_empty() || !def.modports.is_empty() {
        return Err("functions, tasks, strengths or modports".into());
    }
    // Variables: bit vectors without attributes that let the outside write or force them.
    let mut tracked: BTreeSet<usize> = BTreeSet::new();
    for (vid, v) in def.vars.iter_enumerated() {
        let a = &v.attrs;
        if a.public || a.public_rd || a.proc_tri || a.forceable || a.split_var {
            return Err(format!("attributes on `{}`", v.name.as_str()));
        }
        match &v.kind {
            VarKind::Variable { .. } => {}
            VarKind::Param { value } => {
                known_const(value)?;
                continue;
            }
            VarKind::Port { .. } => return Err(format!("port `{}`", v.name.as_str())),
            VarKind::Net { .. } => return Err(format!("net `{}`", v.name.as_str())),
        }
        let four = match d.types.bits_info(v.ty) {
            Some(i) => i.four_state,
            None => match d.types.get(v.ty) {
                Type::Real(_) => false,
                _ => {
                    return Err(format!(
                        "variable `{}` is not a bit vector",
                        v.name.as_str()
                    ));
                }
            },
        };
        if v.init.is_none() && four {
            tracked.insert(vid.index());
        }
    }
    // Operations of every body.
    for b in def.bodies.iter() {
        for blk in b.blocks.iter() {
            for &v in &blk.ops {
                check_op(d, b, &b.values[v].op)?;
            }
            check_term(def, &blk.term, &tracked)?;
        }
    }
    // Initialisers read nothing but constants.
    for (_, v) in def.vars.iter_enumerated() {
        if let Some(bid) = v.init {
            let b = &def.bodies[bid];
            for blk in b.blocks.iter() {
                for &x in &blk.ops {
                    if let Op::Read(p) = &b.values[x].op
                        && !matches!(p, Place::Var(pv)
                            if matches!(def.vars[*pv].kind, VarKind::Param { .. }))
                    {
                        return Err("initialiser that reads a variable".into());
                    }
                }
            }
        }
    }
    // Processes.
    let mut runnable_at_0: Vec<usize> = Vec::new();
    // Slots read before every write, per process.
    let mut exposed: Vec<(usize, BTreeSet<Slot>)> = Vec::new();
    for (pid, p) in def.procs.iter_enumerated() {
        match (&p.kind, &p.sens) {
            (ProcKind::Initial, Sensitivity::None) => {}
            (ProcKind::Always | ProcKind::AlwaysFF, Sensitivity::None) => {}
            (ProcKind::Always | ProcKind::AlwaysFF, Sensitivity::Explicit(ev)) => {
                check_event(def, ev, &tracked)?;
            }
            (k, _) => return Err(format!("process of kind {k:?} with this sensitivity")),
        }
        let body = &def.bodies[p.body];
        let starts_waiting = !matches!(p.sens, Sensitivity::None) || starts_suspended(body);
        if !starts_waiting {
            runnable_at_0.push(pid.index());
        }
        exposed.push((pid.index(), exposed_reads(d, body, &tracked)));
    }
    // Discharge the initial X of every tracked variable that is read.
    let prefix_defined: Option<BTreeSet<usize>> = match runnable_at_0.as_slice() {
        [one] if def.procs[carc_ir::id::<carc_ir::ProcId>(*one)].kind == ProcKind::Initial => {
            let p = &def.procs[carc_ir::id::<carc_ir::ProcId>(*one)];
            Some(prefix_writes(&def.bodies[p.body]))
        }
        _ => None,
    };
    for (pi, slots) in &exposed {
        for &(is_local, idx) in slots {
            if is_local {
                return Err("a local read before it is written".into());
            }
            let in_p = runnable_at_0.len() == 1 && runnable_at_0[0] == *pi;
            let ok = !in_p && prefix_defined.as_ref().is_some_and(|s| s.contains(&idx));
            if !ok {
                return Err(format!(
                    "`{}` can be read while it is still X (process {pi}; runnable at time 0: {runnable_at_0:?})",
                    def.vars[carc_ir::id::<carc_ir::VarId>(idx)].name.as_str()
                ));
            }
        }
    }
    Ok(())
}

fn known_const(c: &Const) -> Result<(), String> {
    match c {
        Const::Bits(b) if b.unknown.iter().any(|u| *u != 0) => {
            Err("a literal with an X or Z bit".into())
        }
        Const::Bits(_) | Const::Real(_) | Const::Str(_) => Ok(()),
        _ => Err("an aggregate or null constant".into()),
    }
}

/// The value of a small constant expression (constants joined by `+ - *` and width conversions),
/// as a mathematical integer; `None` for anything else.
fn const_int(d: &Design, b: &Body, v: carc_ir::ValueId, depth: u32) -> Option<i128> {
    if depth > 8 {
        return None;
    }
    let ty = b.values[v].ty;
    let wrap = |x: i128| -> i128 {
        match d.types.bits_info(ty) {
            Some(i) if i.width < 100 => {
                let m = (1i128 << i.width) - 1;
                let u = x & m;
                if i.signed && (u >> (i.width - 1)) & 1 == 1 {
                    u - (1i128 << i.width)
                } else {
                    u
                }
            }
            _ => x,
        }
    };
    match &b.values[v].op {
        Op::Const(Const::Bits(c)) if c.width <= 64 && c.unknown.iter().all(|u| *u == 0) => {
            let u = i128::from(c.value.first().copied().unwrap_or(0));
            Some(
                if c.signed && c.width > 0 && (u >> (c.width - 1)) & 1 == 1 {
                    u - (1i128 << c.width)
                } else {
                    u
                },
            )
        }
        Op::ZExt(x) | Op::SExt(x) | Op::Cast(x) => const_int(d, b, *x, depth + 1).map(wrap),
        Op::Trunc(x) => const_int(d, b, *x, depth + 1).map(wrap),
        Op::Bin(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), x, y) => {
            let (x, y) = (
                const_int(d, b, *x, depth + 1)?,
                const_int(d, b, *y, depth + 1)?,
            );
            Some(wrap(match op {
                BinOp::Add => x + y,
                BinOp::Sub => x - y,
                _ => x * y,
            }))
        }
        _ => None,
    }
}

fn bit_width(d: &Design, b: &Body, v: carc_ir::ValueId) -> Option<u32> {
    d.types.bits_info(b.values[v].ty).map(|i| i.width)
}

/// The operations that give a known result from known operands.
fn check_op(d: &Design, b: &Body, op: &Op) -> Result<(), String> {
    match op {
        Op::Const(c) => known_const(c),
        Op::Read(p) | Op::Write { place: p, .. } => {
            if let Op::Write { kind, .. } = op
                && !matches!(kind, WriteKind::Blocking | WriteKind::NonBlocking { .. })
            {
                return Err("force, release or procedural assign".into());
            }
            match p {
                Place::Var(_) | Place::Local(_) => Ok(()),
                _ => Err("an element, part or hierarchical select as a place".into()),
            }
        }
        Op::Un(..)
        | Op::Concat(_)
        | Op::Replicate(..)
        | Op::ZExt(_)
        | Op::SExt(_)
        | Op::Trunc(_)
        | Op::Cast(_)
        | Op::Mux(..) => Ok(()),
        Op::Bin(bop, _, y) => match bop {
            BinOp::Pow => Err("`**`".into()),
            BinOp::Div | BinOp::Mod => match const_int(d, b, *y, 0) {
                Some(c) if c != 0 => Ok(()),
                _ => Err("a division by something that may be zero".into()),
            },
            _ => Ok(()),
        },
        Op::Extract { value, lsb, width } => {
            let (Some(pos), Some(w)) = (const_int(d, b, *lsb, 0), bit_width(d, b, *value)) else {
                return Err("a bit select with a variable position".into());
            };
            if pos < 0 || pos + i128::from(*width) > i128::from(w) {
                return Err("a constant bit select out of range".into());
            }
            Ok(())
        }
        Op::SysCall(SysFn::Display { .. }, args) => {
            if args.iter().all(|a| matches!(a, carc_ir::Arg::Val(_))) {
                Ok(())
            } else {
                Err("an output argument".into())
            }
        }
        Op::SysCall(SysFn::Time | SysFn::STime | SysFn::Finish { .. }, _) => Ok(()),
        other => Err(format!("operation {:?}", op_name(other))),
    }
}

fn op_name(op: &Op) -> String {
    let s = format!("{op:?}");
    s.split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("?")
        .to_string()
}

fn check_event(
    def: &Definition,
    ev: &carc_ir::EventExpr,
    tracked: &BTreeSet<usize>,
) -> Result<(), String> {
    for t in &ev.terms {
        if t.iff.is_some() {
            return Err("an iff guard".into());
        }
        let Place::Var(v) = &t.place else {
            return Err("an event on something other than a variable".into());
        };
        match t.edge {
            Edge::Pos => {}
            Edge::Neg | Edge::Change => {
                if tracked.contains(&v.index()) {
                    return Err(format!(
                        "negedge or change of `{}`, which starts X",
                        def.vars[*v].name.as_str()
                    ));
                }
            }
            Edge::Event => return Err("a named event".into()),
        }
    }
    Ok(())
}

fn check_term(def: &Definition, t: &Terminator, tracked: &BTreeSet<usize>) -> Result<(), String> {
    match t {
        Terminator::Jump(_)
        | Terminator::Branch { .. }
        | Terminator::Switch { .. }
        | Terminator::Return(_)
        | Terminator::Finish(_)
        | Terminator::Unreachable => Ok(()),
        Terminator::Delay { .. } => Ok(()),
        Terminator::Wait { event, .. } => check_event(def, event, tracked),
        _ => Err("fork, wait on a condition, assertion or scope".into()),
    }
}

/// Does the body wait before it reads or writes anything (`#5 ...`, `@(...) ...`)?
fn starts_suspended(b: &Body) -> bool {
    let e = &b.blocks[b.entry];
    e.ops.iter().all(|v| {
        matches!(
            b.values[*v].op,
            Op::Const(_) | Op::ZExt(_) | Op::SExt(_) | Op::Trunc(_) | Op::Cast(_)
        )
    }) && matches!(e.term, Terminator::Delay { .. } | Terminator::Wait { .. })
}

/// Variables blocking-written whole in the straight-line prefix: the entry block and the blocks
/// it reaches by `Jump` alone.
fn prefix_writes(b: &Body) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    let mut cur = b.entry;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(cur.index()) {
            break;
        }
        let blk: &Block = &b.blocks[cur];
        for &v in &blk.ops {
            if let Op::Write {
                place: Place::Var(x),
                kind: WriteKind::Blocking,
                ..
            } = &b.values[v].op
            {
                out.insert(x.index());
            }
        }
        match blk.term {
            Terminator::Jump(n) => cur = n,
            _ => break,
        }
    }
    out
}

/// Tracked slots that some read of `b` can reach without a blocking whole write before it.
fn exposed_reads(d: &Design, b: &Body, tracked: &BTreeSet<usize>) -> BTreeSet<Slot> {
    let local_four: BTreeSet<usize> = b
        .locals
        .iter_enumerated()
        .filter(|(_, l)| d.types.bits_info(l.ty).is_some_and(|i| i.four_state))
        .map(|(i, _)| i.index())
        .collect();
    let slot = |p: &Place| -> Option<Slot> {
        match p {
            Place::Var(v) if tracked.contains(&v.index()) => Some((false, v.index())),
            Place::Local(l) if local_four.contains(&l.index()) => Some((true, l.index())),
            _ => None,
        }
    };
    // Definitely-assigned sets at block entry; `None` is "not reached yet" (all slots).
    let mut inn: BTreeMap<usize, BTreeSet<Slot>> = BTreeMap::new();
    inn.insert(b.entry.index(), BTreeSet::new());
    let mut work: Vec<BlockId> = vec![b.entry];
    let mut exposed: BTreeSet<Slot> = BTreeSet::new();
    while let Some(bi) = work.pop() {
        let mut cur = inn[&bi.index()].clone();
        let mut exp_here: BTreeSet<Slot> = BTreeSet::new();
        for &v in &b.blocks[bi].ops {
            match &b.values[v].op {
                Op::Read(p) => {
                    if let Some(s) = slot(p)
                        && !cur.contains(&s)
                    {
                        exp_here.insert(s);
                    }
                }
                Op::Write {
                    place,
                    kind: WriteKind::Blocking,
                    ..
                } => {
                    if let Some(s) = slot(place) {
                        cur.insert(s);
                    }
                }
                _ => {}
            }
        }
        exposed.extend(exp_here);
        for s in b.blocks[bi].term.successors() {
            let changed = match inn.get_mut(&s.index()) {
                None => {
                    inn.insert(s.index(), cur.clone());
                    true
                }
                Some(old) => {
                    let n: BTreeSet<Slot> = old.intersection(&cur).copied().collect();
                    let c = n.len() != old.len();
                    *old = n;
                    c
                }
            };
            if changed {
                work.push(s);
            }
        }
    }
    exposed
}
