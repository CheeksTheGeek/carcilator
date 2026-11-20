// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchical emission on the event kernel: any number of instances, each with its own
//! processes, functions, variables and port connections, and no static schedule.
//!
//! This is the native counterpart of `carc-interp`'s `start` (`drive.rs`), step for step:
//!
//! - `init_vars` (`sched.rs`): variable initialisers, instance by instance in `insts` order;
//! - `spawn_all` (`sched.rs`): three passes over the instances in order. A pass spawns each
//!   instance's processes of that class and then its `PortBinding::Connect` bodies (combinational
//!   threads of the *parent* instance). The class is 0 for a continuous assignment that reads
//!   nothing, 1 for one that calls nothing, 2 for the rest (every non-continuous process).
//!   `settle()` runs after pass 1 so an `initial` block at time 0 reads settled nets;
//! - a drain of the comb, active and inactive regions (no NBA). An `always @(...)` block arms at
//!   spawn, before any `initial` block runs, so only a real change fires it at time 0
//!   (LRM 9.4.2, `divergences.md` "Value-change event controls at time 0").
//!
//! Storage follows the interpreter's cells: one World field per (instance, variable), a port that
//! aliases parent storage shares the target's field and kernel cell (`build_cells`, eagerly in
//! instance order, so an alias of an alias resolves like the interpreter's). `Net` variables and
//! bit-typed ports are nets: a store from a continuous assignment or a port connection (a
//! *driver*, `w.drv != 0`) is kept per driver and the net is re-resolved
//! (`carcilator_rt::native::net::resolve_net`, the strength-aware `sched.rs`
//! `resolve_net`); any other store sets the value.
//!
//! Verilator read: `V3Inst.cpp` (a port connection is an assignment between the pin and the
//! parent's expression; Verilator inlines it, here it stays a combinational thread as in the
//! interpreter), `V3Scope.cpp` (one scope per instance: functions and statics are per
//! instance), `V3EmitCModel.cpp` (the top model class, `model.rs`). Departures: Verilator flattens
//! the hierarchy and orders by its trigger graph; this emitter keeps the interpreter's regions
//! (a comb region drained before the active one), which is the oracle's order.
//! Not supported (reported as `Unsupported`): user resolution functions, program
//! blocks. Preponed/Postponed processes are kernel lists run at the start/end of each time
//! step; Observed/Reactive ones are ordinary threads flagged with their region.

use crate::body::{Cx, Em, Hier, Mode, Own, funref, key_tag};
use crate::design::{Emitted, HEADER, Layout};
use crate::ty::{Res, Rt, bits_expr, rt, storage, unsup};
use carc_ir::{
    Body, Const, DefKind, Design, FuncKind, Idx, InstId, Op, Place, PortBinding, PortDir, ProcKind,
    Resolution, Sensitivity, VarKind,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

/// Driver id of the model's external input driver (`drive.rs` `set_input`).
pub(crate) const EXT_DRIVER: usize = 1 << 40;
/// Marks the driver id of a procedural process: its stores drive only variables with
/// `VarAttrs::proc_tri`.
pub(crate) const PROC_DRIVER: usize = 1 << 41;

/// What a body becomes (mirrors `carc-interp`'s `ProcKindX` plus the first-pass classes).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spawn {
    Initial,
    Final,
    Comb,
    AlwaysSens,
    AlwaysFree,
    /// A Preponed process: run synchronously at the start of every time step.
    Preponed,
    /// A Postponed process: run synchronously at the end of every time step.
    Postponed,
}

fn spawn_kind(p: &carc_ir::Process) -> Spawn {
    match (&p.kind, &p.sens) {
        (ProcKind::Preponed, _) => Spawn::Preponed,
        (ProcKind::Postponed, _) => Spawn::Postponed,
        (ProcKind::Initial, _) => Spawn::Initial,
        (ProcKind::Final, _) => Spawn::Final,
        (ProcKind::ContAssign, _) => Spawn::Comb,
        (_, Sensitivity::Explicit(_)) => Spawn::AlwaysSens,
        (ProcKind::Always | ProcKind::AlwaysFF, Sensitivity::None) => Spawn::AlwaysFree,
        _ => Spawn::Comb,
    }
}

/// `sched.rs` `reads_nothing`.
fn reads_nothing(b: &Body) -> bool {
    b.values.iter().all(|vd| {
        !matches!(
            vd.op,
            Op::Read(_) | Op::Triggered(_) | Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. }
        )
    })
}

/// `sched.rs` `calls_nothing`.
fn calls_nothing(b: &Body) -> bool {
    b.values.iter().all(|vd| {
        !matches!(
            vd.op,
            Op::Triggered(_) | Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. }
        )
    })
}

/// `sched.rs` `fires_at_time0`: Verilator runs the process once at time 0 when it is
/// combinational (`carc_ir::runs_at_time0`); any other `always @(x)` waits for a change.
pub(crate) fn fires_at_time0(
    def: &carc_ir::Definition,
    body: &Body,
    ev: &carc_ir::EventExpr,
) -> bool {
    carc_ir::runs_at_time0(def, body, ev, |callee| match callee {
        carc_ir::Callee::Func(f) => def.funcs[*f].kind == FuncKind::Task,
        _ => true,
    })
}

/// Kernel cell ids of the `term_*` constructors in generated terms code.
pub(crate) fn term_cells(code: &str) -> Vec<u32> {
    let mut v = Vec::new();
    for pat in [
        "term_cell(",
        "term_q(",
        "term_nu(",
        "term_val(",
        "term_event(",
        "term_bits(",
        "term_member(",
        "term_loc(",
        "term_nelem(",
        "term_narr(",
    ] {
        for part in code.split(pat).skip(1) {
            let n: String = part.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(c) = n.parse() {
                v.push(c);
            }
        }
    }
    v
}

/// What a body reads of one natively held unpacked array.
struct NatRead {
    var: usize,
    ew: u32,
    /// A two-plane array: the logical element width (the elements are packed fields, told to the
    /// waiters as four-state `BitVec`s).
    qw: Option<u32>,
    pos: BTreeSet<usize>,
    whole: bool,
}

/// Cells a body (and the functions it calls) reads and writes, as kernel cell ids.
struct Rw {
    /// Cell id -> (expression of the value, is a bit vector).
    reads: BTreeMap<u32, (String, bool)>,
    /// Cell id of an unpacked array -> (expression of the value, the positions of the elements
    /// the body reads at constant indices). A cell that is also in `reads` (read whole) is not
    /// watched per element.
    elems: BTreeMap<u32, (String, BTreeSet<usize>)>,
    writes: BTreeSet<u32>,
    /// Cell id of a bit vector -> (expression of the value, the constant `(lsb, width)` selects the
    /// body reads). Used only by a continuous assignment with no calls (`sel_ok`): it is
    /// sensitive to the selected bits, so a change elsewhere in a wide bus wakes nothing (LRM
    /// 10.3.2: the right-hand side is re-evaluated when an operand changes; a part of a vector that
    /// did not change changes no result). A cell that is also in `reads` is watched whole.
    sels: BTreeMap<u32, (String, BTreeSet<(i64, u32)>)>,
    /// Collect `sels` (`CARC_NO_SELTERMS=1` = off).
    sel_ok: bool,
    /// The body's [`Body::const_extract_reads`] (filled when `sel_ok`).
    ext: std::collections::BTreeMap<carc_ir::VarId, BTreeSet<(u64, u32)>>,
    /// Natively held unpacked arrays the body reads (`stat.rs` `arr_sync`): cell id -> (variable,
    /// element width, the positions read at constant indices, the array is read some other way
    /// and is watched whole).
    narr: BTreeMap<u32, NatRead>,
    /// Functions already visited: (owner kind, owner index, instance, function).
    seen: BTreeSet<(u8, usize, usize, usize)>,
    /// Only `writes` is used (the self-trigger check of an explicitly sensitive block): a read
    /// of a native array nothing waits on is not an error then, no subscription is made.
    writes_only: bool,
    /// The body reads a class field (or an event of an object): the thread also watches the heap
    /// cell, so any store into the heap re-evaluates it (`carc-interp` `collect_rw_ex`).
    heap: bool,
}

impl Rw {
    fn new() -> Self {
        Rw {
            reads: BTreeMap::new(),
            elems: BTreeMap::new(),
            writes: BTreeSet::new(),
            sels: BTreeMap::new(),
            sel_ok: false,
            ext: BTreeMap::new(),
            narr: BTreeMap::new(),
            seen: BTreeSet::new(),
            writes_only: false,
            heap: false,
        }
    }
}

fn place_cell(cx: &Cx, inst: usize, own: Own, pl: &Place) -> Option<(u32, String, bool)> {
    let pkg_cell = |pk: usize, v: usize| {
        let h = cx.hier.as_ref()?;
        let bits =
            cx.d.types
                .bits_info(cx.d.packages[carc_ir::PkgId::new(pk)].vars[carc_ir::VarId::new(v)].ty)
                .is_some();
        Some(((h.pkgbase[pk] + v) as u32, format!("w.pk{pk}v{v}"), bits))
    };
    let (i, v) = match pl.root()? {
        Place::Var(v) => match own {
            Own::Pkg(pk) => return pkg_cell(pk, v.index()),
            _ => (inst, v.index()),
        },
        Place::Pkg(pk, v) => return pkg_cell(pk.index(), v.index()),
        Place::Hier(path, v) => (cx.walk(inst, path)?, v.index()),
        _ => return None,
    };
    let loc = cx.var_loc(i, v);
    if i == cx.cur
        && let Some(w) = cx.native.get(&v)
    {
        // held by the static partition
        let place = format!("w.sd.v{v}");
        let e = match crate::fast::quad_w(
            cx.d,
            cx.d.insts[carc_ir::InstId::new(cx.cur)].def,
            carc_ir::VarId::new(v),
        ) {
            Some(qw) => crate::fast::qf_bv(qw, &place),
            None => crate::fast::bv_of(*w, &place),
        };
        return Some((loc.cell, e, loc.bits));
    }
    Some((loc.cell, format!("w.{}", loc.field), loc.bits))
}

/// The variable of the current instance's native unpacked array `pl` reads, if it does.
fn native_arr_root(cx: &Cx, inst: usize, own: Own, pl: &Place) -> Option<usize> {
    if cx.native_arr.is_empty() || inst != cx.cur {
        return None;
    }
    let v = match pl.root()? {
        Place::Var(v) if !matches!(own, Own::Pkg(_)) => v.index(),
        Place::Hier(path, v) if cx.walk(inst, path) == Some(cx.cur) => v.index(),
        _ => return None,
    };
    cx.native_arr.contains(&v).then_some(v)
}

/// Width in bits of variable `v` of instance `inst` (through the flattening alias), for the
/// range check of a constant select.
fn const_sel_total(cx: &Cx, inst: usize, v: usize) -> Option<i64> {
    let (ti, tv) = match &cx.hier {
        Some(h) => h.alias.get(&(inst, v)).copied().unwrap_or((inst, v)),
        None => (inst, v),
    };
    let ty = cx.d.defs[cx.d.insts[InstId::new(ti)].def].vars[carc_ir::VarId::new(tv)].ty;
    Some(i64::from(cx.d.types.bits_info(ty)?.width))
}

/// `arr[k]` with a constant `k` of a non-bit unpacked-array variable of the definition: the cell,
/// the expression of the whole array and the position of the element (`ops::upos`).
fn elem_read(
    cx: &Cx,
    inst: usize,
    own: Own,
    body: &Body,
    pl: &Place,
) -> Option<(u32, String, usize)> {
    let Place::Index(b, iv) = pl else {
        return None;
    };
    let Place::Var(v) = &**b else {
        return None;
    };
    if !matches!(own, Own::Def) {
        return None;
    }
    let (c, f, bits) = place_cell(cx, inst, own, b)?;
    if bits {
        return None;
    }
    let k = i64::try_from(body.const_value(*iv)?).ok()?;
    let (ti, tv) = match &cx.hier {
        Some(h) => h
            .alias
            .get(&(inst, v.index()))
            .copied()
            .unwrap_or((inst, v.index())),
        None => (inst, v.index()),
    };
    let def = &cx.d.defs[cx.d.insts[InstId::new(ti)].def];
    let ty = def.vars[carc_ir::VarId::new(tv)].ty;
    let carc_ir::Type::Unpacked { range, .. } = cx.d.types.get(ty) else {
        return None;
    };
    let (l, r) = (i64::from(range.left), i64::from(range.right));
    let d = (k - l) * if l >= r { -1 } else { 1 };
    ((0..=(l - r).abs()).contains(&d)).then_some((c, f, d as usize))
}

/// A read of the waited-on native array `v` (variable of the current instance): the kernel cell,
/// the element width and the position of the element when the place is `v[constant]` of a
/// one-dimensional array (`None`: watched whole). `None` when the array has no `arr_sync`.
fn nat_wait(cx: &Cx, body: &Body, pl: &Place, v: usize) -> Option<(u32, u32, Option<usize>)> {
    if !crate::fast::arr_synced(cx.d.insts[InstId::new(cx.cur)].def.index(), v) {
        return None;
    }
    let def = &cx.d.defs[cx.d.insts[InstId::new(cx.cur)].def];
    let ty = def.vars[carc_ir::VarId::new(v)].ty;
    let carc_ir::Type::Unpacked { elem, range } = cx.d.types.get(ty) else {
        return None;
    };
    // the element type under every unpacked dimension; constant positions only for one dimension
    let mut leaf = *elem;
    let mut one_dim = true;
    while let carc_ir::Type::Unpacked { elem, .. } = cx.d.types.get(leaf) {
        leaf = *elem;
        one_dim = false;
    }
    let ew = cx.d.types.bits_info(leaf)?.width;
    let cell = cx.var_loc(cx.cur, v).cell;
    let pos = match pl {
        Place::Index(b, iv) if one_dim && matches!(&**b, Place::Var(_)) => body
            .const_value(*iv)
            .and_then(|k| i64::try_from(k).ok())
            .and_then(|k| {
                let (l, r) = (i64::from(range.left), i64::from(range.right));
                let d = (k - l) * if l >= r { -1 } else { 1 };
                ((0..=(l - r).abs()).contains(&d)).then_some(d as usize)
            }),
        _ => None,
    };
    Some((cell, ew, pos))
}

/// Statements pushing the terms of `rw`: a change of every cell read whole, of every element
/// read at a constant index (LRM 10.3: `assign o = a[3]` is sensitive to `a[3]` only; a
/// generate loop of 256 such readers of one array no longer wakes all of them per store).
fn rw_terms(rw: &Rw) -> String {
    let mut terms = String::new();
    if rw.heap {
        terms.push_str("terms.push(carcilator_rt::native::kernel::term_heap(k.heap_cell()));\n");
    }
    for (c, (f, bits)) in &rw.reads {
        if *bits {
            let _ = writeln!(terms, "terms.push(term_cell({c}, KEdge::Change, &{f}));");
        } else {
            let _ = writeln!(
                terms,
                "terms.push(term_val({c}, dynv::ToVal::to_val(&{f})));"
            );
        }
    }
    for (c, (f, sel)) in &rw.sels {
        if rw.reads.contains_key(c) {
            continue;
        }
        for (l, w) in sel {
            let _ = writeln!(
                terms,
                "terms.push(term_bits({c}, KEdge::Change, &{f}, {l}, {w}));"
            );
        }
    }
    for (c, n) in &rw.narr {
        if n.whole {
            let _ = writeln!(terms, "terms.push(term_narr({c}));");
            continue;
        }
        for p in &n.pos {
            if let Some(qw) = n.qw {
                let _ = writeln!(
                    terms,
                    "terms.push(term_nelem_big({c}, KEdge::Change, {p}, {}));",
                    crate::fast::qf_bv(qw, &format!("w.sd.v{}[{p}]", n.var))
                );
                continue;
            }
            if n.ew > 128 {
                let _ = writeln!(
                    terms,
                    "terms.push(term_nelem_big({c}, KEdge::Change, {p}, bvw({}, &w.sd.v{}[{p}])));",
                    n.ew, n.var
                );
                continue;
            }
            let _ = writeln!(
                terms,
                "terms.push(term_nelem({c}, KEdge::Change, {p}, {}, w.sd.v{}[{p}] as u128));",
                n.ew, n.var
            );
        }
    }
    for (c, (f, pos)) in &rw.elems {
        if rw.reads.contains_key(c) {
            continue;
        }
        for p in pos {
            let _ = writeln!(
                terms,
                "{{ let st: Vec<Step> = vec![Step::Elem({p})]; let base = dynv::ToVal::to_val(&{f}); let now = dynv::get_steps(&base, &st).unwrap_or(Value::Void); terms.push(term_loc({c}, KEdge::Change, now, Getter::new(move |v| dynv::get_steps(v.unwrap_or(&Value::Void), &st).unwrap_or(Value::Void)))); }}"
            );
        }
    }
    terms
}

/// Cells `body` (owned by `own`, running in instance `inst`) and the functions it calls read and
/// write. As `carc-interp`'s `collect_rw`: package, static and method calls are followed; reads
/// through a class handle and calls whose target is chosen at run time (`Virtual`) are not
/// tracked.
fn collect_rw(cx: &Cx, inst: usize, own: Own, body: &Body, rw: &mut Rw) -> Res<()> {
    let d = cx.d;
    for vd in body.values.iter() {
        match &vd.op {
            Op::Read(pl) | Op::Triggered(pl) => {
                // A native unpacked array has no `World` field to subscribe to: event-driven code
                // that reads one takes it out of the native fields (replanned).
                if let Some(v) = native_arr_root(cx, inst, own, pl) {
                    // A waited-on array (`stat.rs` gives it `arr_sync<v>`) is watched per
                    // element or whole; any other native array leaves the native fields.
                    let Some((c, ew, pos)) = nat_wait(cx, body, pl, v) else {
                        if rw.writes_only {
                            continue;
                        }
                        let why = if crate::fast::arr_synced(
                            cx.d.insts[InstId::new(cx.cur)].def.index(),
                            v,
                        ) {
                            "synced, unsupported place"
                        } else {
                            "no arr_sync (not a waited-on array of the plan)"
                        };
                        return unsup(format!(
                            "event kernel subscription to a native unpacked array: {why} (NATARR:{v})"
                        ));
                    };
                    let qw = crate::fast::quad_arr(
                        cx.d,
                        cx.d.insts[InstId::new(cx.cur)].def,
                        carc_ir::VarId::new(v),
                    );
                    let e = rw.narr.entry(c).or_insert_with(|| NatRead {
                        var: v,
                        ew,
                        qw,
                        pos: BTreeSet::new(),
                        whole: false,
                    });
                    match pos {
                        Some(p) => {
                            e.pos.insert(p);
                        }
                        None => e.whole = true,
                    }
                    continue;
                }
                if let Op::Read(_) = &vd.op
                    && let Some((c, f, p)) = elem_read(cx, inst, own, body, pl)
                {
                    rw.elems
                        .entry(c)
                        .or_insert_with(|| (f, BTreeSet::new()))
                        .1
                        .insert(p);
                    continue;
                }
                if rw.sel_ok
                    && matches!(own, Own::Def)
                    && let Place::Var(v) = pl
                    && let Some(parts) = rw.ext.get(v)
                    && let Some((c, f, true)) = place_cell(cx, inst, own, pl)
                    && let Some(total) = const_sel_total(cx, inst, v.index())
                {
                    let ok: Vec<(i64, u32)> = parts
                        .iter()
                        .filter_map(|&(l, w)| {
                            let l = i64::try_from(l).ok()?;
                            (w > 0 && l + i64::from(w) <= total).then_some((l, w))
                        })
                        .collect();
                    if ok.len() == parts.len() {
                        rw.sels
                            .entry(c)
                            .or_insert_with(|| (f, BTreeSet::new()))
                            .1
                            .extend(ok);
                        continue;
                    }
                }
                if let Some((c, f, bits)) = place_cell(cx, inst, own, pl) {
                    rw.reads.insert(c, (f, bits));
                } else if matches!(pl.root(), Some(Place::ClassField(..))) {
                    rw.heap = true;
                }
            }
            Op::Write { place, .. } | Op::Trigger(place) | Op::NbTrigger(place) => {
                if let Some((c, _, _)) = place_cell(cx, inst, own, place) {
                    rw.writes.insert(c);
                }
            }
            Op::Call { callee, .. } => {
                let (t, o, f) = match callee {
                    carc_ir::Callee::Func(f) => (inst, own, f.index()),
                    carc_ir::Callee::Pkg(p, f) => (inst, Own::Pkg(p.index()), f.index()),
                    carc_ir::Callee::Hier(path, f) => match cx.walk(inst, path) {
                        Some(t) => (t, Own::Def, f.index()),
                        None => return unsup("unresolvable hierarchical call"),
                    },
                    carc_ir::Callee::Static(c, f) | carc_ir::Callee::Method(_, c, f) => {
                        (inst, Own::Class(c.index()), f.index())
                    }
                    carc_ir::Callee::Virtual(..) => continue,
                };
                let (kind, oid) = match o {
                    Own::Def => (0u8, 0),
                    Own::Pkg(p) => (1, p),
                    Own::Class(c) => (2, c),
                };
                if rw.seen.insert((kind, oid, t, f)) {
                    let fid = carc_ir::FuncId::new(f);
                    let (funcs, bodies) = match o {
                        Own::Def => {
                            let def = &d.defs[d.insts[InstId::new(t)].def];
                            (&def.funcs, &def.bodies)
                        }
                        Own::Pkg(p) => {
                            let pk = &d.packages[carc_ir::PkgId::new(p)];
                            (&pk.funcs, &pk.bodies)
                        }
                        Own::Class(c) => {
                            let cl = &d.classes[carc_ir::ClassId::new(c)];
                            (&cl.funcs, &cl.bodies)
                        }
                    };
                    let Some(func) = funcs.get(fid) else {
                        return unsup("call of a function that does not exist");
                    };
                    collect_rw(cx, t, o, &bodies[func.body], rw)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Statements building `terms` (a change on every cell `body` reads, as `subscribe_cells`).
pub(crate) fn read_terms(cx: &Cx, inst: usize, body: &Body) -> Res<String> {
    let mut rw = Rw::new();
    collect_rw(cx, inst, cx.own, body, &mut rw)?;
    let mut terms = String::from("let mut terms = Terms::new();\n");
    terms.push_str(&rw_terms(&rw));
    Ok(terms)
}

/// Does `body` suspend only on `#d` (or not at all)? A thread of such a body that waits on a
/// constant event control keeps one persistent waiter for its whole life: while it sits in the
/// delay it is queued (`Kernel::wake` ignores it), so an edge that arrives then only updates the
/// terms' remembered values, which is what a subscription made at completion would have read.
/// Any other suspension (`@(..)`, `wait`, `join`) re-subscribes the thread and so retires the
/// persistent waiter (`epoch`).
pub(crate) fn delay_only(body: &Body) -> bool {
    body.blocks
        .iter()
        .all(|b| !b.term.is_suspending() || matches!(b.term, carc_ir::Terminator::Delay { .. }))
}

/// One spawn statement with the interpreter's ordering key.
struct SpawnStmt {
    pass: u8,
    inst: usize,
    /// 0: the instance's processes, 1: its port connections.
    group: u8,
    seq: usize,
    code: String,
    /// An `initial` block (its place may be taken by another instance's, see `vl_initials`).
    initial: bool,
    /// An `initial` block that contains timing control (`Design::process_is_timed`).
    timed: bool,
}

/// Everything accumulated while emitting.
#[derive(Default)]
struct Out {
    funcs: String,
    frames: String,
    spawns: Vec<SpawnStmt>,
    frame_names: Vec<String>,
}

/// Emit one process-like body of instance `inst` (`n` is its function index, unique within the
/// instance): its thread function, frame and arming function; returns the spawn statement.
#[allow(clippy::too_many_arguments)]
fn emit_proc<'a>(
    cx: &mut Cx<'a>,
    out: &mut Out,
    inst: usize,
    n: usize,
    body: &'a Body,
    sk: Spawn,
    sens: &Sensitivity,
    exclude_writes: bool,
    driver: usize,
    region: ProcKind,
    split: Option<&crate::stat::SplitProc>,
) -> Res<String> {
    let tag = cx.tag();
    let d = cx.d;
    let ty = &d.types;
    // A static `always @(list)` that runs to completion and writes one of its own sensitivity
    // variables re-triggers itself (`sched.rs` `arm_explicit`: the re-arm compares against the
    // values the terms had when the activation began). `snap` is (the argument passed to the
    // arming function, the statement taking the snapshot).
    let mut snap = ("None".to_string(), String::new());
    if let (Spawn::AlwaysSens, Sensitivity::Explicit(ev)) = (sk, sens)
        && !body.may_suspend()
    {
        let mut rw = Rw::new();
        rw.writes_only = true;
        collect_rw(cx, inst, cx.own, body, &mut rw)?;
        let mut em = Em::new(cx, body, None);
        em.term_init = true;
        let code = em.terms_code_g(ev, true)?;
        let hits = term_cells(&code).iter().any(|c| rw.writes.contains(c));
        if hits {
            snap = (
                "snap".to_string(),
                format!("let snap = t{tag}{n}(w, k).ok();\n"),
            );
        }
    }
    // A term through a class handle that was still null when armed waits for a change of the
    // handle's variable and then arms again instead of running the body (`arm_explicit`).
    let (pro_p, pro_q) = match (sk, sens) {
        (Spawn::AlwaysSens, Sensitivity::Explicit(ev)) if Em::terms_use_handle(ev) => (
            format!("if k.take_rearm(tc.tid) {{ a{tag}{n}(w, k, tc.tid, None); return; }}\n"),
            format!(
                "if k.take_rearm(tc.tid) {{ a{tag}{n}(w, k, tc.tid, None); suspend().await; continue; }}\n"
            ),
        ),
        _ => (String::new(), String::new()),
    };
    let completion = match sk {
        Spawn::Initial => "k.end(tc.tid);\n".to_string(),
        Spawn::Final | Spawn::Preponed | Spawn::Postponed => String::new(),
        Spawn::AlwaysSens => format!(
            "if k.finishing() {{ k.end(tc.tid); }} else {{ a{tag}{n}(w, k, tc.tid, {}); }}\n",
            snap.0
        ),
        Spawn::AlwaysFree => {
            "if k.finishing() { k.end(tc.tid); } else { k.wake(tc.tid); }\n".to_string()
        }
        Spawn::Comb => {
            let mut rw = Rw::new();
            rw.sel_ok = region == ProcKind::ContAssign
                && calls_nothing(body)
                && std::env::var_os("CARC_NO_SELTERMS").is_none();
            if rw.sel_ok {
                rw.ext = body.const_extract_reads();
            }
            collect_rw(cx, inst, cx.own, body, &mut rw)?;
            if exclude_writes {
                // LRM 9.2.2.2.1 excludes an expression the block also writes, by longest static
                // prefix: a written element of an unpacked array does not exclude the other
                // elements the block reads, so an aggregate stays sensitive (a rerun that changes
                // nothing ends the loop).
                // A read of another part of a vector or packed array the block writes keeps the
                // variable (`v[1] = v[0]`, LRM 9.2.2.2.1: only an expression it also writes is left out).
                let keep: std::collections::BTreeSet<u32> = body
                    .comb_uncovered_reads()
                    .into_iter()
                    .filter_map(|v| place_cell(cx, inst, cx.own, &Place::Var(v)))
                    .map(|(c, _, _)| c)
                    .collect();
                for c in &rw.writes {
                    if !keep.contains(c) && rw.reads.get(c).is_some_and(|(_, bits)| *bits) {
                        rw.reads.remove(c);
                    }
                }
            } else {
                // as the interpreter: a variable the block assigns before anything reads it cannot
                // change what it computes (blocks sharing a module-level loop variable)
                for v in body.written_first_vars() {
                    if let Some((c, _, _)) = place_cell(cx, inst, cx.own, &Place::Var(v)) {
                        rw.reads.remove(&c);
                        rw.elems.remove(&c);
                        rw.sels.remove(&c);
                        rw.narr.remove(&c);
                    }
                }
            }
            if rw.reads.is_empty()
                && rw.elems.is_empty()
                && rw.sels.is_empty()
                && rw.narr.is_empty()
            {
                "k.end(tc.tid);\n".to_string()
            } else {
                let terms = rw_terms(&rw);
                format!(
                    "if !k.persisted(tc.tid) {{\nlet mut terms = Terms::new();\n{terms}k.subscribe_persistent(tc.tid, terms);\n}}\n"
                )
            }
        }
    };
    // A split unit's thread is the continuation of its static prefix: it hands the trigger back to
    // the static evaluation when the activation completes and is never armed.
    let completion = match split {
        Some(sp) => sp.completion.clone(),
        None => completion,
    };
    if matches!(sk, Spawn::Preponed | Spawn::Postponed) && body.may_suspend() {
        return unsup("a suspending preponed/postponed process");
    }
    let asy = cx.body_async(inst, Own::Def, body, false);
    if asy && sk == Spawn::Final {
        return unsup("fork or task call that suspends in a final block");
    }
    // `always #d c = ~c;`: a timed event of the kernel, no thread (`Kernel::new_tick`).
    if cx.flat_names
        && !asy
        && sk == Spawn::AlwaysFree
        && split.is_none()
        && std::env::var_os("CARC_NO_TICK").is_none()
    {
        let kids = crate::fast::ChildMap::new();
        let mk_cfg = |split: bool| crate::fast::ProcCfg {
            pid: n,
            tf: cx.tf,
            unit: cx.unit,
            scope: cx.scope.clone(),
            dirty: cx.dirty.clone(),
            completion: String::new(),
            split,
        };
        let fa = crate::fast::Fast::new(d, d.insts[InstId::new(inst)].def, &kids, body, "w.sd");
        let mut gen_ = fa.clock_gen(mk_cfg(false));
        if !matches!(gen_, Ok(Some(_))) && !crate::fast::no_quad() {
            // a four-state clock (`logic clk`): typed planes, still a tick (lane v8-xdyn)
            gen_ = crate::fast::Fast::new(d, d.insts[InstId::new(inst)].def, &kids, body, "w.sd")
                .with_quad(crate::fast::quad_cells(cx, inst))
                .clock_gen(mk_cfg(true));
        }
        if let Ok(Some(text)) = gen_ {
            let text = text
                .replace(&format!("tkp{n}"), &format!("tkp{tag}{n}"))
                .replace(&format!("tk{n}("), &format!("tk{tag}{n}("));
            out.funcs.push_str(&text);
            cx.functions += 2;
            return Ok(format!("    k.new_tick(tk{tag}{n}, tkp{tag}{n}());\n"));
        }
    }
    // A static `always @(list)` of plain variables that cannot retrigger itself keeps one
    // persistent waiter instead of re-arming after every run (the terms' remembered values follow
    // every change, as a subscription made after the run would see them); only for a typed
    // process, whose body no longer dwarfs the arming.
    let persist = !crate::fast::no_quad()
        && delay_only(body)
        && split.is_none()
        && matches!((sk, sens), (Spawn::AlwaysSens, Sensitivity::Explicit(ev))
        if snap.1.is_empty()
            && !Em::terms_use_handle(ev)
            && ev.terms.iter().all(|t| t.iff.is_none() && matches!(t.place, Place::Var(_))));
    let persist_completion = format!(
        "if k.finishing() {{ k.end(tc.tid); }} else if !k.persisted(tc.tid) {{ a{tag}{n}(w, k, tc.tid, None); }}\n"
    );
    // Beside a static plan the typed fast emitter takes the process when it can (it reaches the
    // natively held variables and arrays); the general emitter below is the fallback.
    let mut fast_done = false;
    if split.is_some() && (!cx.flat_names || asy || !snap.1.is_empty()) {
        return unsup("split unit whose thread the typed emitter cannot take");
    }
    if cx.flat_names
        && !asy
        && snap.1.is_empty()
        && matches!(
            sk,
            Spawn::Initial | Spawn::AlwaysSens | Spawn::AlwaysFree | Spawn::Comb
        )
    {
        let kids = crate::fast::ChildMap::new();
        let cfg = crate::fast::ProcCfg {
            pid: n,
            tf: cx.tf,
            unit: cx.unit,
            scope: cx.scope.clone(),
            dirty: cx.dirty.clone(),
            completion: if persist {
                persist_completion.clone()
            } else {
                completion.clone()
            },
            split: split.is_some(),
        };
        let fa = crate::fast::Fast::new(d, d.insts[InstId::new(inst)].def, &kids, body, "w.sd");
        let mut res = fa.proc_function(cfg.clone());
        if let Err(e) = &res
            && !crate::fast::no_quad()
        {
            if std::env::var_os("CARC_FAST_LOG").is_some() {
                eprintln!("FAST-FALLBACK p{n}: {e}");
            }
            // four-state values as two-plane registers (`fast/quad.rs`)
            let fq = crate::fast::Fast::new(d, d.insts[InstId::new(inst)].def, &kids, body, "w.sd")
                .with_quad(crate::fast::quad_cells(cx, inst));
            match fq.proc_function(cfg) {
                Ok(r) => res = Ok(r),
                Err(e) if std::env::var_os("CARC_FAST_LOG").is_some() => {
                    eprintln!("FAST-QUAD-FALLBACK p{n}: {e}");
                }
                Err(_) => {}
            }
        }
        // a split continuation over four-state values is taken by the two-plane emitter above (lane v9-split4)
        if split.is_some()
            && let Err(e) = &res
        {
            return unsup(format!("split continuation cannot be emitted: {e}"));
        }
        if let Ok((fs, text, _ops)) = res {
            out.frames.push_str(&fs);
            out.funcs.push_str(&text);
            out.frame_names.push(format!("{tag}{n}"));
            cx.functions += 1;
            fast_done = true;
        }
    }
    if split.is_some() && !fast_done {
        return unsup("split unit whose thread the typed emitter cannot take");
    }
    let frame = (body.may_suspend() && !asy).then_some(n);
    let general_persist = !fast_done
        && !asy
        && frame.is_none()
        && std::env::var_os("CARC_NO_PERSIST_GENERAL").is_none();
    if !fast_done {
        if asy {
            // An async machine (`asyn.rs`) driven by a wrapper future that repeats the body and runs
            // the completion code of the plain process after every pass.
            let id = format!("p{tag}{n}");
            let src = crate::asyn::machine_src(cx, body, &id, "()", Mode::Process, None)?;
            out.funcs.push_str(&src);
            let tail = if sk == Spawn::Initial {
                "return;"
            } else {
                "suspend().await;"
            };
            let _ = write!(
                out.funcs,
                "fn q{tag}{n}(tc: Tc) -> Fut {{\n    Box::pin(async move {{\n        let (w, k) = wk::<World>();\n        loop {{\n            w.drv = {driver};\n            {pro_q}            {}\n            m{id}(tc, V{id}::new(), Lc::new(L{id}::new()), {}, usize::MAX).await;\n            {completion}            {tail}\n        }}\n    }})\n}}\n\n",
                snap.1,
                body.entry.index()
            );
            cx.functions += 1;
        }
        let mut em = Em::new(cx, body, frame);
        let slots = em.slots()?;
        let mut f = format!(
            "fn p{tag}{n}(w: &mut World, k: &mut Kernel<World>, tc: Tc) {{\nw.drv = {driver};\n{pro_p}{}",
            snap.1
        );
        let start = if asy {
            String::new()
        } else if frame.is_some() {
            let mut fs = format!("pub struct F{tag}{n} {{\n    pub blk: usize,\n");
            let mut fi = format!(
                "impl F{tag}{n} {{\n    pub fn new() -> Self {{\n        F{tag}{n} {{\n            blk: {},\n",
                body.entry.index()
            );
            for (name, t, init) in &slots {
                let _ = writeln!(fs, "    pub {name}: {t},");
                let _ = writeln!(fi, "            {name}: {init},");
            }
            fs.push_str("}\n");
            fi.push_str("        }\n    }\n}\n");
            out.frames.push_str(&fs);
            out.frames.push_str(&fi);
            out.frame_names.push(format!("{tag}{n}"));
            format!("let mut blk: usize = w.f{tag}{n}.blk;")
        } else {
            format!("let mut blk: usize = {};", body.entry.index())
        };
        if !asy {
            em.emit_blocks(Mode::Process, &start)?;
            if frame.is_none() {
                // A value nothing in the body mentions (a wide read the selects went through in
                // place) needs no `BitVec` built and dropped on every run.
                let used = words(&em.out);
                for (name, t, init) in &slots {
                    if init == "BitVec::placeholder()" && !used.contains(name.as_str()) {
                        continue;
                    }
                    let _ = writeln!(f, "let mut {name}: {t} = {init};");
                }
            }
            f.push_str(&em.out);
            if frame.is_some() {
                let _ = writeln!(f, "w.f{tag}{n} = F{tag}{n}::new();");
            }
            // a body that runs to completion keeps the persistent waiter too (no `BitVec` state to
            // dwarf the arming, but a SmallVec of terms built and dropped per run): CARC_NO_PERSIST_GENERAL=1 = old
            if persist && general_persist {
                f.push_str(&persist_completion);
            } else {
                f.push_str(&completion);
            }
            f.push_str("}\n\n");
            out.funcs.push_str(&f);
            cx.functions += 1;
        }
    }
    let mut time0 = false;
    // Concurrent assertions of one clock share a batch: one waiter wakes them all (`batch_join`).
    let mut batch_key: Option<u64> = None;
    if split.is_none()
        && let (Spawn::AlwaysSens, Sensitivity::Explicit(ev)) = (sk, sens)
    {
        time0 = fires_at_time0(&d.defs[d.insts[InstId::new(inst)].def], body, ev)
            || crate::nbalatch::is_time0_latch(d.insts[InstId::new(inst)].def.index(), n);
        let mut em = Em::new(cx, body, None);
        em.term_init = true;
        let mut a = format!(
            "fn t{tag}{n}(w: &mut World, k: &mut Kernel<World>) -> Result<Terms, Terms> {{\nlet _ = &k;\n"
        );
        let slots = em.slots()?;
        // (a run-time index of a select, `@(posedge v[ix])`, is read when the thread arms)
        let need =
            (std::env::var_os("CARC_NO_ARM_READS").is_none()).then(|| em.term_address_values(ev));
        let consts = em.const_defs_for(Em::terms_use_handle(ev), need.as_deref())?;
        let terms_code = em.terms_code_g(ev, true)?;
        // Only what the terms read: the whole body's values and constants were declared here (a
        // 2 500-arm ROM `case` made this function 363 KB for two terms).
        let (slots, consts) = prune_terms_fn(slots, &consts, &terms_code);
        if persist
            && (fast_done || general_persist)
            && !time0
            && !asy
            && region == ProcKind::Reactive
            && std::env::var_os("CARC_NO_BATCH").is_none()
            && body
                .values
                .iter()
                .any(|vd| matches!(vd.op, Op::SysCall(carc_ir::SysFn::AssertCtlGet { .. }, _)))
        {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&terms_code, &consts, &slots).hash(&mut h);
            batch_key = Some(h.finish());
        }
        for (name, t, init) in slots {
            let _ = writeln!(a, "let mut {name}: {t} = {init};");
        }
        a.push_str(&consts);
        a.push_str(&terms_code);
        a.push_str("Ok(terms)\n}\n\n");
        let arm = if persist && (fast_done || general_persist) {
            "k.subscribe_persistent(tid, terms)"
        } else if body.no_time0 {
            // `always @*` (LRM 9.2.2.2.2): what the body itself wrote is no event, so the new waiter is not checked against the snapshot
            "{ let _ = snap; k.subscribe(tid, terms) }"
        } else {
            "match snap {\n            Some(s) => k.rearm(tid, terms, s),\n            None => k.subscribe(tid, terms),\n        }"
        };
        let noinit = if crate::design::has_timing_control(body) {
            "k.no_init_fire(tid);\n    "
        } else {
            ""
        };
        let _ = write!(
            a,
            "fn a{tag}{n}(w: &mut World, k: &mut Kernel<World>, tid: u32, snap: Option<Terms>) {{\n    {noinit}match t{tag}{n}(w, k) {{\n        Ok(terms) => {arm},\n        Err(wait) => k.subscribe_rearm(tid, wait),\n    }}\n}}\n\n"
        );
        out.funcs.push_str(&a);
    }
    let _ = ty;
    let i = inst;
    let rk = crate::fast::rng_key_for(inst, n);
    // A program's `initial` procedure runs in the Reactive region, and so do its descendants
    // (LRM 24.3); the run ends with them (24.7).
    let in_program =
        sk == Spawn::Initial && d.defs[d.insts[InstId::new(inst)].def].kind == DefKind::Program;
    let region = if in_program {
        ProcKind::Reactive
    } else {
        region
    };
    let mut reg = match region {
        ProcKind::Observed => format!(
            "k.set_region(t, {});",
            "carcilator_rt::native::kernel::REGION_OBSERVED"
        ),
        ProcKind::Reactive => format!(
            "k.set_region(t, {});",
            "carcilator_rt::native::kernel::REGION_REACTIVE"
        ),
        _ => String::new(),
    };
    if in_program {
        reg.push_str(&format!(" k.set_program(t, {i});"));
    }
    if asy {
        let mk = |stat: bool, comb: bool| {
            format!(
                "let t = k.new_async_thread({i}, {stat}, {comb}); k.rng_key(t, {rk}u64); k.set_future(t, q{tag}{n}(Tc {{ tid: t, inst: {i} }}));"
            )
        };
        return Ok(match sk {
            Spawn::AlwaysSens if time0 => {
                format!("    {{ {} w.time0.push(t); }}\n", mk(true, false))
            }
            Spawn::AlwaysSens => {
                format!("    {{ {} a{tag}{n}(w, k, t, None); }}\n", mk(true, false))
            }
            Spawn::Comb => format!("    {{ {} k.wake(t); }}\n", mk(false, true)),
            _ => format!("    {{ {} {reg} k.wake(t); }}\n", mk(false, false)),
        });
    }
    if let Some(sp) = split {
        return Ok(format!(
            "    {{ let t = k.new_thread(p{tag}{n}, {i}, true); k.rng_key(t, {rk}u64); w.sd.sptid{} = t; }}\n",
            sp.n
        ));
    }
    Ok(match sk {
        Spawn::Preponed => format!("    k.new_preponed(p{tag}{n}, {i});\n"),
        Spawn::Postponed => format!("    k.new_postponed(p{tag}{n}, {i});\n"),
        Spawn::Final => format!("    k.new_final(p{tag}{n}, {i});\n"),
        Spawn::AlwaysSens if time0 => {
            format!(
                "    {{ let t = k.new_thread(p{tag}{n}, {i}, true); k.rng_key(t, {rk}u64); {reg} w.time0.push(t); }}\n"
            )
        }
        Spawn::AlwaysSens => {
            let arm = format!("a{tag}{n}(w, k, t, None);");
            let arm = match batch_key {
                Some(key) => format!("if k.batch_join({key}u64, t) {{ {arm} }}"),
                None => arm,
            };
            format!(
                "    {{ let t = k.new_thread(p{tag}{n}, {i}, true); k.rng_key(t, {rk}u64); {reg} {arm} }}\n"
            )
        }
        Spawn::Comb => {
            let ctor = if exclude_writes {
                "new_late_comb_thread"
            } else {
                "new_comb_thread"
            };
            let lv = crate::fast::comb_level_stmt(i, n);
            format!(
                "    {{ let t = k.{ctor}(p{tag}{n}, {i}); k.rng_key(t, {rk}u64);{lv} {reg} k.wake(t); }}\n"
            )
        }
        _ => format!(
            "    {{ let t = k.new_thread(p{tag}{n}, {i}, false); k.rng_key(t, {rk}u64); {reg} k.wake(t); }}\n"
        ),
    })
}

/// Identifier-like words of `s`.
fn words(s: &str) -> std::collections::HashSet<&str> {
    let b = s.as_bytes();
    let mut out = std::collections::HashSet::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.insert(&s[st..i]);
        } else {
            i += 1;
        }
    }
    out
}

/// Keep, of a terms function's slots and constant assignments, only the ones the terms code
/// reaches. Constants are one-line `v<n> = <expr>;` statements; any other shape leaves everything
/// in place.
fn prune_terms_fn(
    slots: Vec<(String, String, String)>,
    consts: &str,
    terms: &str,
) -> (Vec<(String, String, String)>, String) {
    let lines: Vec<&str> = consts.lines().collect();
    let lhs = |l: &str| -> Option<String> {
        let (a, _) = l.split_once(" = ")?;
        let n = a.strip_prefix('v')?;
        (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())).then(|| a.to_string())
    };
    let simple = lines.iter().all(|l| {
        let d = |o: char, c: char| l.matches(o).count() == l.matches(c).count();
        lhs(l).is_some() && l.ends_with(';') && d('(', ')') && d('{', '}') && d('[', ']')
    });
    if !simple {
        return (slots, consts.to_string());
    }
    let mut used = words(terms);
    let mut keep = vec![false; lines.len()];
    loop {
        let mut grew = false;
        for (i, l) in lines.iter().enumerate() {
            if !keep[i] && lhs(l).is_some_and(|n| used.contains(n.as_str())) {
                keep[i] = true;
                grew = true;
                used.extend(words(l));
            }
        }
        if !grew {
            break;
        }
    }
    let consts: String = lines
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(l, _)| format!("{l}\n"))
        .collect();
    let slots = slots
        .into_iter()
        .filter(|(n, _, _)| !n.starts_with('v') || used.contains(n.as_str()))
        .collect();
    (slots, consts)
}

pub(crate) fn emit(design: &Design, testbench: Option<&str>, lay: &Layout) -> Res<Emitted> {
    emit_planned(design, testbench, lay, None)
}

/// As [`emit`], beside the static partition of `plan` (a single flattened instance): the
/// variables the plan holds natively live in `w.sd`, the units it schedules are not spawned as
/// threads, and the kernel runs `static_eval` at the end of the active region (`stat.rs`). This
/// is the boundary between static and event-driven code for designs the plain single-instance
/// emitter (`design.rs`) cannot take: packages, classes, resolved nets, hierarchical calls.
pub(crate) fn emit_planned(
    design: &Design,
    testbench: Option<&str>,
    lay: &Layout,
    plan: Option<&crate::stat::Plan>,
) -> Res<Emitted> {
    if design.tops.is_empty() {
        return unsup("no top");
    }
    crate::fast::set_rng_keys(design);
    if plan.is_none() {
        // no plan, no split variables (a failed rewrite of an earlier plan keeps its set, `qsplit::apply`)
        crate::fast::qsplit_reset();
    }
    if let Some(p) = plan
        && (design.insts.len() != 1
            || testbench.is_some()
            || lay.trace.is_some()
            || lay.vpi
            || !p.dpi_imports.is_empty()
            || !p.dpi_exports.is_empty()
            || !p.lazy.is_empty())
    {
        return unsup(
            "static partition beside the hierarchical emitter needs a plain single instance",
        );
    }
    let top = design.tops[0];
    let tdef = &design.defs[design.insts[top].def];
    let tf = {
        let e = i32::from(tdef.time_unit.0) - i32::from(design.timescale.precision.0);
        if e > 0 {
            10u64.saturating_pow(e as u32)
        } else {
            1
        }
    };
    let scope = design.insts[top].name.as_str().to_string();
    let mut cx = Cx::new(design, scope, i32::from(tdef.time_unit.0), tf);
    cx.trace_fmt = lay.trace.map(|o| o.format.rt_name());
    if let Some(p) = plan {
        cx.native = p.nat.clone();
        cx.dirty = p.inputs.clone();
        cx.native_arr = p.nat_arr.keys().copied().collect();
        cx.flat_names = true;
        // beside a static plan the crate has the integer helpers (`bv`, `ub`, `selb`, `setb`)
        cx.typed = crate::fast::typed_threads();
    }
    let native_of = |v: usize| plan.and_then(|p| p.nat.get(&v)).copied();
    let ty = &design.types;

    // ---- cells and port aliases (`interp.rs` build_cells) --------------------------------------
    let mut cellbase = Vec::new();
    let mut n_cells = 0usize;
    for (_, inst) in design.insts.iter_enumerated() {
        cellbase.push(n_cells);
        n_cells += design.defs[inst.def].vars.len();
    }
    // Package variables and class statics get kernel cells after the instances' (the interpreter
    // gives packages cells; statics are heap locations there): an event control can watch them.
    let mut pkgbase = Vec::new();
    for (_, p) in design.packages.iter_enumerated() {
        pkgbase.push(n_cells);
        n_cells += p.vars.len();
    }
    let mut clsbase = Vec::new();
    for (_, c) in design.classes.iter_enumerated() {
        clsbase.push(n_cells);
        n_cells += c.statics.len();
    }
    let mut alias: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut view: HashMap<(usize, usize), (u32, u32)> = HashMap::new();
    for (iid, inst) in design.insts.iter_enumerated() {
        for pb in &inst.ports {
            if let PortBinding::Alias { port, target } = pb {
                let parent = inst.parent.unwrap_or(iid);
                if let Some(ti) = cx.walk(parent.index(), &target.path) {
                    let t = alias
                        .get(&(ti, target.var.index()))
                        .copied()
                        .unwrap_or((ti, target.var.index()));
                    alias.insert((iid.index(), port.index()), t);
                    let outer = view.get(&(ti, target.var.index())).copied();
                    match (target.sel, outer) {
                        (Some((l, w)), o) => {
                            view.insert((iid.index(), port.index()), (l + o.map_or(0, |o| o.0), w));
                        }
                        (None, Some(o)) => {
                            view.insert((iid.index(), port.index()), o);
                        }
                        (None, None) => {}
                    }
                }
            }
        }
    }
    cx.hier = Some(Hier {
        cellbase,
        alias,
        view,
        pkgbase,
        clsbase,
        wi_group: if lay.vpi
            || lay.trace.is_some()
            || std::env::var_os("CARC_NO_WI_GROUP").is_some()
        {
            0
        } else {
            // `CARC_WI_GROUP=<n>` lowers the group size (tests reach the grouped shape with small designs)
            std::env::var("CARC_WI_GROUP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(crate::body::WI_GROUP)
        },
    });

    // ---- world fields ----------------------------------------------------------------------
    // Per-instance storage structs `WI<i>` keep every struct literal and field list small: one
    // 50k-field `World::new` is what rustc's MIR build and LLVM choke on.
    let mut fields = String::new();
    let mut inits = String::new();
    let mut inst_structs = String::new();
    for (iid, inst) in design.insts.iter_enumerated() {
        let mut ifields = String::new();
        let mut iinits = String::new();
        // fields of the groups of a big instance: group number to its field lines
        let mut gfields: std::collections::BTreeMap<usize, String> = Default::default();
        let def = &design.defs[inst.def];
        let i = iid.index();
        for (vid, var) in def.vars.iter_enumerated() {
            let v = vid.index();
            if cx
                .hier
                .as_ref()
                .is_some_and(|h| h.alias.contains_key(&(i, v)))
            {
                continue;
            }
            if native_of(v).is_some() || plan.is_some_and(|p| p.nat_arr.contains_key(&v)) {
                // held by the static partition (`w.sd.v<v>`)
                continue;
            }
            let loc = cx.var_loc(i, v);
            if let VarKind::Net {
                resolution: Resolution::User(_),
                ..
            } = &var.kind
            {
                return unsup("user-defined net resolution");
            }
            let (sty, sdef) = storage(ty, var.ty)?;
            let fname = loc
                .field
                .rsplit('.')
                .next()
                .unwrap_or(&loc.field)
                .to_string();
            // `i<k>.g<j>.s<v>`: the field lives in group `j`; its initialiser names the path
            let rel = loc
                .field
                .strip_prefix(&format!("i{i}."))
                .unwrap_or(&fname)
                .to_string();
            match rel
                .split_once('.')
                .and_then(|(g, _)| g.strip_prefix('g')?.parse().ok())
            {
                Some(j) => {
                    let _ = writeln!(gfields.entry(j).or_default(), "    pub {fname}: {sty},");
                }
                None => {
                    let _ = writeln!(ifields, "    pub {fname}: {sty},");
                }
            }
            let init = match &var.kind {
                VarKind::Param { value } => param_init(ty, var.ty, value)?,
                VarKind::Net { resolution, .. } if ty.bits_info(var.ty).is_some() => {
                    let bi = ty
                        .bits_info(var.ty)
                        .map_or((1, false), |b| (b.width, b.four_state));
                    match resolution {
                        Resolution::Tri0 => format!("BitVec::zero({})", bi.0),
                        Resolution::Tri1 => format!("BitVec::ones({})", bi.0),
                        // LRM 6.6.4: a trireg holds an unknown charge until something drives it
                        Resolution::Trireg if bi.1 => format!("BitVec::all_x({})", bi.0),
                        _ if bi.1 => format!("BitVec::all_z({})", bi.0),
                        _ => format!("BitVec::zero({})", bi.0),
                    }
                }
                _ => sdef,
            };
            let _ = writeln!(iinits, "            {rel}: {init},");
            if loc.net.is_some() {
                let df = format!("d{}", loc.var);
                let _ = writeln!(ifields, "    pub {df}: Vec<(usize, BitVec)>,");
                let _ = writeln!(iinits, "            {df}: Vec::new(),");
            }
        }
        let grouped = !gfields.is_empty();
        let nfields =
            ifields.lines().count() + gfields.values().map(|b| b.lines().count()).sum::<usize>();
        let mut group_structs = String::new();
        let mut init_tabs: std::collections::HashMap<
            usize,
            std::collections::HashMap<String, usize>,
        > = Default::default();
        for (j, body) in &gfields {
            match crate::inittab::prepare_group(body) {
                Some((b, slots)) => {
                    let _ = writeln!(
                        group_structs,
                        "#[repr(C)]\npub struct WI{i}g{j} {{\n{b}}}\n"
                    );
                    init_tabs.insert(*j, slots);
                }
                None => {
                    let _ = writeln!(group_structs, "pub struct WI{i}g{j} {{\n{body}}}\n");
                }
            }
            let _ = writeln!(ifields, "    pub g{j}: WI{i}g{j},");
        }
        inst_structs.push_str(&group_structs);
        if !ifields.is_empty() {
            // A storage struct with thousands of owning fields gets a drop glue of one function
            // with an unwind edge per field: rustc/LLVM spend minutes in it (EL2: 7 of 8.5
            // minutes, one codegen unit; docs/spikes/v6-codesize.md). The world lives until the
            // process exits, so a big struct is not dropped (the heap it owns is reclaimed by
            // the OS); small ones keep their glue.
            let entries: Vec<(String, String)> = iinits
                .lines()
                .filter_map(|l| l.trim().split_once(": "))
                .map(|(n, e)| (n.to_string(), e.trim_end_matches(',').to_string()))
                .collect();
            let chunked = grouped || entries.len() > lay.max_ops.max(1);
            // A chunked instance (the 177 000-field `WI0` of the flat OpenTitan) constructs itself
            // in a free function: `WI::new` would be in the struct's crate when the model is cut
            // into crates, and it calls the init chunks, which name the struct: one 20 MB crate for
            // the struct and all its initialisers (docs/spikes/v8-build3.md). `CARC_WI_ASSOC_NEW=1`
            // keeps the associated function.
            let free_new = chunked && std::env::var_os("CARC_WI_ASSOC_NEW").is_none();
            let ctor = if free_new {
                format!("wi{i}_new()")
            } else {
                format!("WI{i}::new()")
            };
            if nfields > lay.no_drop_fields {
                let _ = writeln!(fields, "    pub i{i}: std::mem::ManuallyDrop<WI{i}>,");
                let _ = writeln!(
                    inits,
                    "            i{i}: std::mem::ManuallyDrop::new({ctor}),"
                );
            } else {
                let _ = writeln!(fields, "    pub i{i}: WI{i},");
                let _ = writeln!(inits, "            i{i}: {ctor},");
            }
            let new_body = if chunked {
                // too many fields for one literal: write them in place, chunk by chunk
                let (fns, calls) = crate::design::init_chunks(
                    &format!("WI{i}"),
                    &format!("wi{i}_init"),
                    &entries,
                    lay.max_ops,
                    &init_tabs,
                );
                inst_structs.push_str(&fns);
                format!(
                    "let mut m = std::mem::MaybeUninit::<WI{i}>::uninit();\n        let p = m.as_mut_ptr();\n        unsafe {{\n{calls}            m.assume_init()\n        }}"
                )
            } else {
                format!("WI{i} {{\n{iinits}        }}")
            };
            if free_new {
                let _ = write!(
                    inst_structs,
                    "pub struct WI{i} {{\n{ifields}}}\n\n#[inline(never)]\npub fn wi{i}_new() -> WI{i} {{\n        {new_body}\n}}\n\n"
                );
            } else {
                let _ = write!(
                    inst_structs,
                    "pub struct WI{i} {{\n{ifields}}}\n\nimpl WI{i} {{\n    #[inline(never)]\n    pub fn new() -> Self {{\n        {new_body}\n    }}\n}}\n\n"
                );
            }
        }
    }

    // Package variables and class static properties (`Place::Var` in a package, `ClassStatic`).
    for (pid, pk) in design.packages.iter_enumerated() {
        for (vid, var) in pk.vars.iter_enumerated() {
            let (sty, sdef) = storage(ty, var.ty)?;
            let init = match &var.kind {
                VarKind::Param { value } => param_init(ty, var.ty, value)?,
                _ => sdef,
            };
            let f = format!("pk{}v{}", pid.index(), vid.index());
            let _ = writeln!(fields, "    pub {f}: {sty},");
            let _ = writeln!(inits, "            {f}: {init},");
        }
    }
    for (cid, c) in design.classes.iter_enumerated() {
        for (i, (_, t)) in c.statics.iter().enumerate() {
            let (sty, sdef) = storage(ty, *t)?;
            let f = format!("cs{}_{i}", cid.index());
            let _ = writeln!(fields, "    pub {f}: {sty},");
            let _ = writeln!(inits, "            {f}: {sdef},");
        }
    }

    // ---- processes and port connections ------------------------------------------------------
    let mut out = Out::default();
    let mut next_driver = 0usize;
    // Non-default drive strengths by driver id, as `carcilator_rt::native::net::Strengths`.
    let mut strn_table = String::new();
    let mut array_hits: Vec<String> = Vec::new();
    let mut timed_memo = std::collections::HashMap::new();
    for (iid, inst) in design.insts.iter_enumerated() {
        let i = iid.index();
        let def = &design.defs[inst.def];
        cx.enter(i);
        for (pid, p) in def.procs.iter_enumerated() {
            if plan.is_some_and(|pl| pl.skip.contains(&pid.index())) {
                continue;
            }
            let body = &def.bodies[p.body];
            // Preponed processes register first, in definition order (`collect_preponed`).
            let pass = if matches!(p.kind, ProcKind::Preponed | ProcKind::Postponed) {
                0
            } else if p.kind != ProcKind::ContAssign {
                2
            } else if reads_nothing(body) {
                0
            } else if calls_nothing(body) {
                1
            } else {
                2
            };
            if p.kind == ProcKind::Always && p.sens == Sensitivity::Implicit && reads_nothing(body)
            {
                continue;
            }
            let driver = if p.kind == ProcKind::ContAssign {
                next_driver += 1;
                if let Some((_, ds)) = def.drives.iter().find(|(q, _)| *q == pid) {
                    let lvl = |s: carc_ir::Strength| match s {
                        carc_ir::Strength::HighZ => 0,
                        carc_ir::Strength::Weak => 1,
                        carc_ir::Strength::Pull => 2,
                        carc_ir::Strength::Strong => 3,
                        carc_ir::Strength::Supply => 4,
                    };
                    let _ = write!(
                        strn_table,
                        "({next_driver}, {}, {}), ",
                        lvl(ds.zero),
                        lvl(ds.one)
                    );
                }
                next_driver
            } else {
                next_driver += 1;
                next_driver | PROC_DRIVER
            };
            // `CARC_NATIVE_PROCS=148296,...`: where these processes are (a profile names threads
            // by their process number)
            if std::env::var("CARC_NATIVE_PROCS").is_ok_and(|l| {
                l.split(',')
                    .any(|x| x.trim().parse::<usize>().is_ok_and(|n| n == pid.index()))
            }) {
                let mut names: Vec<String> = Vec::new();
                for vd in body.values.iter() {
                    if let carc_ir::Op::Write { place, .. } = &vd.op {
                        crate::design::written_cells(place, &mut |c| {
                            let n = def.vars[carc_ir::VarId::new(c)].name.as_str().to_string();
                            if !names.contains(&n) && names.len() < 4 {
                                names.push(n);
                            }
                        });
                    }
                }
                eprintln!(
                    "carc-native: proc p{} {:?} writes {names:?}",
                    pid.index(),
                    p.kind
                );
            }
            // A process names the first array it cannot reach and stops: with that array out of
            // the native fields in this emission it is emitted again, which names the next one.
            // The caller replans without all of them (one plan per array of a pipeline of forty
            // `rvfi_stage_*` arrays otherwise: a plan of flat OpenTitan takes a minute and a half).
            let mut tries = 0;
            let code = loop {
                match emit_proc(
                    &mut cx,
                    &mut out,
                    i,
                    pid.index(),
                    body,
                    spawn_kind(p),
                    &p.sens,
                    p.kind == ProcKind::AlwaysComb,
                    driver,
                    p.kind,
                    plan.and_then(|pl| {
                        (iid == design.tops[0])
                            .then(|| pl.splits.get(&pid.index()))
                            .flatten()
                    }),
                ) {
                    Ok(c) => break Some(c),
                    // collect every array the event kernel reaches; the caller replans without them
                    Err(crate::GenError::Unsupported(m)) if m.contains("NATARR:") => {
                        let fresh = crate::design::natarr_hits(&m)
                            .into_iter()
                            .filter(|v| cx.native_arr.remove(v))
                            .count();
                        array_hits.push(format!("{m} [proc {}]", pid.index()));
                        tries += 1;
                        if fresh == 0
                            || tries > 256
                            || std::env::var_os("CARC_NO_ARRAY_RETRY").is_some()
                        {
                            break None;
                        }
                    }
                    // an array already out of the fields in this emission: the replan decides
                    Err(_) if tries > 0 => break None,
                    Err(e) => return Err(e),
                }
            };
            let Some(code) = code else {
                continue;
            };
            out.spawns.push(SpawnStmt {
                pass,
                inst: i,
                group: 0,
                seq: pid.index(),
                code,
                initial: p.kind == ProcKind::Initial,
                timed: p.kind == ProcKind::Initial
                    && design.process_is_timed(iid, pid, &mut timed_memo),
            });
        }
        for pb in &inst.ports {
            let PortBinding::Connect { conn, .. } = pb else {
                continue;
            };
            let Some(parent) = inst.parent else {
                return unsup("port connection on an instance without a parent");
            };
            let pdef = &design.defs[design.insts[parent].def];
            if pdef.kind == DefKind::Program {
                return unsup("program block");
            }
            let body = &pdef.bodies[*conn];
            let pass = if reads_nothing(body) {
                0
            } else if calls_nothing(body) {
                1
            } else {
                2
            };
            next_driver += 1;
            // As the interpreter: a combinational thread of the parent, keyed after the
            // Definition's own processes.
            let n = pdef.procs.len() + conn.index();
            cx.enter(parent.index());
            let code = emit_proc(
                &mut cx,
                &mut out,
                parent.index(),
                n,
                body,
                Spawn::Comb,
                &Sensitivity::None,
                false,
                next_driver,
                ProcKind::ContAssign,
                None,
            )?;
            cx.enter(i);
            out.spawns.push(SpawnStmt {
                pass,
                inst: i,
                group: 1,
                seq: conn.index(),
                code,
                initial: false,
                timed: false,
            });
        }
    }

    if !array_hits.is_empty() {
        return unsup(array_hits.join(" "));
    }

    // ---- variable initialisers ----------------------------------------------------------------
    // Package variables, instance variables, then class statics (`init_vars`,
    // `init_class_statics`); package and class bodies run with the first top as the instance.
    let mut init_calls = String::new();
    let t0 = design.tops[0].index();
    let init_keys = design.var_init_rng_keys();
    for (pid, pk) in design.packages.iter_enumerated() {
        for (vid, var) in pk.vars.iter_enumerated() {
            let Some(b) = var.init else { continue };
            if matches!(var.kind, VarKind::Param { .. }) {
                continue;
            }
            let field = format!("pk{}v{}", pid.index(), vid.index());
            let name = format!("initpk{}v{}", pid.index(), vid.index());
            let e = InitJob {
                body: &pk.bodies[b],
                own: Own::Pkg(pid.index()),
                inst: t0,
                name,
                field,
                ty: var.ty,
                native: None,
                rng_key: None,
            };
            emit_init(&mut cx, &mut out, &mut init_calls, e)?;
        }
    }
    // Class statics before the instances' variable initialisers: `C a = new;` may read them.
    for (cid, c) in design.classes.iter_enumerated() {
        for (i, b) in &c.static_inits {
            let e = InitJob {
                body: &c.bodies[*b],
                own: Own::Class(cid.index()),
                inst: t0,
                name: format!("initcs{}_{i}", cid.index()),
                field: format!("cs{}_{i}", cid.index()),
                ty: c.statics[*i as usize].1,
                native: None,
                rng_key: None,
            };
            emit_init(&mut cx, &mut out, &mut init_calls, e)?;
        }
    }

    for (iid, inst) in design.insts.iter_enumerated() {
        let i = iid.index();
        let def = &design.defs[inst.def];
        for (vid, var) in def.vars.iter_enumerated() {
            let Some(b) = var.init else { continue };
            if matches!(var.kind, VarKind::Param { .. }) {
                continue;
            }
            cx.enter(i);
            let v = vid.index();
            let e = InitJob {
                body: &def.bodies[b],
                own: Own::Def,
                inst: i,
                name: format!("init{}{v}", cx.tag()),
                field: if native_of(v).is_some() {
                    String::new()
                } else {
                    cx.var_loc(i, v).field
                },
                ty: var.ty,
                native: native_of(v).map(|w| (v, w)),
                rng_key: init_keys.get(&(i, v)).copied(),
            };
            emit_init(&mut cx, &mut out, &mut init_calls, e)?;
        }
    }
    // ---- functions (worklist: calls request their callees) --------------------------------------
    let mut fn_structs = String::new();
    let mut st_fields = String::new();
    let mut st_inits = String::new();
    // DPI exports first: they request the SV functions they call. Only an import can call one.
    let dpi_exports = if design.exports.is_empty() || (design.imports.is_empty() && !lay.cxx_main) {
        String::new()
    } else {
        crate::dpi::exports(design, &mut cx, lay.dpi_rust, &BTreeSet::new())?
    };
    cx.own = Own::Def;
    while let Some(key) = cx.need.pop() {
        let (ii, own, fi) = funref(key);
        cx.enter(ii);
        cx.own = own;
        let (func, body) = cx_owner_func(design, ii, own, fi)?;
        let r = rt(ty, func.ret)?;
        let ret = r.rust();
        let tg = key_tag(key);
        if cx.func_async(key) {
            let named = (own == Own::Def
                && cx
                    .disabled_funcs
                    .contains(&(design.insts[InstId::new(ii)].def.index(), fi)))
            .then_some(fi);
            let src = crate::asyn::machine_src(&mut cx, body, &tg, ret, Mode::Value, named)?;
            out.funcs.push_str(&src);
            cx.functions += 1;
            continue;
        }
        let mut em = Em::for_func(&mut cx, body);
        em.func_static = (func.lifetime == carc_ir::Lifetime::Static).then(|| tg.clone());
        let mut st = format!("pub struct L{tg} {{\n");
        let mut sn = format!("impl L{tg} {{\n    pub fn new() -> Self {{\n        L{tg} {{\n");
        for (id, l) in body.locals.iter_enumerated() {
            let (t, init) = storage(ty, l.ty)?;
            let _ = writeln!(st, "    pub l{}: {t},", id.index());
            let _ = writeln!(sn, "            l{}: {init},", id.index());
        }
        st.push_str("}\n");
        sn.push_str("        }\n    }\n}\n");
        fn_structs.push_str(&st);
        fn_structs.push_str(&sn);
        let mut f =
            format!("fn f{tg}(w: &mut World, k: &mut Kernel<World>, lc: &mut L{tg}) -> {ret} {{\n");
        for (name, t, init) in em.slots()? {
            let _ = writeln!(f, "let mut {name}: {t} = {init};");
        }
        let start = format!("let mut blk: usize = {};", body.entry.index());
        em.emit_blocks(Mode::Value, &start)?;
        f.push_str(&em.out);
        f.push_str("}\n\n");
        out.funcs.push_str(&f);
        cx.functions += 1;
    }
    for key in &cx.statics {
        let tg = key_tag(*key);
        if cx.async_memo.get(key) == Some(&true) {
            let _ = writeln!(st_fields, "    pub st{tg}: Lc<L{tg}>,");
            let _ = writeln!(st_inits, "            st{tg}: Lc::new(L{tg}::new()),");
            continue;
        }
        let _ = writeln!(st_fields, "    pub st{tg}: L{tg},");
        let _ = writeln!(st_inits, "            st{tg}: L{tg}::new(),");
    }
    let mut frame_fields = String::new();
    let mut frame_inits = String::new();
    for n in &out.frame_names {
        let _ = writeln!(frame_fields, "    pub f{n}: F{n},");
        let _ = writeln!(frame_inits, "            f{n}: F{n}::new(),");
    }

    // ---- spawn order (spawn_all) ---------------------------------------------------------------
    out.spawns.sort_by_key(|s| (s.pass, s.inst, s.group, s.seq));
    vl_initials(design, &mut out.spawns);
    let pass_code = |p: u8| -> String {
        out.spawns
            .iter()
            .filter(|s| s.pass == p)
            .map(|s| s.code.as_str())
            .collect()
    };
    let (p0, p1, p2) = (pass_code(0), pass_code(1), pass_code(2));
    // `start` runs once: its statements go to bounded `#[inline(never)]` chunk functions.
    let mut start_fns = String::new();
    let mut chunk = |name: &str, code: &str| {
        crate::design::chunk_lines(name, code, lay.max_ops, "w, k", &mut start_fns)
    };
    let init_calls = chunk("start_init", &init_calls);
    let (p0, p1, p2) = (
        chunk("start_p0", &p0),
        chunk("start_p1", &p1),
        chunk("start_p2", &p2),
    );

    // ---- assemble ------------------------------------------------------------------------------
    let tp = i32::from(design.timescale.precision.0);
    let t0c = {
        let own;
        let list: &Vec<(usize, usize, u8)> = match plan {
            Some(p) => &p.t0_const,
            None => {
                own = crate::stat::t0_const_unplanned(design);
                &own
            }
        };
        let cb = &cx
            .hier
            .as_ref()
            .map(|h| h.cellbase.clone())
            .unwrap_or_default();
        crate::stat::t0_const_stmt(list.iter().map(|(i, v, b)| (cb[*i] + *v, *b)))
    };
    let xie = format!(
        "{t0c}{}{}{}",
        if lay.x_initial_edge {
            "    k.x_initial_edge = true;\n"
        } else {
            ""
        },
        if lay.change_init {
            "    k.change_init = true;\n"
        } else {
            ""
        },
        if lay.legacy_random_stream {
            "    k.ctx.set_legacy_random_stream(true);\n"
        } else {
            ""
        }
    );
    let tu = i32::from(tdef.time_unit.0);
    let mut s = String::from(HEADER);
    let all_inits = format!("{inits}{frame_inits}{st_inits}");
    let sd_new = plan.map(|p| format!("D{}::new()", p.top_def));
    let strn_init = format!("vec![{strn_table}]");
    let mut extras: Vec<(&str, &str)> =
        vec![("drv", "0"), ("time0", "Vec::new()"), ("strn", &strn_init)];
    if let Some(e) = &sd_new {
        extras.push(("sd", e));
    }
    let (new_fn, init_fns) = crate::design::world_new(
        &all_inits,
        &extras,
        &cx.consts,
        lay.max_ops,
        &Default::default(),
    );
    let sd_field = plan.map_or(String::new(), |p| format!("    pub sd: D{},\n", p.top_def));
    let _ = write!(
        s,
        "pub struct World {{\n{fields}    pub k: Vec<BitVec>,\n    pub drv: usize,\n    pub strn: Vec<(usize, u8, u8)>,\n    pub time0: Vec<u32>,\n{sd_field}{frame_fields}{st_fields}}}\n\n{new_fn}{init_fns}{}\n{fn_structs}\n{}{}\n{}{inst_structs}{start_fns}",
        out.frames,
        out.funcs,
        cx.extra_funcs,
        crate::fast::pure_module(&cx.pure_fns)
    );
    if let Some(p) = plan {
        s.push_str(&cx.assoc_ptrs_fn(p));
    }
    let uses_dpi = !cx.imports.is_empty() || (lay.cxx_main && !design.exports.is_empty());
    if uses_dpi {
        s.push_str(&crate::dpi::prelude_hier(design, lay.dpi_rust));
        s.push_str(&dpi_exports);
        if !lay.dpi_rust {
            s.push_str(&crate::dpi::c_decls(design, &cx.imports)?);
        }
        for &i in &cx.imports {
            s.push_str(&crate::dpi::wrapper(design, i, lay.dpi_rust, true)?);
        }
    }
    let (groups, pre_rs) = match plan {
        Some(p) => crate::design::push_static(&mut s, p, design, lay)?,
        None => (Vec::new(), None),
    };
    let static_start = if plan.is_some() {
        "    static_init(w);\n    k.static_eval = Some(static_eval);\n    k.static_comb = Some(static_comb);\n    k.static_dirty = true;\n"
    } else {
        ""
    };
    // The first static settle comes after the Preponed region of time 0 (below): the sampled value
    // of a variable at time 0 is its initial value (16.5.1; `carc-interp` `start` runs
    // `run_preponed` before it spawns anything or settles). Lane v9-svast3.
    let static_settle0 = if plan.is_some() {
        "    static_settle(w, k);\n"
    } else {
        ""
    };
    // The static units settle before the pass-1 threads run, as `Kernel::run` does before its
    // `initial` blocks: `settle` takes the active threads first, so a continuous assignment the
    // event kernel runs would read the pre-evaluation value of a static output, and the first
    // static evaluation, which takes the snapshot the waiters are told changes against, would
    // never tell it (OpenTitan's ibex `alu_op_b_mux_sel` stayed 0, `auipc` lost its immediate).
    let static_first = if plan.is_some() {
        "    if k.static_dirty {\n        k.static_dirty = false;\n        static_eval(w, k);\n    }\n"
    } else {
        ""
    };
    let dpi_init = if uses_dpi && !lay.dpi_rust {
        "    carcilator_dpi::native::line_buffer_stdout();\n    std::hint::black_box(carcilator_dpi::force_link());\n    dpi_register();\n"
    } else if uses_dpi {
        "    carcilator_dpi::native::line_buffer_stdout();\n"
    } else {
        ""
    };
    let _ = write!(
        s,
        r#"fn make(mut ctx: Context) -> (Kernel<World>, World) {{
    ctx.set_time_precision({tp});
    ctx.set_time_unit({tu});
{dpi_init}    let mut k: Kernel<World> = Kernel::new(ctx, {n_cells});
{xie}    let w = World::new();
    (k, w)
}}

/// Time-0 start-up, in `carc-interp`'s order (`drive.rs` `start`).
fn start(w: &mut World, k: &mut Kernel<World>) {{
{init_calls}{static_start}{p0}    k.run_preponed(w);
{static_settle0}{p1}{static_first}    k.settle(w);
{p2}    k.drain(w);
    for t in std::mem::take(&mut w.time0) {{
        k.wake(t);
    }}
}}

/// The scheduler loop, instantiated in the crate of the hot code (`real_main` is start-up code, so a split design builds
/// its crate at opt-level 0, and the generic `Kernel<World>` functions it names would be instantiated there).
#[inline(never)]
fn run_kernel(k: &mut Kernel<World>, w: &mut World) -> Exit {{
    k.run(w)
}}

fn real_main() -> i32 {{
    let mut ctx = Context::new();
    ctx.command_args(&std::env::args().skip(1).collect::<Vec<_>>());
    let (mut k, mut w) = make(ctx);
    start(&mut w, &mut k);
    let exit = run_kernel(&mut k, &mut w);
    k.ctx.write_coverage();
    k.ctx.stats_print_summary();
    k.ctx.flush();
    match exit {{
        Exit::Finish | Exit::Quiescent => 0,
        Exit::Stop => 1,
        Exit::Error(e) => {{
            eprintln!("%Error-CARC-INTERP: {{e}}");
            1
        }}
    }}
}}

fn main() {{
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(real_main)
        .expect("spawn");
    match h.join() {{
        Ok(c) => std::process::exit(c),
        Err(_) => {{
            eprintln!("%Error-CARC-INTERNAL: the simulation thread panicked");
            std::process::exit(1);
        }}
    }}
}}
"#
    );
    // `CARC_NO_RUN_KERNEL=1`: the scheduler loop is instantiated in the start-up crate again (measurement switch).
    if std::env::var_os("CARC_NO_RUN_KERNEL").is_some() {
        s = s.replacen(
            "#[inline(never)]\nfn run_kernel(",
            "#[inline(always)]\nfn run_kernel(",
            1,
        );
    }
    if let Some(o) = lay.trace {
        s.push_str(&crate::trace::table_code(
            design,
            o,
            &|i, v| Some(cx.var_loc(i, v).field),
            true,
        ));
    }
    if plan.is_none() {
        s.push_str(&crate::model::hier_model_code(&cx, top.index()));
    }
    if let Some(tb) = testbench {
        let mname = crate::model::model_name(design);
        s = s.replace("fn real_main() -> i32 {", "fn sim_main() -> i32 {");
        // A testbench that sets up the context (command line) defines `testbench_pre`: it runs
        // before the model is built, as a C++ main calls `commandArgs` before `new Vtop`.
        let pre = if tb.contains("fn testbench_pre(") {
            "    testbench_pre(&ctx);\n"
        } else {
            ""
        };
        let _ = write!(
            s,
            "\n{tb}\n\nfn real_main() -> i32 {{\n    let ctx = ContextRef::new();\n{pre}    let mut top = {mname}::new(&ctx);\n    let code = testbench(&mut top);\n    top.final_();\n    ctx.flush();\n    code\n}}\n"
        );
    }
    let (s, pre_rs, groups) = crate::qsplit::apply(s, pre_rs, groups)?;
    let s = huge_text_main(s);
    Ok(Emitted {
        main_rs: crate::modsplit::split_modules(s),
        groups,
        pre_rs,
        functions: cx.functions + plan.map_or(0, |p| p.functions),
        static_units: plan.map_or(0, |p| p.units),
        static_ops: plan.map_or(0, |p| p.ops),
        static_why: plan
            .is_none()
            .then(|| "hierarchy on the event kernel".to_string()),
        forced_dynamic: plan.map_or(0, |p| p.forced),
        max_fn_ops: plan.map_or(0, |p| p.max_fn_ops),
        uses_dpi,
    })
}

/// `PortDir` of a top port as the model reports it; `Inout` is an input as in `InterpModel`.
pub(crate) fn is_input(d: &PortDir) -> bool {
    matches!(d, PortDir::Input | PortDir::Inout)
}

/// Function `fi` of `own`, with its body (`inst` holds a Definition's functions).
fn cx_owner_func(
    d: &Design,
    inst: usize,
    own: Own,
    fi: usize,
) -> Res<(&carc_ir::Func, &carc_ir::Body)> {
    let fid = carc_ir::FuncId::new(fi);
    let (funcs, bodies) = match own {
        Own::Def => {
            let def = &d.defs[d.insts[InstId::new(inst)].def];
            (&def.funcs, &def.bodies)
        }
        Own::Pkg(p) => {
            let pk = &d.packages[carc_ir::PkgId::new(p)];
            (&pk.funcs, &pk.bodies)
        }
        Own::Class(c) => {
            let cl = &d.classes[carc_ir::ClassId::new(c)];
            (&cl.funcs, &cl.bodies)
        }
    };
    let Some(func) = funcs.get(fid) else {
        return unsup("function that does not exist");
    };
    Ok((func, &bodies[func.body]))
}

/// One variable initialiser to emit.
struct InitJob<'a> {
    body: &'a Body,
    own: Own,
    inst: usize,
    name: String,
    field: String,
    ty: carc_ir::TypeId,
    /// Held natively by the static partition: (variable, width).
    native: Option<(usize, u32)>,
    /// The static-initializer RNG key when the initializer creates an object (18.14.1).
    rng_key: Option<u64>,
}

/// Emit the function evaluating an initialiser and the start-up call storing its result.
fn emit_init<'a>(
    cx: &mut Cx<'a>,
    out: &mut Out,
    init_calls: &mut String,
    j: InitJob<'a>,
) -> Res<()> {
    let ty = &cx.d.types;
    if j.body.may_suspend() {
        return unsup("variable initialiser that suspends");
    }
    let r = rt(ty, j.ty)?;
    let stored_val = crate::ty::is_val(ty, j.ty);
    if r == Rt::Void {
        return unsup("void variable");
    }
    let ret = r.rust();
    cx.enter(j.inst);
    cx.own = j.own;
    let mut em = Em::new(cx, j.body, None);
    let mut f = format!(
        "fn {}(w: &mut World, k: &mut Kernel<World>) -> {ret} {{\n",
        j.name
    );
    if let Some(k) = j.rng_key {
        let _ = writeln!(f, "let _rg = k.ctx.rng_init_scope({k}u64);");
    }
    for (name, t, init) in em.slots()? {
        let _ = writeln!(f, "let mut {name}: {t} = {init};");
    }
    let start = format!("let mut blk: usize = {};", j.body.entry.index());
    em.emit_blocks(Mode::Value, &start)?;
    f.push_str(&em.out);
    f.push_str("}\n\n");
    let dyn_c = em.coerce_to(j.ty, "v".into());
    out.funcs.push_str(&f);
    cx.functions += 1;
    cx.own = Own::Def;
    let (name, field) = (&j.name, &j.field);
    match r {
        Rt::Bits { w, four, .. } if j.native.is_some() => {
            let _ = writeln!(
                init_calls,
                "    {{ let v = {name}(w, k); w.sd.v{} = {}; }}",
                j.native.map_or(0, |x| x.0),
                match j.native.and_then(|x| {
                    crate::fast::quad_w(
                        cx.d,
                        cx.d.insts[carc_ir::InstId::new(cx.cur)].def,
                        carc_ir::VarId::new(x.0),
                    )
                }) {
                    Some(qw) => crate::fast::qf_ub(qw, &format!("&ops::fit(v, {w}, {four})")),
                    None => crate::fast::ub_to(w, &format!("&ops::fit(v, {w}, {four})")),
                }
            );
        }
        Rt::Bits { w, four, .. } => {
            let _ = writeln!(
                init_calls,
                "    {{ let v = {name}(w, k); w.{field} = ops::fit(v, {w}, {four}); }}"
            );
        }
        Rt::Dyn if !stored_val => {
            // An unpacked array is stored as a `Vec`: fill it from the initialiser's `Value`.
            let _ = writeln!(
                init_calls,
                "    {{ let v = {name}(w, k); dynv::SetVal::set_val(&mut w.{field}, &{dyn_c}); }}"
            );
        }
        Rt::Dyn => {
            let _ = writeln!(
                init_calls,
                "    {{ let v = {name}(w, k); w.{field} = {dyn_c}; }}"
            );
        }
        _ => {
            let _ = writeln!(init_calls, "    {{ let v = {name}(w, k); w.{field} = v; }}");
        }
    }
    Ok(())
}

/// Storage initialiser of a parameter of type `t` (`carc-interp` `from_const` + `coerce`): a
/// bit-vector, real or string directly, an unpacked array as the `Vec` its storage is, and any
/// other aggregate (struct, queue, ...) as the `Value` of the constant.
pub(crate) fn param_init(ty: &carc_ir::TypeTable, t: carc_ir::TypeId, c: &Const) -> Res<String> {
    use carc_ir::Type;
    Ok(match (c, rt(ty, t)?) {
        (Const::Bits(b), Rt::Bits { w, four, .. }) => {
            format!("ops::fit({}, {w}, {four})", bits_expr(b))
        }
        (Const::Real(r), Rt::Real) => format!("f64::from_bits({:#x}u64)", r.to_bits()),
        (Const::Str(s), Rt::Str) => format!("{s:?}.as_bytes().to_vec()"),
        (Const::Aggregate(v), Rt::Dyn) if matches!(ty.get(t), Type::Unpacked { .. }) => {
            let Type::Unpacked { elem, .. } = ty.get(t) else {
                unreachable!()
            };
            let items: Res<Vec<String>> = v.iter().map(|e| param_init(ty, *elem, e)).collect();
            format!("vec![{}]", items?.join(", "))
        }
        (c, Rt::Dyn) if crate::ty::is_val(ty, t) => crate::body::const_val(c),
        (c, r) => return unsup(format!("parameter value {c:?} for {r:?}")),
    })
}

/// `initial` blocks of different instances run in Verilator's order (`Design::vl_order`), as in
/// the interpreter's `spawn_all`: the untimed blocks first, then the timed ones, each group in
/// Verilator order. The n-th `initial` in spawn order is replaced by the n-th in that sequence, so
/// every other process keeps its position.
fn vl_initials(design: &Design, spawns: &mut [SpawnStmt]) {
    let slots: Vec<usize> = (0..spawns.len()).filter(|&k| spawns[k].initial).collect();
    let rank: std::collections::HashMap<usize, usize> = design
        .vl_order()
        .iter()
        .enumerate()
        .map(|(r, i)| (i.index(), r))
        .collect();
    let mut order = slots.clone();
    order.sort_by_key(|&k| {
        (
            spawns[k].timed,
            rank.get(&spawns[k].inst).copied().unwrap_or(usize::MAX),
            spawns[k].seq,
        )
    });
    let codes: Vec<String> = order.iter().map(|&k| spawns[k].code.clone()).collect();
    for (&slot, code) in slots.iter().zip(codes) {
        spawns[slot].code = code;
    }
}

/// The generated `main` first remaps the binary's text onto huge pages (`carcilator_rt::hugetext`, lane v8-xlive: best effort,
/// no privilege; `CARC_NO_HUGE_TEXT=1` at generation time leaves the call out, at run time makes it return at once).
pub(crate) fn huge_text_main(s: String) -> String {
    let s = if std::env::var_os("CARC_NO_HUGE_TEXT").is_some() {
        s
    } else {
        s.replace(
            "fn main() {\n    let h = std::thread::Builder::new()",
            "fn main() {\n    carcilator_rt::hugetext::remap();\n    let h = std::thread::Builder::new()",
        )
    };
    // the build-time self-profile's training-run watchdog (`carcilator_rt::selfprofile`; a no-op without `CARC_SELF_PROFILE_SECS`)
    let s = s.replacen(
        "    let h = std::thread::Builder::new()",
        "    carcilator_rt::selfprofile::arm();\n    let h = std::thread::Builder::new()",
        1,
    );
    huge_state_main(s)
}

/// The simulation thread asks for huge pages for the stack range its state (`World`, tens of megabytes for a big design) will occupy,
/// before it enters `real_main` (`carcilator_rt::hugetext::advise_state`, lane v9-bp1; `CARC_NO_HUGE_STATE=1` at generation time leaves
/// the call out, at run time makes it return at once). The text is not changed when the model has no `World`.
pub(crate) fn huge_state_main(s: String) -> String {
    if std::env::var_os("CARC_NO_HUGE_STATE").is_some() || !s.contains("pub struct World") {
        return s;
    }
    s.replace(
        ".spawn(real_main)",
        ".spawn(|| {\n            carcilator_rt::hugetext::advise_state(std::mem::size_of::<World>());\n            real_main()\n        })",
    )
}
