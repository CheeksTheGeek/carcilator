// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit lanes: runs of one-bit continuous assignments become word operations (lane `v8-bpword`).
//!
//! BlackParrot's `bsg_mux_one_hot` (and the other basejump_stl selectors) are written as
//!
//! ```text
//! for (i = 0; i < width; i++) begin : reduce
//!   wire [els-1:0] gather;
//!   for (j = 0; j < els; j++) assign gather[j] = data_masked[j][i];
//!   assign data_o[i] = |gather;
//! end
//! ```
//!
//! Elaborated, that is `width x (els + 1)` tiny processes: 27 412 gather assignments and 9 810
//! reductions in BlackParrot 1x1, each with its own step (a one-bit select, a one-bit insert, a
//! snapshot and compare of the gather wire) in the generated code; 40 % of all steps of the
//! design and about 14 % of the executed code bytes are inserts of single bits.
//!
//! Verilator code read: `V3Gate.cpp` (a wire with one driver and one consumer is substituted
//! into the consumer, `GateVarVertex` / `consumeReaders`), then `V3Const.cpp` (`ifAdjacentSel`,
//! `replaceConcatSel`: adjacent one-bit selects join into one word select, `AstRedOr` of a
//! `AstConcat` distributes over the bits). The result is `data_o = m[0] | m[1] | m[2] | m[3]` on
//! whole words. Departure: the join is done on whole processes before the schedule exists (the
//! processes are continuous assignments, so their order is the schedule's), and only for
//! two-state bitwise lanes with unit stride; nothing is unrolled and re-merged.
//!
//! # Pass A: a wire written by disjoint constant slices and read once
//!
//! A variable `G` of a plain type, not observable (no port, `public`, `forceable`, trace, event
//! term, initialiser, hierarchical reference), whose every bit is driven by exactly one
//! continuous assignment of a constant slice (straight line, pure, never reads `G`, no drive
//! strength) and which is read by exactly one other continuous assignment `R` at exactly one
//! whole-variable read: the drivers' expressions are cloned into `R` in place of the read (a
//! concatenation of the slices), the drivers leave the design. `R` writes nothing the drivers read,
//! so the clone sees the values the wire had: all of them are continuous assignments, the
//! settled value of the wire is a function of the settled sources whenever `R` evaluates. A
//! reduction (`|`, `&`, `^`) of the read distributes over the slices (`|{a,b,c} = a | b | c`).
//!
//! # Pass C: a wire read once by a clocked process is computed there (lane v9-vx3)
//!
//! A wire `G` built from at least [`MIN_SEQ_PARTS`] constant slices, each driven by a continuous assignment of a pure
//! expression (selects, bitwise and arithmetic operators, `?:`, reads of unpacked arrays at a run-time index), and read
//! by exactly one process, a clocked one that never suspends, at one whole-variable read: the drivers' expressions are
//! cloned in front of the read, in the block that holds it, and the drivers leave the design. Vortex's `VX_dp_ram`
//! writes `ram[waddr] <= ram_n` under `if (write)` with `ram_n[i*8 +: 8] = wren[i] ? wdata[..] : ram[waddr][..]` (64 byte
//! drivers per bank): as a wire they ran in every cycle in which any input changed (15 % of the instructions of Vortex mini
//! saxpy), computed in the process they run only when a word is written, which is what Verilator's `V3Gate` makes of it.
//!
//! Exactness: at the read the clone evaluates the same expressions on the same values the wire's drivers saw. Every
//! variable the drivers read is written only by continuous assignments, combinational processes and non-blocking writes
//! (a blocking write by a clocked or initial process, a call or a system task could change a source between the
//! wire's last evaluation and the read), is not the wire itself, and the reader never suspends before the read. A clocked
//! process reads a combinational wire only after the static schedule has settled the combinational logic, so the wire holds
//! the function of the sources' current values; the clone computes that function at the same instant. Pure expressions
//! cannot differ in four-state values because the clone is the same IR. `CARC_NO_BITLANE_C=1` (generation time) turns the
//! pass off, `CARC_SEQWIRE_MIN=<n>` changes the least number of parts.
//!
//! # Pass B: lanes
//!
//! Continuous assignments `D[a + i*w +: w] = f(S1[b1 + i*w +: w], .., invariant parts)` for
//! consecutive `i` (the same expression shape, bitwise operators only, offsets of each select
//! either fixed or advancing by `w`) become one assignment on `n*w` bits. The merged process reads
//! and writes exactly the union of the bits the lanes did, so every dependence is the same; the
//! lanes' sources never include `D`.
//!
//! Exactness: every merged lane is a plain bitwise function (`& | ^ ~ ?:` of constant selects; LRM
//! 11.4.8 and 11.4.11 define them per bit, on both planes, and a one-bit condition acts alike on
//! every lane), so lane `i` of the word equals the original lane, for two-state and four-state
//! values (lane `v9-dcfast`: a four-state design kept all 55 000 one-bit processes of BlackParrot,
//! the two-state build 17 000; `CARC_NO_BITLANE_X=1` returns to two-state values only). A
//! four-state wire is substituted only when it is a variable or a `wire`/`tri`/`uwire` net with a
//! single driver (6.6: no resolution function applies), and the whole expression of a lane has
//! one kind of values. The pass runs on
//! the native flow only: the interpreter, the oracle, still sees the lanes as written.
//!
//! `CARC_NO_BITLANE=1` (at generation time) turns both passes off, `CARC_NO_BITLANE_A=1` pass A.

use carc_ir::{
    BinOp, Body, Const, ConstBits, Design, Idx, Op, Place, Process, Sensitivity, SliceDir,
    Terminator, TypeTable, UnOp, ValueDef, ValueId, VarId, VarKind, WriteKind,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Widest lane (bits) that is merged.
const MAX_LANE: u64 = 32;

/// A definition merges its lanes only when at least one process in this many goes.
const MIN_REMOVED_RATIO: usize = 20;

/// Fewest lanes of a merged word wider than the native 128 bits.
const MIN_WIDE_LANES: usize = 8;

/// Largest merged lane word (bits).
const MAX_WORD: u32 = 4096;

/// Widest four-state wire (bits) that pass A folds into its reader: the width of the native four-state planes. `CARC_BITLANE_WIDE_X=1`
/// (generation time) lifts the limit (the v9-dcfast behaviour).
const MAX_FOUR_WIRE: u32 = 128;

/// Counters of one run.
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    /// Wires substituted into their only reader (pass A).
    pub wires: usize,
    /// Processes removed by pass A.
    pub wire_procs: usize,
    /// Lane groups merged (pass B).
    pub groups: usize,
    /// Processes removed by pass B.
    pub lane_procs: usize,
    /// Wires read once by a clocked process and computed in it (pass C).
    pub seq_wires: usize,
    /// Processes removed by pass C.
    pub seq_procs: usize,
}

/// Whether pass A (wire substitution) runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wires {
    /// By the size of the state: like the design-level wire substitution of `gate.rs` (a design whose
    /// state fits twice the L1d, or is far bigger than the L2, loses more than it gains from folding
    /// wires: the readers lose the cutoff at the wire), see [`state_estimate`].
    Auto,
    /// Always.
    On,
    /// Never.
    Off,
}

/// Bytes of the state struct of a single-instance design, estimated from its variables (scalars of
/// at most 128 bits by their native size, wider ones by their limbs, unpacked arrays of at most 4 KB
/// inline): within 15 % of the real `struct D0` on BlackParrot (196 / 192 KB), Vortex (109 / 94),
/// VeeR-EL2 (31 / 34) and OpenTitan (371 / 397).
pub fn state_estimate(d: &Design) -> usize {
    fn size(types: &TypeTable, t: carc_ir::TypeId) -> usize {
        if let Some(b) = types.bits_info(t) {
            return match b.width {
                0..=8 => 1,
                9..=16 => 2,
                17..=32 => 4,
                33..=64 => 8,
                65..=128 => 16,
                w => (w as usize).div_ceil(64) * 8,
            };
        }
        if let carc_ir::Type::Unpacked { elem, range } = types.get(t) {
            let n = size(types, *elem) * range.len() as usize;
            return if n <= 4096 { n } else { 0 };
        }
        0
    }
    let mut n = 0;
    for inst in d.insts.iter() {
        n += d.defs[inst.def]
            .vars
            .iter()
            .filter(|v| !matches!(v.kind, VarKind::Param { .. }))
            .map(|v| size(&d.types, v.ty))
            .sum::<usize>();
    }
    n
}

/// Run both passes on every definition of `d` (wire substitution by [`Wires::Auto`]); returns the
/// counters. `traced`: every variable is observable (a waveform is written), so no wire is removed.
pub fn fold_bit_lanes(d: &mut Design, traced: bool) -> Stats {
    fold_bit_lanes_with(d, traced, Wires::Auto)
}

/// [`fold_bit_lanes`] with the wire substitution forced on or off.
pub fn fold_bit_lanes_with(d: &mut Design, traced: bool, wires: Wires) -> Stats {
    let mut st = Stats::default();
    if std::env::var_os("CARC_NO_BITLANE").is_some() {
        return st;
    }
    let auto = d.insts.len() == 1 && {
        let n = state_estimate(d);
        (crate::gate::BIG_STATE_BYTES..=crate::gate::HUGE_STATE_BYTES).contains(&n)
    };
    let pass_a = std::env::var_os("CARC_NO_BITLANE_A").is_none()
        && !traced
        && match wires {
            Wires::On => true,
            Wires::Off => false,
            Wires::Auto => auto,
        };
    let pass_c = std::env::var_os("CARC_NO_BITLANE_C").is_none()
        && !traced
        && match wires {
            Wires::On => true,
            Wires::Off => false,
            Wires::Auto => auto,
        };
    let pins = hier_pins(d);
    let Design { types, defs, .. } = d;
    for (di, def) in defs.iter_mut().enumerate() {
        if def.procs.len() < 4 || !def_ok(def) {
            continue;
        }
        let hier = &pins[di];
        let mut removed = vec![false; def.procs.len()];
        if pass_a {
            for _ in 0..4 {
                let n = fold_wires(types, def, hier, &mut removed, &mut st);
                if n == 0 {
                    break;
                }
            }
        }
        if pass_c {
            fold_seq_wires(types, def, hier, &mut removed, &mut st);
        }
        lanes(types, def, hier, &mut removed, &mut st);
        if removed.iter().any(|r| *r) {
            remove_procs(def, &removed);
        }
    }
    st
}

fn hier_vars(p: &Place, out: &mut Vec<(carc_ir::HierPath, usize)>) {
    match p {
        Place::Hier(path, v) => out.push((path.clone(), v.index())),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => hier_vars(b, out),
        Place::Concat(ps) => ps.iter().for_each(|p| hier_vars(p, out)),
        _ => {}
    }
}

/// Per definition, the variables some other instance names (`Place::Hier`, an aliased port):
/// they are observable. A path that does not resolve pins the variable number in every definition.
fn hier_pins(d: &Design) -> Vec<HashSet<usize>> {
    let mut pins: Vec<HashSet<usize>> = vec![HashSet::new(); d.defs.len()];
    let mut anywhere: HashSet<usize> = HashSet::new();
    // the paths each definition's bodies name
    let mut named: Vec<Vec<(carc_ir::HierPath, usize)>> = Vec::with_capacity(d.defs.len());
    for def in d.defs.iter() {
        let mut v = Vec::new();
        for body in def.bodies.iter() {
            for blk in body.blocks.iter() {
                for &o in &blk.ops {
                    carc_opt::util::op_places(&body.values[o].op, &mut |p| hier_vars(p, &mut v));
                }
                carc_opt::util::term_places(&blk.term, &mut |p| hier_vars(p, &mut v));
            }
        }
        for p in def.procs.iter() {
            if let Sensitivity::Explicit(e) = &p.sens {
                for t in &e.terms {
                    hier_vars(&t.place, &mut v);
                }
            }
        }
        v.sort_by(|a, b| (a.1, &a.0.steps).cmp(&(b.1, &b.0.steps)));
        v.dedup();
        named.push(v);
    }
    for (iid, inst) in d.insts.iter_enumerated() {
        for (path, v) in &named[inst.def.index()] {
            match carc_analyze::slots::resolve_path(d, iid, path) {
                Some(t) => {
                    pins[d.insts[t].def.index()].insert(*v);
                }
                None => {
                    anywhere.insert(*v);
                }
            }
        }
        for pb in &inst.ports {
            if let carc_ir::PortBinding::Alias { port, target } = pb {
                pins[inst.def.index()].insert(port.index());
                let from = inst.parent.unwrap_or(iid);
                match carc_analyze::slots::resolve_path(d, from, &target.path) {
                    Some(t) => {
                        pins[d.insts[t].def.index()].insert(target.var.index());
                    }
                    None => {
                        anywhere.insert(target.var.index());
                    }
                }
            }
        }
    }
    if !anywhere.is_empty() {
        for p in pins.iter_mut() {
            p.extend(anywhere.iter().copied());
        }
    }
    pins
}

/// A definition whose processes may be renumbered: no body names a process (`disable <block>`).
fn def_ok(def: &carc_ir::Definition) -> bool {
    !def.bodies.iter().any(|b| {
        b.blocks.iter().any(|blk| {
            matches!(&blk.term, Terminator::Disable(carc_ir::Target::Process(_)))
                || blk
                    .ops
                    .iter()
                    .any(|v| matches!(&b.values[*v].op, Op::Disable(carc_ir::Target::Process(_))))
        })
    })
}

fn remove_procs(def: &mut carc_ir::Definition, removed: &[bool]) {
    let mut newprocs: carc_ir::IndexVec<carc_ir::ProcId, Process> = carc_ir::IndexVec::new();
    let mut newid: Vec<Option<carc_ir::ProcId>> = vec![None; def.procs.len()];
    for (pid, p) in def.procs.iter_enumerated() {
        if !removed[pid.index()] {
            newid[pid.index()] = Some(newprocs.push(p.clone()));
        }
    }
    def.procs = newprocs;
    def.drives = def
        .drives
        .iter()
        .filter_map(|(p, s)| newid[p.index()].map(|n| (n, *s)))
        .collect();
}

fn pure_ok(op: &Op) -> bool {
    match op {
        Op::Read(p) => place_simple(p),
        Op::Const(_)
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
        | Op::Mux(..) => true,
        _ => false,
    }
}

fn place_simple(p: &Place) -> bool {
    match p {
        Place::Var(_) => true,
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_simple(b),
        _ => false,
    }
}

/// A continuous assignment that is a straight-line pure expression and one blocking store at the
/// end, nobody else shares its body, no drive strength. Returns the store.
fn simple_assign(
    def: &carc_ir::Definition,
    pid: usize,
    driven: &HashSet<usize>,
    shared: &[bool],
) -> Option<ValueId> {
    let p = &def.procs[carc_ir::ProcId::new(pid)];
    if p.kind != carc_ir::ProcKind::ContAssign
        || !matches!(p.sens, Sensitivity::Implicit)
        || driven.contains(&pid)
        || shared[p.body.index()]
    {
        return None;
    }
    let body = &def.bodies[p.body];
    if body.blocks.len() != 1 || !body.locals.is_empty() {
        return None;
    }
    let blk = &body.blocks[body.entry];
    if !matches!(blk.term, Terminator::Return(None)) {
        return None;
    }
    let (&last, init) = blk.ops.split_last()?;
    for &v in init {
        if !pure_ok(&body.values[v].op) {
            return None;
        }
    }
    let Op::Write {
        kind: WriteKind::Blocking,
        ..
    } = &body.values[last].op
    else {
        return None;
    };
    Some(last)
}

/// Which bodies are referenced by more than one process or by something else than a process.
fn shared_bodies(def: &carc_ir::Definition) -> Vec<bool> {
    let mut refs = vec![0u32; def.bodies.len()];
    for p in def.procs.iter() {
        refs[p.body.index()] += 1;
        if let Sensitivity::Explicit(e) = &p.sens {
            for t in &e.terms {
                if let Some(b) = t.iff {
                    refs[b.index()] += 2;
                }
            }
        }
    }
    for f in def.funcs.iter() {
        refs[f.body.index()] += 2;
    }
    for v in def.vars.iter() {
        if let Some(b) = v.init {
            refs[b.index()] += 2;
        }
    }
    for b in def.bodies.iter() {
        for blk in b.blocks.iter() {
            match &blk.term {
                Terminator::WaitCond { cond_body, .. } => refs[cond_body.index()] += 2,
                Terminator::Wait { event, .. } => {
                    for t in &event.terms {
                        if let Some(i) = t.iff {
                            refs[i.index()] += 2;
                        }
                    }
                }
                _ => {}
            }
            for &v in &blk.ops {
                if let Op::Agg { with: Some(w), .. } = &b.values[v].op {
                    refs[w.index()] += 2;
                }
            }
        }
    }
    refs.iter().map(|&r| r != 1).collect()
}

fn const_of(body: &Body, v: ValueId) -> Option<u64> {
    body.const_value(v)
}

/// A store `v[lsb +: w] = value` with a constant `lsb` (or the whole variable).
fn slice_store(
    types: &TypeTable,
    def: &carc_ir::Definition,
    body: &Body,
    st: ValueId,
) -> Option<(VarId, u64, u32, ValueId)> {
    let Op::Write { place, value, .. } = &body.values[st].op else {
        return None;
    };
    match place {
        Place::Var(v) => {
            let w = types.bits_info(def.vars[*v].ty)?.width;
            Some((*v, 0, w, *value))
        }
        Place::Slice(b, lsb, w, _) => {
            let Place::Var(v) = &**b else { return None };
            Some((*v, const_of(body, *lsb)?, *w, *value))
        }
        _ => None,
    }
}

/// Per-variable use index of a definition.
struct Uses {
    /// The variable is mentioned in a way the passes do not model.
    pinned: Vec<bool>,
    /// Whole-variable reads: (process, value) (process `usize::MAX`: a body no single process owns).
    reads: Vec<Vec<(usize, ValueId)>>,
    /// Constant-slice (or whole) stores by simple assignments: (process, store value).
    writes: Vec<Vec<(usize, ValueId)>>,
}

fn index_uses(
    types: &TypeTable,
    def: &carc_ir::Definition,
    hier: &HashSet<usize>,
    driven: &HashSet<usize>,
    shared: &[bool],
) -> Uses {
    let nv = def.vars.len();
    let mut u = Uses {
        pinned: vec![false; nv],
        reads: vec![Vec::new(); nv],
        writes: vec![Vec::new(); nv],
    };
    for &h in hier {
        if h < nv {
            u.pinned[h] = true;
        }
    }
    for (i, v) in def.vars.iter().enumerate() {
        if v.init.is_some() {
            u.pinned[i] = true;
        }
    }
    let mut owner: Vec<Option<usize>> = vec![None; def.bodies.len()];
    for (pid, p) in def.procs.iter_enumerated() {
        owner[p.body.index()] = Some(pid.index());
        if let Sensitivity::Explicit(e) = &p.sens {
            for t in &e.terms {
                carc_opt::util::place_vars(&t.place, &mut |v| u.pinned[v.index()] = true);
            }
        }
    }
    // the simple assignments, by body
    let mut simple: Vec<Option<ValueId>> = vec![None; def.bodies.len()];
    for (pid, p) in def.procs.iter_enumerated() {
        simple[p.body.index()] = simple_assign(def, pid.index(), driven, shared);
    }
    for (bi, body) in def.bodies.iter().enumerate() {
        let own = if shared[bi] { None } else { owner[bi] };
        let st = simple[bi];
        for blk in body.blocks.iter() {
            carc_opt::util::term_places(&blk.term, &mut |p| {
                carc_opt::util::place_vars(p, &mut |v| u.pinned[v.index()] = true)
            });
            for &v in &blk.ops {
                let op = &body.values[v].op;
                match op {
                    Op::Read(Place::Var(x)) => {
                        u.reads[x.index()].push((own.unwrap_or(usize::MAX), v));
                    }
                    Op::Write { .. } if st == Some(v) => match slice_store(types, def, body, v) {
                        Some((x, ..)) => u.writes[x.index()].push((own.expect("simple"), v)),
                        None => {
                            carc_opt::util::op_places(op, &mut |p| {
                                carc_opt::util::place_vars(p, &mut |x| u.pinned[x.index()] = true)
                            });
                        }
                    },
                    _ => {
                        carc_opt::util::op_places(op, &mut |p| {
                            carc_opt::util::place_vars(p, &mut |x| u.pinned[x.index()] = true)
                        });
                    }
                }
            }
        }
    }
    u
}

/// Width and four-stateness of a plain bit vector type (no view).
fn plain_bits(types: &TypeTable, ty: carc_ir::TypeId) -> Option<(u32, bool)> {
    match types.get(ty) {
        carc_ir::Type::Bits {
            width,
            four_state,
            view: None,
            ..
        } => Some((*width, *four_state)),
        _ => None,
    }
}

/// `CARC_NO_BITLANE_X=1` (at generation time) keeps the passes to two-state values, as before lane `v9-dcfast`.
fn four_state_ok() -> bool {
    std::env::var_os("CARC_NO_BITLANE_X").is_none()
}

/// `CARC_BITLANE_UNSAFE` (generation time, for the reducer that must fail): `xconst` merges lanes whose constants have unknown bits
/// (the merged constant keeps the value plane only), `twostate` types the merged lane words as two-state (the unknown plane is lost).
fn unsafe_mode() -> Option<String> {
    std::env::var("CARC_BITLANE_UNSAFE").ok()
}

/// A net whose value is its only driver's value (`wire`, `tri`, `uwire` with a single continuous
/// driver) or a variable: the kinds pass A may substitute in four-state designs. `wand`, `wor`,
/// `tri0`, `tri1`, `trireg` and the supplies change what a reader sees (LRM 6.6).
fn plain_kind(k: &VarKind) -> bool {
    match k {
        VarKind::Variable { .. } => true,
        VarKind::Net { kind, resolution } => {
            matches!(
                kind,
                carc_ir::NetKind::Wire | carc_ir::NetKind::Tri | carc_ir::NetKind::Uwire
            ) && matches!(resolution, carc_ir::Resolution::Wire)
        }
        _ => false,
    }
}

fn reads_of(body: &Body, upto: ValueId) -> Vec<VarId> {
    // every variable the ops of `body` read (the store `upto` and what it writes excluded)
    let mut out = Vec::new();
    for blk in body.blocks.iter() {
        for &v in &blk.ops {
            if v == upto {
                continue;
            }
            if let Op::Read(p) = &body.values[v].op {
                carc_opt::util::place_vars(p, &mut |x| out.push(x));
            }
        }
    }
    out
}

/// Most slices of one wire that pass A clones into its reader.
const MAX_PARTS: usize = 256;

/// The ops before the store are reads, constants and selects only (no arithmetic).
fn selects_only(body: &Body, store: ValueId) -> bool {
    let blk = &body.blocks[body.entry];
    blk.ops.iter().all(|&v| {
        v == store
            || matches!(
                &body.values[v].op,
                Op::Read(_)
                    | Op::Const(_)
                    | Op::Extract { .. }
                    | Op::Concat(_)
                    | Op::Replicate(..)
                    | Op::ZExt(_)
                    | Op::Trunc(_)
                    | Op::Cast(_)
            )
    })
}

/// Pass A. Returns the number of wires substituted.
fn fold_wires(
    types: &mut TypeTable,
    def: &mut carc_ir::Definition,
    hier: &HashSet<usize>,
    removed: &mut [bool],
    st: &mut Stats,
) -> usize {
    let driven: HashSet<usize> = def.drives.iter().map(|(p, _)| p.index()).collect();
    let shared = shared_bodies(def);
    let u = index_uses(types, def, hier, &driven, &shared);
    let comp = scc(def, removed);
    // candidates
    struct Cand {
        g: VarId,
        reader: usize,
        read: ValueId,
        drivers: Vec<(usize, ValueId, u64, u32, ValueId)>,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let log = std::env::var_os("CARC_BITLANE_LOG").is_some();
    let mut why: BTreeMap<&'static str, usize> = BTreeMap::new();
    macro_rules! no {
        ($r:expr) => {{
            if log {
                *why.entry($r).or_default() += 1;
            }
            continue;
        }};
    }
    for (g, var) in def.vars.iter_enumerated() {
        let i = g.index();
        if u.writes[i].is_empty() {
            continue;
        }
        if u.pinned[i] {
            no!("pinned")
        }
        if u.reads[i].len() != 1 {
            no!("reads != 1")
        }
        if !matches!(var.kind, VarKind::Net { .. } | VarKind::Variable { .. })
            || var.attrs.public
            || var.attrs.forceable
            || var.attrs.proc_tri
            || var.attrs.public_rd
        {
            no!("kind/attrs")
        }
        let Some((gw, gfour)) = plain_bits(types, var.ty) else {
            no!("type")
        };
        if gfour && (!four_state_ok() || !plain_kind(&var.kind)) {
            no!("four-state kind")
        }
        // a four-state wire wider than the native planes (`MAX_FOUR_WIRE`) is read through heap `BitVec`s once it is folded into
        // its reader (a concatenation of wide parts and an indexed select of it: Vortex's `u0_1972_s`, +15 % instructions); kept as a
        // wire its parts are plane stores and the reader selects from the planes
        if gfour && gw > MAX_FOUR_WIRE && std::env::var_os("CARC_BITLANE_WIDE_X").is_none() {
            no!("wide four-state wire")
        }
        let (reader, read) = u.reads[i][0];
        if reader == usize::MAX || removed[reader] {
            no!("reader shared/removed")
        }
        let Some(rst) = simple_assign(def, reader, &driven, &shared) else {
            no!("reader not simple")
        };
        // drivers: disjoint slices that cover the variable
        let mut ds: Vec<(usize, ValueId, u64, u32, ValueId)> = Vec::new();
        let mut ok = true;
        for &(p, w) in &u.writes[i] {
            if removed[p] || p == reader {
                ok = false;
                break;
            }
            let body = &def.bodies[def.procs[carc_ir::ProcId::new(p)].body];
            let Some((x, lsb, w_, val)) = slice_store(types, def, body, w) else {
                ok = false;
                break;
            };
            debug_assert_eq!(x, g);
            // a slice of the wire written from selects and constants only: nothing is computed twice
            if !matches!(
                &body.values[w].op,
                Op::Write {
                    place: Place::Slice(..),
                    ..
                }
            ) || !selects_only(body, w)
                || u.writes[i].len() > MAX_PARTS
            {
                ok = false;
                break;
            }
            // the value must have the slice's width and the wire's four-stateness
            if types
                .bits_info(body.values[val].ty)
                .map(|b| (b.width, b.four_state))
                != Some((w_, gfour))
            {
                ok = false;
                break;
            }
            ds.push((p, w, lsb, w_, val));
        }
        if !ok {
            no!("driver shape")
        }
        ds.sort_by_key(|d| d.2);
        let mut at = 0u64;
        for d in &ds {
            if d.2 != at {
                ok = false;
                break;
            }
            at += u64::from(d.3);
        }
        if !ok || at != u64::from(gw) {
            no!("coverage")
        }
        // the reader writes nothing the drivers read, the drivers do not read the wire
        let rb = &def.bodies[def.procs[carc_ir::ProcId::new(reader)].body];
        let Some((rd, ..)) = slice_store(types, def, rb, rst) else {
            no!("reader store")
        };
        // a wire that feeds a variable on a cycle (a tree kept in one vector) keeps its cutoff
        if comp[rd.index()] == u32::MAX || hier.contains(&rd.index()) {
            no!("reader destination on a cycle")
        }
        let mut bad = false;
        for d in &ds {
            let body = &def.bodies[def.procs[carc_ir::ProcId::new(d.0)].body];
            let rs = reads_of(body, d.1);
            if rs.contains(&g) || rs.contains(&rd) {
                bad = true;
                break;
            }
        }
        if bad || ds.iter().any(|d| d.0 == reader) {
            no!("alias")
        }
        cands.push(Cand {
            g,
            reader,
            read,
            drivers: ds,
        });
    }
    if log {
        eprintln!("bitlane A: {} candidates, rejected {:?}", cands.len(), why);
    }
    // apply: one candidate per reader and per driver in a round
    let mut touched: HashSet<usize> = HashSet::new();
    let mut done = 0usize;
    for c in cands {
        if touched.contains(&c.reader) || c.drivers.iter().any(|d| touched.contains(&d.0)) {
            continue;
        }
        touched.insert(c.reader);
        for d in &c.drivers {
            touched.insert(d.0);
        }
        if std::env::var_os("CARC_BITLANE_NAMES").is_some() {
            let rb0 = &def.bodies[def.procs[carc_ir::ProcId::new(c.reader)].body];
            let dn = rb0.blocks[rb0.entry]
                .ops
                .iter()
                .find_map(|&v| match &rb0.values[v].op {
                    Op::Write { place, .. } => {
                        let mut n = String::new();
                        carc_opt::util::place_vars(place, &mut |x| {
                            n = def.vars[x].name.as_str().to_string()
                        });
                        Some(n)
                    }
                    _ => None,
                })
                .unwrap_or_default();
            eprintln!(
                "bitlane wire {} ({} parts) -> {}",
                def.vars[c.g].name.as_str(),
                c.drivers.len(),
                dn
            );
        }
        // the cloned parts, MSB first
        let rbid = def.procs[carc_ir::ProcId::new(c.reader)].body;
        let mut parts: Vec<(ValueId, u32)> = Vec::new();
        let mut new_ops: Vec<ValueId> = Vec::new();
        let mut rbody = std::mem::replace(
            &mut def.bodies[rbid],
            Body {
                blocks: Default::default(),
                values: Default::default(),
                locals: Default::default(),
                entry: carc_ir::BlockId::new(0),
                params: Vec::new(),
                time_unit: None,
                no_time0: false,
            },
        );
        for d in c.drivers.iter().rev() {
            let wb = &def.bodies[def.procs[carc_ir::ProcId::new(d.0)].body];
            let mut map: HashMap<ValueId, ValueId> = HashMap::new();
            let blk = &wb.blocks[wb.entry];
            let (_, init) = blk.ops.split_last().expect("store");
            for &v in init {
                let vd = &wb.values[v];
                let mut op = vd.op.clone();
                op.operands_mut(&mut |o| *o = map[o]);
                let nv = rbody.values.push(ValueDef {
                    ty: vd.ty,
                    op,
                    loc: vd.loc,
                });
                new_ops.push(nv);
                map.insert(v, nv);
            }
            parts.push((map[&d.4], d.3));
        }
        let ty = rbody.values[c.read].ty;
        // where the read sits and who uses it
        let blk0 = rbody.entry;
        let pos = rbody.blocks[blk0]
            .ops
            .iter()
            .position(|&v| v == c.read)
            .expect("read in block");
        let mut users: Vec<ValueId> = Vec::new();
        for &v in &rbody.blocks[blk0].ops {
            rbody.values[v].op.operands(&mut |o| {
                if o == c.read {
                    users.push(v)
                }
            });
        }
        // the chain mixes the parts' values with the reduction's own type: they must agree in four-stateness
        let gfour = plain_bits(types, def.vars[c.g].ty).is_some_and(|(_, f)| f);
        let reduce = match users.as_slice() {
            [one] => match rbody.values[*one].op {
                Op::Un(op @ (UnOp::RedOr | UnOp::RedAnd | UnOp::RedXor), a)
                    if a == c.read
                        && plain_bits(types, rbody.values[*one].ty)
                            .is_some_and(|(_, f)| f == gfour) =>
                {
                    Some((*one, op))
                }
                _ => None,
            },
            _ => None,
        };
        let mut ops = std::mem::take(&mut rbody.blocks[blk0].ops);
        if let Some((user, rop)) = reduce {
            // |{a, b, c} = |a | |b | |c: the read leaves, the reduction becomes a chain
            let uty = rbody.values[user].ty;
            let bin = match rop {
                UnOp::RedOr => BinOp::Or,
                UnOp::RedAnd => BinOp::And,
                _ => BinOp::Xor,
            };
            let loc = rbody.values[user].loc;
            let mut terms: Vec<ValueId> = Vec::new();
            let mut chain: Vec<ValueId> = Vec::new();
            for &(p, w) in &parts {
                if w == 1 {
                    terms.push(p);
                } else {
                    let r = rbody.values.push(ValueDef {
                        ty: uty,
                        op: Op::Un(rop, p),
                        loc,
                    });
                    chain.push(r);
                    terms.push(r);
                }
            }
            let mut acc = terms[0];
            for (i, &t) in terms.iter().enumerate().skip(1) {
                if i + 1 == terms.len() {
                    rbody.values[user].op = Op::Bin(bin, acc, t);
                } else {
                    let x = rbody.values.push(ValueDef {
                        ty: uty,
                        op: Op::Bin(bin, acc, t),
                        loc,
                    });
                    chain.push(x);
                    acc = x;
                }
            }
            if terms.len() == 1 {
                rbody.values[user].op = Op::Cast(terms[0]);
            }
            let mut out: Vec<ValueId> = Vec::with_capacity(ops.len() + new_ops.len() + chain.len());
            for (i, &v) in ops.iter().enumerate() {
                if i == pos {
                    out.extend(new_ops.iter().copied());
                    continue; // the read itself leaves
                }
                if v == user {
                    out.extend(chain.iter().copied());
                }
                out.push(v);
            }
            ops = out;
        } else {
            let parts_v: Vec<ValueId> = parts.iter().map(|p| p.0).collect();
            rbody.values[c.read].op = if parts_v.len() == 1 {
                Op::Cast(parts_v[0])
            } else {
                Op::Concat(parts_v)
            };
            let _ = ty;
            let mut out: Vec<ValueId> = Vec::with_capacity(ops.len() + new_ops.len());
            for (i, &v) in ops.iter().enumerate() {
                if i == pos {
                    out.extend(new_ops.iter().copied());
                }
                out.push(v);
            }
            ops = out;
        }
        rbody.blocks[blk0].ops = ops;
        carc_opt::util::compact_values(&mut rbody);
        def.bodies[rbid] = rbody;
        for d in &c.drivers {
            removed[d.0] = true;
            st.wire_procs += 1;
        }
        st.wires += 1;
        done += 1;
        let _ = c.g;
    }
    done
}

/// Fewest parts of a wire that pass C moves into its clocked reader (`CARC_SEQWIRE_MIN`).
const MIN_SEQ_PARTS: usize = 8;

/// Does the process run combinationally (a continuous assignment, `always_comb`/`always_latch`, `always @*`)?
fn comb_like(p: &Process) -> bool {
    match p.kind {
        carc_ir::ProcKind::ContAssign
        | carc_ir::ProcKind::AlwaysComb
        | carc_ir::ProcKind::AlwaysLatch => true,
        carc_ir::ProcKind::Always => matches!(p.sens, Sensitivity::Implicit),
        _ => false,
    }
}

/// Pass C (see the module doc). Returns the number of wires moved.
fn fold_seq_wires(
    types: &mut TypeTable,
    def: &mut carc_ir::Definition,
    hier: &HashSet<usize>,
    removed: &mut [bool],
    st: &mut Stats,
) -> usize {
    let min_parts: usize = std::env::var("CARC_SEQWIRE_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(MIN_SEQ_PARTS);
    let driven: HashSet<usize> = def.drives.iter().map(|(p, _)| p.index()).collect();
    let shared = shared_bodies(def);
    let u = index_uses(types, def, hier, &driven, &shared);
    // the variables something other than a continuous assignment, a combinational process or a non-blocking write may change:
    // a blocking write (or a call, a task) of a clocked, initial or shared body
    let mut owner: Vec<Option<usize>> = vec![None; def.bodies.len()];
    for (pid, p) in def.procs.iter_enumerated() {
        owner[p.body.index()] = Some(pid.index());
    }
    let mut blocked: HashSet<usize> = HashSet::new();
    for (bi, body) in def.bodies.iter().enumerate() {
        let comb = !shared[bi]
            && owner[bi].is_some_and(|p| comb_like(&def.procs[carc_ir::ProcId::new(p)]));
        if comb {
            continue;
        }
        for blk in body.blocks.iter() {
            for &v in &blk.ops {
                let op = &body.values[v].op;
                match op {
                    Op::Read(_) => {}
                    Op::Write {
                        kind: WriteKind::NonBlocking { delay: None },
                        ..
                    } => {}
                    _ => carc_opt::util::op_places(op, &mut |p| {
                        carc_opt::util::place_vars(p, &mut |x| {
                            blocked.insert(x.index());
                        })
                    }),
                }
            }
        }
    }
    struct Cand {
        g: VarId,
        reader: usize,
        read: ValueId,
        drivers: Vec<(usize, ValueId, u64, u32, ValueId)>,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (g, var) in def.vars.iter_enumerated() {
        let i = g.index();
        if u.writes[i].len() < min_parts
            || u.writes[i].len() > MAX_PARTS
            || u.pinned[i]
            || u.reads[i].len() != 1
            || !matches!(var.kind, VarKind::Net { .. } | VarKind::Variable { .. })
            || var.attrs.public
            || var.attrs.forceable
            || var.attrs.proc_tri
            || var.attrs.public_rd
        {
            continue;
        }
        let Some((gw, gfour)) = plain_bits(types, var.ty) else {
            continue;
        };
        if gfour && (!four_state_ok() || !plain_kind(&var.kind)) {
            continue;
        }
        let (reader, read) = u.reads[i][0];
        if reader == usize::MAX || removed[reader] {
            continue;
        }
        let rp = &def.procs[carc_ir::ProcId::new(reader)];
        let clocked = matches!(
            rp.kind,
            carc_ir::ProcKind::Always | carc_ir::ProcKind::AlwaysFF
        ) && matches!(&rp.sens, Sensitivity::Explicit(e) if e.terms.iter().any(|t| t.edge != carc_ir::Edge::Change));
        let rb = &def.bodies[rp.body];
        if !clocked || shared[rp.body.index()] || rb.may_suspend() || !rb.params.is_empty() {
            continue;
        }
        if !matches!(&rb.values[read].op, Op::Read(Place::Var(x)) if *x == g) {
            continue;
        }
        // the drivers: disjoint constant slices that cover the wire, each a pure expression
        let mut ds: Vec<(usize, ValueId, u64, u32, ValueId)> = Vec::new();
        let mut ok = true;
        let mut srcs: HashSet<usize> = HashSet::new();
        for &(p, w) in &u.writes[i] {
            if removed[p] || p == reader {
                ok = false;
                break;
            }
            let body = &def.bodies[def.procs[carc_ir::ProcId::new(p)].body];
            let Some((x, lsb, w_, val)) = slice_store(types, def, body, w) else {
                ok = false;
                break;
            };
            debug_assert_eq!(x, g);
            let blk = &body.blocks[body.entry];
            if !matches!(
                &body.values[w].op,
                Op::Write {
                    place: Place::Slice(..),
                    ..
                }
            ) || !blk
                .ops
                .iter()
                .all(|&v| v == w || pure_ok(&body.values[v].op))
                || types
                    .bits_info(body.values[val].ty)
                    .map(|b| (b.width, b.four_state))
                    != Some((w_, gfour))
            {
                ok = false;
                break;
            }
            for &v in &blk.ops {
                if let Op::Read(pl) = &body.values[v].op {
                    carc_opt::util::place_vars(pl, &mut |y| {
                        srcs.insert(y.index());
                    });
                }
            }
            ds.push((p, w, lsb, w_, val));
        }
        if !ok {
            continue;
        }
        ds.sort_by_key(|d| d.2);
        let mut at = 0u64;
        for d in &ds {
            if d.2 != at {
                ok = false;
                break;
            }
            at += u64::from(d.3);
        }
        if !ok || at != u64::from(gw) {
            continue;
        }
        // the sources: not the wire, nothing a clocked / initial process or a call may change
        if srcs.contains(&i) || srcs.iter().any(|x| blocked.contains(x) || hier.contains(x)) {
            continue;
        }
        cands.push(Cand {
            g,
            reader,
            read,
            drivers: ds,
        });
    }
    let mut touched: HashSet<usize> = HashSet::new();
    let mut done = 0usize;
    for c in cands {
        if touched.contains(&c.reader) || c.drivers.iter().any(|d| touched.contains(&d.0)) {
            continue;
        }
        touched.insert(c.reader);
        for d in &c.drivers {
            touched.insert(d.0);
        }
        if std::env::var_os("CARC_BITLANE_NAMES").is_some() {
            eprintln!(
                "bitlane C: wire {} ({} parts) computed in its clocked reader",
                def.vars[c.g].name.as_str(),
                c.drivers.len()
            );
        }
        let rbid = def.procs[carc_ir::ProcId::new(c.reader)].body;
        let mut rbody = std::mem::replace(
            &mut def.bodies[rbid],
            Body {
                blocks: Default::default(),
                values: Default::default(),
                locals: Default::default(),
                entry: carc_ir::BlockId::new(0),
                params: Vec::new(),
                time_unit: None,
                no_time0: false,
            },
        );
        // where the read sits
        let Some((bk, pos)) = rbody
            .blocks
            .iter_enumerated()
            .find_map(|(b, blk)| blk.ops.iter().position(|&v| v == c.read).map(|p| (b, p)))
        else {
            def.bodies[rbid] = rbody;
            continue;
        };
        let mut parts: Vec<ValueId> = Vec::new();
        let mut new_ops: Vec<ValueId> = Vec::new();
        for d in c.drivers.iter().rev() {
            let wb = &def.bodies[def.procs[carc_ir::ProcId::new(d.0)].body];
            let mut map: HashMap<ValueId, ValueId> = HashMap::new();
            let blk = &wb.blocks[wb.entry];
            let (_, init) = blk.ops.split_last().expect("store");
            for &v in init {
                let vd = &wb.values[v];
                let mut op = vd.op.clone();
                op.operands_mut(&mut |o| *o = map[o]);
                let nv = rbody.values.push(ValueDef {
                    ty: vd.ty,
                    op,
                    loc: vd.loc,
                });
                new_ops.push(nv);
                map.insert(v, nv);
            }
            parts.push(map[&d.4]);
        }
        rbody.values[c.read].op = if parts.len() == 1 {
            Op::Cast(parts[0])
        } else {
            Op::Concat(parts)
        };
        let ops = std::mem::take(&mut rbody.blocks[bk].ops);
        let mut out: Vec<ValueId> = Vec::with_capacity(ops.len() + new_ops.len());
        for (i, &v) in ops.iter().enumerate() {
            if i == pos {
                out.extend(new_ops.iter().copied());
            }
            out.push(v);
        }
        rbody.blocks[bk].ops = out;
        carc_opt::util::compact_values(&mut rbody);
        def.bodies[rbid] = rbody;
        for d in &c.drivers {
            removed[d.0] = true;
            st.seq_procs += 1;
        }
        st.seq_wires += 1;
        done += 1;
    }
    done
}

// ---------------------------------------------------------------------------------------------
// pass B

/// One lane process, normalised.
struct Lane {
    pid: usize,
    dst: VarId,
    dlsb: u64,
    w: u32,
    sig: String,
    /// Offsets of the selects, in expression order.
    offs: Vec<u64>,
    /// The select (index in `offs`) must not advance (a multiplexer condition).
    fixed: Vec<bool>,
    /// The variables the expression reads.
    leaves: Vec<VarId>,
}

/// Width of a plain bit-vector value and whether it is four-state (two-state only with `CARC_NO_BITLANE_X=1`).
fn lane_w(types: &TypeTable, body: &Body, v: ValueId) -> Option<(u32, bool)> {
    let i = types.bits_info(body.values[v].ty)?;
    (!i.four_state || four_state_ok()).then_some((i.width, i.four_state))
}

/// What `ser` expects of a value: the lane width, whether it is the one-bit condition of a multiplexer, and the kind of values
/// (all two-state or all four-state) of the whole expression.
#[derive(Clone, Copy)]
struct Shape {
    w: u32,
    cond: bool,
    four: bool,
}

fn ser(
    types: &TypeTable,
    body: &Body,
    v: ValueId,
    sh: Shape,
    l: &mut (String, Vec<u64>, Vec<bool>, Vec<VarId>),
    depth: u32,
) -> Option<()> {
    let Shape { w, cond, four } = sh;
    use std::fmt::Write as _;
    if depth > 24 {
        return None;
    }
    let want = if cond { 1 } else { w };
    // the whole expression is of one kind: all two-state or all four-state
    if lane_w(types, body, v)? != (want, four) {
        // a whole-variable read of the lane width is checked below, everything else must match
        return None;
    }
    match &body.values[v].op {
        Op::Const(Const::Bits(c))
            if !c.has_unknown() || unsafe_mode().as_deref() == Some("xconst") =>
        {
            let _ = write!(l.0, "C{}:{:?}", c.width, c.value);
            Some(())
        }
        Op::Extract { value, lsb, width } if *width == want => {
            let Op::Read(Place::Var(x)) = &body.values[*value].op else {
                return None;
            };
            let off = const_of(body, *lsb)?;
            let _ = write!(l.0, "L{}", x.index());
            l.1.push(off);
            l.2.push(cond);
            l.3.push(*x);
            Some(())
        }
        Op::Read(Place::Var(x)) => {
            // a whole variable of the lane width: the same bits in every lane
            let _ = write!(l.0, "R{}", x.index());
            l.1.push(0);
            l.2.push(true);
            l.3.push(*x);
            Some(())
        }
        Op::Un(UnOp::Not, a) if !cond => {
            l.0.push_str("N(");
            ser(types, body, *a, Shape { cond: false, ..sh }, l, depth + 1)?;
            l.0.push(')');
            Some(())
        }
        Op::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Xnor), a, b) if !cond => {
            let _ = write!(l.0, "B{}(", op.name());
            ser(types, body, *a, Shape { cond: false, ..sh }, l, depth + 1)?;
            l.0.push(',');
            ser(types, body, *b, Shape { cond: false, ..sh }, l, depth + 1)?;
            l.0.push(')');
            Some(())
        }
        Op::Mux(c, a, b) if !cond => {
            l.0.push_str("M(");
            ser(types, body, *c, Shape { cond: true, ..sh }, l, depth + 1)?;
            l.0.push(',');
            ser(types, body, *a, Shape { cond: false, ..sh }, l, depth + 1)?;
            l.0.push(',');
            ser(types, body, *b, Shape { cond: false, ..sh }, l, depth + 1)?;
            l.0.push(')');
            Some(())
        }
        _ => None,
    }
}

fn lane_of(
    types: &TypeTable,
    def: &carc_ir::Definition,
    pid: usize,
    store: ValueId,
) -> Option<Lane> {
    let body = &def.bodies[def.procs[carc_ir::ProcId::new(pid)].body];
    let Op::Write {
        place: Place::Slice(b, lsb, w, _),
        value,
        ..
    } = &body.values[store].op
    else {
        return None;
    };
    let Place::Var(dst) = &**b else { return None };
    let dlsb = const_of(body, *lsb)?;
    let w = *w;
    let mut l = (String::new(), Vec::new(), Vec::new(), Vec::new());
    let (_, four) = lane_w(types, body, *value)?;
    l.0.push(if four { 'F' } else { 'T' });
    ser(
        types,
        body,
        *value,
        Shape {
            w,
            cond: false,
            four,
        },
        &mut l,
        0,
    )?;
    if l.3.contains(dst) || l.1.is_empty() {
        return None;
    }
    Some(Lane {
        pid,
        dst: *dst,
        dlsb,
        w,
        sig: l.0,
        offs: l.1,
        fixed: l.2,
        leaves: l.3,
    })
}

struct Emit<'a> {
    types: &'a mut TypeTable,
    body: &'a mut Body,
    src: &'a Body,
    n: u32,
    w: u32,
    /// The merged expression is four-state.
    four: bool,
    delta: &'a [i64],
    offs0: &'a [u64],
    k: usize,
    ops: Vec<ValueId>,
    reads: HashMap<usize, ValueId>,
}

impl Emit<'_> {
    fn push(&mut self, ty: carc_ir::TypeId, op: Op, loc: carc_ir::SrcLoc) -> ValueId {
        let v = self.body.values.push(ValueDef { ty, op, loc });
        self.ops.push(v);
        v
    }
    fn konst(&mut self, like: carc_ir::TypeId, val: u64, loc: carc_ir::SrcLoc) -> ValueId {
        let info = self.types.bits_info(like).expect("bits");
        let mut c = ConstBits::from_u64(info.width, val);
        c.signed = info.signed;
        self.push(like, Op::Const(Const::Bits(c)), loc)
    }
    fn expr(&mut self, v: ValueId, cond: bool) -> ValueId {
        let src = self.src;
        let vd = &src.values[v];
        let loc = vd.loc;
        let big = self.types.bits(self.n * self.w, false, self.four);
        match &vd.op {
            Op::Const(Const::Bits(c)) => {
                if cond {
                    return self.push(vd.ty, vd.op.clone(), loc);
                }
                let mut r = ConstBits::zero(self.n * self.w);
                for i in 0..self.n * self.w {
                    let sb = i % self.w;
                    if (c.value[(sb / 64) as usize] >> (sb % 64)) & 1 == 1 {
                        r.value[(i / 64) as usize] |= 1u64 << (i % 64);
                    }
                }
                self.push(big, Op::Const(Const::Bits(r)), loc)
            }
            Op::Extract { value, lsb, width } => {
                let Op::Read(Place::Var(x)) = &src.values[*value].op else {
                    unreachable!("checked")
                };
                let k = self.k;
                self.k += 1;
                let off = self.offs0[k];
                let rd = match self.reads.get(&x.index()) {
                    Some(r) => *r,
                    None => {
                        let r = self.push(
                            src.values[*value].ty,
                            Op::Read(Place::Var(*x)),
                            src.values[*value].loc,
                        );
                        self.reads.insert(x.index(), r);
                        r
                    }
                };
                let lty = src.values[*lsb].ty;
                let lc = self.konst(lty, off, loc);
                if self.delta[k] != 0 {
                    self.push(
                        big,
                        Op::Extract {
                            value: rd,
                            lsb: lc,
                            width: self.n * self.w,
                        },
                        loc,
                    )
                } else {
                    let one = self.push(
                        vd.ty,
                        Op::Extract {
                            value: rd,
                            lsb: lc,
                            width: *width,
                        },
                        loc,
                    );
                    if cond {
                        one
                    } else {
                        self.push(big, Op::Replicate(one, self.n), loc)
                    }
                }
            }
            Op::Read(Place::Var(x)) => {
                self.k += 1;
                let r = self.push(vd.ty, Op::Read(Place::Var(*x)), loc);
                if cond {
                    r
                } else {
                    self.push(big, Op::Replicate(r, self.n), loc)
                }
            }
            Op::Un(UnOp::Not, a) => {
                let a = self.expr(*a, false);
                self.push(big, Op::Un(UnOp::Not, a), loc)
            }
            Op::Bin(op, a, b) => {
                let a = self.expr(*a, false);
                let b = self.expr(*b, false);
                self.push(big, Op::Bin(*op, a, b), loc)
            }
            Op::Mux(c, a, b) => {
                let c = self.expr(*c, true);
                let a = self.expr(*a, false);
                let b = self.expr(*b, false);
                self.push(big, Op::Mux(c, a, b), loc)
            }
            _ => unreachable!("checked by ser"),
        }
    }
}

/// Strongly connected components of the combinational dependence graph on variables (an edge
/// from every variable a process reads to every variable it writes; processes that wait for an
/// edge are sequential and add none). Returns the component of each variable.
fn scc(def: &carc_ir::Definition, removed: &[bool]) -> Vec<u32> {
    let nv = def.vars.len();
    let np = def.procs.len();
    let n = nv + np;
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (pid, p) in def.procs.iter_enumerated() {
        if removed[pid.index()] {
            continue;
        }
        let comb = match p.kind {
            carc_ir::ProcKind::ContAssign
            | carc_ir::ProcKind::AlwaysComb
            | carc_ir::ProcKind::AlwaysLatch => true,
            carc_ir::ProcKind::Always => match &p.sens {
                Sensitivity::Implicit => true,
                Sensitivity::Explicit(e) => e
                    .terms
                    .iter()
                    .any(|t| !matches!(t.edge, carc_ir::Edge::Pos | carc_ir::Edge::Neg)),
                Sensitivity::None => false,
            },
            _ => false,
        };
        if !comb {
            continue;
        }
        let pn = (nv + pid.index()) as u32;
        let body = &def.bodies[p.body];
        for blk in body.blocks.iter() {
            for &v in &blk.ops {
                let op = &body.values[v].op;
                match op {
                    Op::Read(pl) => {
                        carc_opt::util::place_vars(pl, &mut |x| adj[x.index()].push(pn))
                    }
                    Op::Write { place, .. } => carc_opt::util::place_vars(place, &mut |x| {
                        adj[pn as usize].push(x.index() as u32)
                    }),
                    _ => carc_opt::util::op_places(op, &mut |pl| {
                        carc_opt::util::place_vars(pl, &mut |x| {
                            adj[x.index()].push(pn);
                            adj[pn as usize].push(x.index() as u32);
                        })
                    }),
                }
            }
        }
    }
    // iterative Tarjan
    let mut index = vec![u32::MAX; n];
    let mut low = vec![0u32; n];
    let mut on = vec![false; n];
    let mut comp = vec![u32::MAX; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut next = 0u32;
    let mut ncomp = 0u32;
    for root in 0..n {
        if index[root] != u32::MAX {
            continue;
        }
        let mut call: Vec<(u32, usize)> = vec![(root as u32, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root as u32);
        on[root] = true;
        while let Some(&mut (v, ref mut k)) = call.last_mut() {
            let vi = v as usize;
            if *k < adj[vi].len() {
                let w = adj[vi][*k] as usize;
                *k += 1;
                if index[w] == u32::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w as u32);
                    on[w] = true;
                    call.push((w as u32, 0));
                } else if on[w] {
                    low[vi] = low[vi].min(index[w]);
                }
            } else {
                if low[vi] == index[vi] {
                    loop {
                        let w = stack.pop().expect("stack") as usize;
                        on[w] = false;
                        comp[w] = ncomp;
                        if w == vi {
                            break;
                        }
                    }
                    ncomp += 1;
                }
                call.pop();
                if let Some(&(u, _)) = call.last() {
                    let ui = u as usize;
                    low[ui] = low[ui].min(low[vi]);
                }
            }
        }
    }
    // a variable on a cycle (a tree stored in one vector: bits of it are read by the processes that
    // write other bits of it) gets the component `u32::MAX - 1`, so no two such variables compare equal
    // to a variable off every cycle; the caller treats it as "do not merge"
    let mut size = vec![0u32; ncomp as usize];
    for c in comp.iter() {
        size[*c as usize] += 1;
    }
    let mut out: Vec<u32> = comp[..nv].to_vec();
    for v in 0..nv {
        if size[comp[v] as usize] > 1 {
            out[v] = u32::MAX;
        }
    }
    out
}

/// Pass B on one definition.
fn lanes(
    types: &mut TypeTable,
    def: &mut carc_ir::Definition,
    hier: &HashSet<usize>,
    removed: &mut [bool],
    st: &mut Stats,
) {
    let comp = scc(def, removed);
    let driven: HashSet<usize> = def.drives.iter().map(|(p, _)| p.index()).collect();
    let shared = shared_bodies(def);
    // normalise every simple assignment into a lane
    let mut groups: BTreeMap<(usize, u32, String), Vec<Lane>> = BTreeMap::new();
    for (pid, &gone) in removed.iter().enumerate() {
        if gone {
            continue;
        }
        let Some(store) = simple_assign(def, pid, &driven, &shared) else {
            continue;
        };
        let Some(l) = lane_of(types, def, pid, store) else {
            continue;
        };
        // a lane whose sources depend on its destination (a loop through other processes, or
        // through another instance) would become one process that is its own cone
        let d = l.dst.index();
        if hier.contains(&d)
            || comp[d] == u32::MAX
            || l.leaves
                .iter()
                .any(|x| hier.contains(&x.index()) || comp[x.index()] == u32::MAX)
        {
            continue;
        }
        groups
            .entry((l.dst.index(), l.w, l.sig.clone()))
            .or_default()
            .push(l);
    }
    let mut gs: Vec<Vec<Lane>> = groups.into_values().filter(|g| g.len() >= 2).collect();
    // the runs to merge: (group, first lane, one past the last, per-select advance)
    let mut plan: Vec<(usize, usize, usize, Vec<i64>)> = Vec::new();
    for (gi, g) in gs.iter_mut().enumerate() {
        g.sort_by_key(|l| l.dlsb);
        let mut i = 0;
        while i < g.len() {
            // a run starting at `i`
            let w = u64::from(g[i].w);
            let mut j = i + 1;
            let mut delta: Vec<i64> = Vec::new();
            if j < g.len() && g[j].dlsb == g[i].dlsb + w {
                let ok = g[i]
                    .offs
                    .iter()
                    .zip(g[j].offs.iter())
                    .zip(g[i].fixed.iter())
                    .all(|((a, b), fx)| {
                        let d = *b as i64 - *a as i64;
                        d == 0 || (d == w as i64 && !*fx)
                    });
                if ok {
                    delta = g[i]
                        .offs
                        .iter()
                        .zip(g[j].offs.iter())
                        .map(|(a, b)| *b as i64 - *a as i64)
                        .collect();
                }
            }
            if delta.is_empty() || delta.iter().all(|d| *d == 0) {
                i += 1;
                continue;
            }
            while j < g.len()
                && g[j].dlsb == g[j - 1].dlsb + w
                && g[j]
                    .offs
                    .iter()
                    .zip(g[j - 1].offs.iter())
                    .zip(delta.iter())
                    .all(|((b, a), d)| *b as i64 - *a as i64 == *d)
                && (j - i + 1) as u64 * w <= u64::from(MAX_WORD)
            {
                j += 1;
            }
            let n = j - i;
            // a lane that is itself wide, or a word that leaves the native 128 bits with few lanes,
            // is not a gain as one wide operation (a cost bound; not what slowed VeeR down)
            let nw = (n as u64) * w;
            if w > MAX_LANE || (nw > 128 && n < MIN_WIDE_LANES) {
                i = j.max(i + 1);
                continue;
            }
            if n >= 2 {
                plan.push((gi, i, j, delta));
            }
            i = j.max(i + 1);
        }
    }
    // Removing a few processes changes where the clusters are cut about as much as it saves: VeeR-EL2
    // (0.9 % of its processes merged) ran +4.5 % instructions, BlackParrot (33 %) -19 %, Vortex (11 %)
    // +-0. A definition where fewer than one process in twenty goes keeps its lanes.
    let gone: usize = plan.iter().map(|p| p.2 - p.1 - 1).sum();
    if gone * MIN_REMOVED_RATIO < def.procs.len() {
        return;
    }
    for (gi, i, j, delta) in plan {
        let g = &gs[gi];
        let n = j - i;
        if std::env::var_os("CARC_BITLANE_NAMES").is_some() {
            eprintln!(
                "bitlane lanes {} x{} w{} bits [{}..{}] leaves {:?}",
                def.vars[g[i].dst].name.as_str(),
                n,
                g[i].w,
                g[i].dlsb,
                g[i].dlsb + (n as u64) * u64::from(g[i].w),
                delta
            );
        }
        merge(types, def, &g[i..j], &delta);
        for l in &g[i + 1..j] {
            removed[l.pid] = true;
            st.lane_procs += 1;
        }
        st.groups += 1;
    }
}

fn merge(types: &mut TypeTable, def: &mut carc_ir::Definition, lanes: &[Lane], delta: &[i64]) {
    let first = &lanes[0];
    let n = lanes.len() as u32;
    let pid = carc_ir::ProcId::new(first.pid);
    let sbid = def.procs[pid].body;
    let src = def.bodies[sbid].clone();
    let entry = src.entry;
    let sblk = &src.blocks[entry];
    let store = *sblk.ops.last().expect("store");
    let Op::Write {
        place: Place::Slice(_, lsbv, _, dir),
        value,
        kind,
    } = src.values[store].op.clone()
    else {
        unreachable!("lane")
    };
    let mut nb = Body {
        blocks: Default::default(),
        values: Default::default(),
        locals: Default::default(),
        entry: carc_ir::BlockId::new(0),
        params: Vec::new(),
        time_unit: src.time_unit,
        no_time0: src.no_time0,
    };
    let big;
    let (ops, res) = {
        let mut e = Emit {
            types,
            body: &mut nb,
            src: &src,
            n,
            w: first.w,
            four: first.sig.starts_with('F') && unsafe_mode().as_deref() != Some("twostate"),
            delta,
            offs0: &first.offs,
            k: 0,
            ops: Vec::new(),
            reads: HashMap::new(),
        };
        let r = e.expr(value, false);
        big = e.types.bits(n * first.w, false, e.four);
        let _ = big;
        let lty = src.values[lsbv].ty;
        let loc = src.values[store].loc;
        let dl = e.konst(lty, first.dlsb, loc);
        let _ = dl;
        (e.ops, r)
    };
    // the destination offset is the last constant pushed
    let dl = *ops.last().expect("dst offset");
    let mut ops = ops;
    let loc = src.values[store].loc;
    let sv = nb.values.push(ValueDef {
        ty: src.values[store].ty,
        op: Op::Write {
            place: Place::Slice(
                Box::new(Place::Var(first.dst)),
                dl,
                n * first.w,
                if matches!(dir, SliceDir::Fixed) {
                    SliceDir::Up
                } else {
                    dir
                },
            ),
            value: res,
            kind,
        },
        loc,
    });
    ops.push(sv);
    nb.blocks.push(carc_ir::Block {
        ops,
        term: Terminator::Return(None),
        term_loc: sblk.term_loc,
    });
    def.bodies[sbid] = nb;
}
