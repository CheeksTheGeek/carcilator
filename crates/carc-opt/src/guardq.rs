// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Guarded reads (lane v8-mask): a read the enable of an AND or of a mux arm makes irrelevant is
//! taken through a variable that holds the value only while the enable is set.
//!
//! # The waste
//!
//! A write port of an array (`bht_wr_en`, `bht_wr_addr`, `bht_wr_data` of VeeR-EH1 hiperf) is decoded
//! once per entry: `sel[e] = en[b] & (addr == e)`, `data[e] = (en[b] & addr == e) ? d : ...`. The
//! address and the data are pipeline registers that change in most cycles, the enable is set in a few.
//! Every entry reads the address, so every entry's step runs on every address change, and with the
//! enable low it computes the value it already had (2 067 steps per cycle, 24 % of the steps run on
//! EH1 hiperf, `docs/spikes/v8-wake2.md`). A step cannot be told not to run when a variable it reads
//! changed, so the read has to change: the step reads `q = en ? addr : 0` instead of `addr`. While the
//! enable is low `q` stays 0 and the entries are not woken.
//!
//! # The rewrite (per continuous-assignment body)
//!
//! * An *enable* `E` is a 1-bit two-state value: the read of a 1-bit variable or one constant bit
//!   select of a variable. `Imp(v)` is the set of enables such that `v == 0` whenever the enable is 0:
//!   `Imp(E) = {E}` and `Imp(a & b) = Imp(a) | Imp(b)`.
//! * A value is *irrelevant while `E` is 0* when every use is either killed (`x & y` with `E` in
//!   `Imp(y)`, or the then-arm `x` of `mux(c, x, ..)` with `E` in `Imp(c)`: with `E` 0 the result does
//!   not depend on `x`) or feeds a total pure op whose own result is irrelevant. The enable's own
//!   chain (the value and the variable read it selects from) is never irrelevant.
//! * Each whole-variable `Read(U)` that is irrelevant while `E` is 0 becomes `Read(Q)` with a new
//!   variable `Q`, driven by a new continuous assignment `Q = E ? U : 0`. With `E` set `Q == U`, so
//!   every value the body computes is unchanged; with `E` clear the changed values are all irrelevant
//!   by construction, whatever else the body reads (a kill depends on `E` and on `and` nodes, none of
//!   which is rewritten). The same-key enables of the body are read from a 1-bit variable `Eb` when
//!   `E` is a bit select, so a change of another bit of the enable vector wakes nothing.
//! * Groups smaller than `Options::min` bodies are left alone (the new steps cost something).
//!
//! # Exactness
//!
//! Two-state only: every variable the rewrite touches (enable variable, `U`) must have a two-state
//! type. With an X enable the original `x & 0` is 0 and a mux merge of `U` and 0 is not `U`, so the
//! four-state case is not exact and is refused (the original body is kept). Only continuous
//! assignments of one block are rewritten, and only values flow through `And`, `Mux` and the total
//! ops below (no `/`, `%`, `**`): a replaced leaf can take the value 0 where it took another, and no
//! op in the cone traps on it.

use carc_ir::*;
use std::collections::{BTreeMap, BTreeSet};

/// Settings.
pub struct Options {
    /// Fewest bodies a group (an enable, or an enable with a guarded variable) must have.
    pub min: usize,
    /// Print the census on stderr.
    pub log: bool,
}

/// What the pass did.
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    /// Bodies rewritten.
    pub bodies: usize,
    /// Guarded variables `Q` added.
    pub qvars: usize,
    /// Enable bit variables `Eb` added.
    pub evars: usize,
    /// Reads redirected to a `Q`.
    pub leaves: usize,
    /// Candidate groups seen (before the minimum).
    pub groups: usize,
}

/// An enable: bit `lsb` of variable `var` (a plain 1-bit variable has `lsb` 0).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct EKey {
    var: VarId,
    lsb: u32,
}

/// What the analysis of one body found.
struct Hit {
    body: BodyId,
    /// Enable values with their key.
    enables: Vec<(ValueId, EKey)>,
    /// Redirectable reads: value, enable, variable.
    leaves: Vec<(ValueId, EKey, VarId)>,
}

fn bits_two_state(d: &Design, def: &Definition, v: VarId) -> Option<BitsInfo> {
    let var = &def.vars[v];
    if matches!(var.kind, VarKind::Param { .. }) {
        return None;
    }
    d.types.bits_info(var.ty).filter(|b| !b.four_state)
}

/// Ops a changed operand value may flow through without a trap, and whose result is then irrelevant
/// when all its uses are.
fn propagates(op: &Op) -> bool {
    match op {
        Op::Un(..)
        | Op::Concat(_)
        | Op::Replicate(..)
        | Op::Extract { .. }
        | Op::ZExt(_)
        | Op::SExt(_)
        | Op::Trunc(_)
        | Op::Cast(_)
        | Op::Mux(..) => true,
        Op::Bin(b, ..) => !matches!(
            b,
            BinOp::Div
                | BinOp::Mod
                | BinOp::Pow
                | BinOp::CaseEq
                | BinOp::CaseNe
                | BinOp::WildEq
                | BinOp::WildNe
        ),
        _ => false,
    }
}

fn analyze(d: &Design, def: &Definition, bid: BodyId) -> Option<Hit> {
    let body = &def.bodies[bid];
    if body.blocks.len() != 1 {
        return None;
    }
    let blk = &body.blocks[body.entry];
    if !matches!(blk.term, Terminator::Return(None)) || blk.ops.len() > 600 {
        return None;
    }
    let n = body.values.len();
    let ops = &blk.ops;
    let mut users: Vec<Vec<ValueId>> = vec![Vec::new(); n];
    for &v in ops {
        body.values[v]
            .op
            .operands(&mut |a| users[a.index()].push(v));
    }
    // enables and Imp
    let mut ekey: Vec<Option<EKey>> = vec![None; n];
    let mut protected = vec![false; n];
    let mut imp: Vec<Vec<EKey>> = vec![Vec::new(); n];
    let mut any_and = false;
    for &v in ops {
        let vd = &body.values[v];
        match &vd.op {
            Op::Read(Place::Var(w)) => {
                if bits_two_state(d, def, *w).is_some_and(|b| b.width == 1) {
                    let k = EKey { var: *w, lsb: 0 };
                    ekey[v.index()] = Some(k);
                    protected[v.index()] = true;
                    imp[v.index()].push(k);
                }
            }
            Op::Extract {
                value,
                lsb,
                width: 1,
            } => {
                if let Op::Read(Place::Var(w)) = &body.values[*value].op
                    && bits_two_state(d, def, *w).is_some()
                    && let Some(l) = body.const_value(*lsb)
                {
                    let k = EKey {
                        var: *w,
                        lsb: l as u32,
                    };
                    ekey[v.index()] = Some(k);
                    protected[v.index()] = true;
                    protected[value.index()] = true;
                    imp[v.index()].push(k);
                }
            }
            Op::Bin(BinOp::And | BinOp::LogAnd, a, b)
                if d.types.bits_info(vd.ty).is_some_and(|i| i.width == 1) =>
            {
                any_and = true;
                let mut s = imp[a.index()].clone();
                for k in &imp[b.index()] {
                    if !s.contains(k) {
                        s.push(*k);
                    }
                }
                imp[v.index()] = s;
            }
            _ => {}
        }
    }
    if !any_and {
        return None;
    }
    let keys: BTreeSet<EKey> = ops
        .iter()
        .flat_map(|v| imp[v.index()].iter().copied())
        .collect();
    if keys.is_empty() {
        return None;
    }
    let has = |v: ValueId, k: EKey| imp[v.index()].contains(&k);
    let mut hit = Hit {
        body: bid,
        enables: Vec::new(),
        leaves: Vec::new(),
    };
    let mut taken = vec![false; n];
    for k in keys {
        let mut irr = vec![false; n];
        for &x in ops.iter().rev() {
            let xi = x.index();
            if protected[xi] || users[xi].is_empty() {
                continue;
            }
            match &body.values[x].op {
                Op::Read(Place::Var(_)) | Op::Const(_) => {}
                o if propagates(o) => {}
                _ => continue,
            }
            let mut ok = true;
            for &u in &users[xi] {
                let uop = &body.values[u].op;
                let killed = match uop {
                    Op::Bin(BinOp::And | BinOp::LogAnd, a, b)
                        if d.types
                            .bits_info(body.values[u].ty)
                            .is_some_and(|i| i.width == 1) =>
                    {
                        (*a == x && *b != x && has(*b, k)) || (*b == x && *a != x && has(*a, k))
                    }
                    Op::Mux(c, a, b) => *a == x && *b != x && *c != x && has(*c, k),
                    _ => false,
                };
                if !(killed || (irr[u.index()] && propagates(uop))) {
                    ok = false;
                    break;
                }
            }
            irr[xi] = ok;
        }
        for &x in ops {
            if taken[x.index()] || !irr[x.index()] {
                continue;
            }
            if let Op::Read(Place::Var(u)) = &body.values[x].op
                && bits_two_state(d, def, *u).is_some()
            {
                taken[x.index()] = true;
                hit.leaves.push((x, k, *u));
            }
        }
    }
    if hit.leaves.is_empty() {
        return None;
    }
    for &v in ops {
        if let Some(k) = ekey[v.index()] {
            hit.enables.push((v, k));
        }
    }
    Some(hit)
}

/// Rewrite `design` (one Definition, one instance). `None` when nothing qualifies.
pub fn run(design: &Design, opts: &Options) -> Option<(Design, Stats)> {
    if design.defs.len() != 1 || design.insts.len() != 1 || design.tops.len() != 1 {
        if opts.log {
            eprintln!(
                "carc-guardq: not a single instance ({} definitions, {} instances)",
                design.defs.len(),
                design.insts.len()
            );
        }
        return None;
    }
    let def0 = DefId::new(0);
    let def = &design.defs[def0];
    let mut hits: Vec<Hit> = Vec::new();
    for p in def.procs.iter() {
        if p.kind != ProcKind::ContAssign || p.sens != Sensitivity::Implicit {
            continue;
        }
        if let Some(h) = analyze(design, def, p.body) {
            hits.push(h);
        }
    }
    if hits.is_empty() {
        if opts.log {
            eprintln!("carc-guardq: no body with guarded reads");
        }
        return None;
    }
    // groups, counted over the bodies whose written variables cannot reach the guarded variable
    // or the enable variable through combinational logic (a new `Q` reads the whole variable, so
    // such a body would close a loop the bit-precise schedule does not have)
    let graph = Graph::new(def);
    let mut reach_cache: BTreeMap<VarId, Option<Vec<bool>>> = BTreeMap::new();
    let mut bad: BTreeSet<(EKey, VarId)> = BTreeSet::new();
    let mut by_q: BTreeMap<(EKey, VarId), usize> = BTreeMap::new();
    for h in &hits {
        let mut ws: Vec<VarId> = Vec::new();
        for &v in &def.bodies[h.body].blocks[def.bodies[h.body].entry].ops {
            if let Op::Write { place, .. } = &def.bodies[h.body].values[v].op {
                crate::util::place_vars(place, &mut |x| ws.push(x));
            }
        }
        let mut qs = BTreeSet::new();
        for (_, k, u) in &h.leaves {
            qs.insert((*k, *u));
        }
        for q in qs {
            let mut ok = true;
            for w in &ws {
                let r = reach_cache
                    .entry(*w)
                    .or_insert_with(|| graph.reach(*w, 4_000_000));
                match r {
                    Some(r) if !r[q.1.index()] && !r[q.0.var.index()] => {}
                    _ => ok = false,
                }
            }
            if !ok {
                bad.insert(q);
            } else {
                *by_q.entry(q).or_default() += 1;
            }
        }
    }
    let mut stats = Stats {
        groups: by_q.len(),
        ..Stats::default()
    };
    let wanted: BTreeSet<(EKey, VarId)> = by_q
        .iter()
        .filter(|(q, c)| **c >= opts.min && !bad.contains(*q))
        .map(|(q, _)| *q)
        .collect();
    if wanted.is_empty() {
        if opts.log {
            eprintln!(
                "carc-guardq: {} bodies with guarded reads, {} (enable, variable) groups ({} in a loop), none with {} bodies",
                hits.len(),
                by_q.len(),
                bad.len(),
                opts.min
            );
        }
        return None;
    }
    if opts.log {
        let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
        for q in &wanted {
            *sizes.entry(by_q[q]).or_default() += 1;
        }
        eprintln!("carc-guardq: group sizes (bodies: groups) {sizes:?}");
        if std::env::var("CARC_GUARDQ_LOG").is_ok_and(|v| v == "2") {
            for q in &wanted {
                eprintln!(
                    "carc-guardq: group {} bodies: {}[{}] guards {} ({} bits)",
                    by_q[q],
                    def.vars[q.0.var].name.as_str(),
                    q.0.lsb,
                    def.vars[q.1].name.as_str(),
                    design
                        .types
                        .bits_info(def.vars[q.1].ty)
                        .map_or(0, |b| b.width)
                );
            }
        }
    }
    let mut d2 = design.clone();
    // the type of an enable value, for the new bit variables
    let mut evars: BTreeMap<EKey, VarId> = BTreeMap::new();
    let mut qvars: BTreeMap<(EKey, VarId), VarId> = BTreeMap::new();
    let mut nid = 0usize;
    for h in &hits {
        let mut replaced_keys: BTreeSet<EKey> = BTreeSet::new();
        for (_, k, u) in &h.leaves {
            if !wanted.contains(&(*k, *u)) {
                continue;
            }
            // the enable bit as its own variable when it is a bit select of a vector
            let kvar_w = bits_two_state(&d2, &d2.defs[def0], k.var).map_or(0, |b| b.width);
            if kvar_w > 1 && !evars.contains_key(k) {
                let ety = h
                    .enables
                    .iter()
                    .find(|(_, kk)| kk == k)
                    .map(|(e, _)| d2.defs[def0].bodies[h.body].values[*e].ty)
                    .expect("enable value");
                let name = format!("{}__gqe{}", d2.defs[def0].vars[k.var].name.as_str(), k.lsb);
                let ev = add_var(&mut d2, name, ety);
                let (ty_ev, lsb) = (d2.defs[def0].vars[k.var].ty, k.lsb);
                let mut b = BodyBuilder::new(&mut d2.types);
                let r = b.read(Place::Var(k.var), ty_ev);
                let l = b.sint(32, i64::from(lsb));
                let e = b.emit(
                    ety,
                    Op::Extract {
                        value: r,
                        lsb: l,
                        width: 1,
                    },
                );
                b.assign(Place::Var(ev), e);
                b.ret(None);
                let body = b.finish();
                add_proc(&mut d2, body);
                evars.insert(*k, ev);
                stats.evars += 1;
            }
            if let std::collections::btree_map::Entry::Vacant(slot) = qvars.entry((*k, *u)) {
                let uty = d2.defs[def0].vars[*u].ty;
                let name = format!("{}__gq{}", d2.defs[def0].vars[*u].name.as_str(), nid);
                nid += 1;
                let qv = add_var(&mut d2, name, uty);
                // the enable as a value of the new body
                let (ety, eplace) = match evars.get(k) {
                    Some(ev) => (d2.defs[def0].vars[*ev].ty, *ev),
                    None => (d2.defs[def0].vars[k.var].ty, k.var),
                };
                let info = d2.types.bits_info(uty).expect("bits");
                let mut b = BodyBuilder::new(&mut d2.types);
                let e = b.read(Place::Var(eplace), ety);
                let uv = b.read(Place::Var(*u), uty);
                let mut zb = ConstBits::zero(info.width);
                zb.signed = info.signed;
                let z = b.konst(uty, Const::Bits(zb));
                let q = b.emit(uty, Op::Mux(e, uv, z));
                b.assign(Place::Var(qv), q);
                b.ret(None);
                let body = b.finish();
                add_proc(&mut d2, body);
                slot.insert(qv);
                stats.qvars += 1;
            }
            replaced_keys.insert(*k);
        }
        if replaced_keys.is_empty() {
            continue;
        }
        let body = &mut d2.defs[def0].bodies[h.body];
        for (x, k, u) in &h.leaves {
            if let Some(q) = qvars.get(&(*k, *u)) {
                body.values[*x].op = Op::Read(Place::Var(*q));
                stats.leaves += 1;
            }
        }
        for (e, k) in &h.enables {
            if replaced_keys.contains(k)
                && let Some(ev) = evars.get(k)
            {
                body.values[*e].op = Op::Read(Place::Var(*ev));
            }
        }
        sweep(body);
        stats.bodies += 1;
    }
    if stats.qvars == 0 {
        return None;
    }
    if opts.log {
        eprintln!(
            "carc-guardq: {} bodies rewritten, {} guarded variables, {} enable bits, {} reads redirected ({} groups seen, minimum {})",
            stats.bodies, stats.qvars, stats.evars, stats.leaves, stats.groups, opts.min
        );
    }
    Some((d2, stats))
}

fn add_var(d: &mut Design, name: String, ty: TypeId) -> VarId {
    d.defs[DefId::new(0)].vars.push(Var {
        name: Symbol::new(&name),
        ty,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs {
            no_trace: true,
            ..VarAttrs::default()
        },
        loc: SrcLoc::NONE,
    })
}

fn add_proc(d: &mut Design, body: Body) {
    let def = &mut d.defs[DefId::new(0)];
    let b = def.bodies.push(body);
    def.procs.push(Process {
        kind: ProcKind::ContAssign,
        sens: Sensitivity::Implicit,
        body: b,
        loc: SrcLoc::NONE,
    });
}

/// Drop the pure ops nothing uses any more (the reads the redirected ones leave behind) and
/// renumber.
fn sweep(body: &mut Body) {
    let n = body.values.len();
    let entry = body.entry;
    let mut uses = vec![0u32; n];
    for &v in &body.blocks[entry].ops {
        body.values[v].op.operands(&mut |a| uses[a.index()] += 1);
    }
    let mut dead = vec![false; n];
    let ops = body.blocks[entry].ops.clone();
    for &v in ops.iter().rev() {
        if uses[v.index()] != 0 {
            continue;
        }
        let removable = matches!(&body.values[v].op, Op::Read(Place::Var(_)) | Op::Const(_))
            || propagates(&body.values[v].op);
        if removable {
            dead[v.index()] = true;
            body.values[v].op.operands(&mut |a| uses[a.index()] -= 1);
        }
    }
    body.blocks[entry].ops.retain(|v| !dead[v.index()]);
    crate::util::compact_values(body);
}

/// The combinational read/write graph of a Definition at variable granularity: variable -> the
/// implicit-sensitivity processes that read it -> the variables they write.
struct Graph {
    readers: Vec<Vec<u32>>,
    writes: Vec<Vec<u32>>,
}

fn proc_io(def: &Definition, body: &Body, depth: u32, r: &mut Vec<VarId>, w: &mut Vec<VarId>) {
    for blk in body.blocks.iter() {
        for &v in &blk.ops {
            match &body.values[v].op {
                Op::Read(p) => crate::util::place_vars(p, &mut |x| r.push(x)),
                Op::Write { place, .. } => crate::util::place_vars(place, &mut |x| w.push(x)),
                Op::Agg { target, .. } => {
                    crate::util::place_vars(target, &mut |x| {
                        r.push(x);
                        w.push(x)
                    });
                }
                Op::Call { callee, args } => {
                    for a in args {
                        if let Arg::Place(p) = a {
                            crate::util::place_vars(p, &mut |x| {
                                r.push(x);
                                w.push(x)
                            });
                        }
                    }
                    if let Callee::Func(f) = callee
                        && depth < 8
                        && let Some(func) = def.funcs.get(*f)
                    {
                        proc_io(def, &def.bodies[func.body], depth + 1, r, w);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Graph {
    fn new(def: &Definition) -> Self {
        let nv = def.vars.len();
        let mut readers: Vec<Vec<u32>> = vec![Vec::new(); nv];
        let mut writes: Vec<Vec<u32>> = Vec::with_capacity(def.procs.len());
        for (pi, p) in def.procs.iter().enumerate() {
            let (mut r, mut w) = (Vec::new(), Vec::new());
            if p.sens == Sensitivity::Implicit {
                proc_io(def, &def.bodies[p.body], 0, &mut r, &mut w);
            }
            r.sort();
            r.dedup();
            w.sort();
            w.dedup();
            for x in r {
                readers[x.index()].push(pi as u32);
            }
            writes.push(w.iter().map(|x| x.index() as u32).collect());
        }
        Graph { readers, writes }
    }

    /// Variables reachable from `from` (itself included) through the graph; `None` when more than
    /// `cap` processes were visited.
    fn reach(&self, from: VarId, cap: usize) -> Option<Vec<bool>> {
        let mut seen = vec![false; self.readers.len()];
        let mut seen_p = vec![false; self.writes.len()];
        let mut stack = vec![from.index()];
        seen[from.index()] = true;
        let mut visited = 0usize;
        while let Some(v) = stack.pop() {
            for &p in &self.readers[v] {
                if seen_p[p as usize] {
                    continue;
                }
                seen_p[p as usize] = true;
                visited += 1;
                if visited > cap {
                    return None;
                }
                for &w in &self.writes[p as usize] {
                    if !seen[w as usize] {
                        seen[w as usize] = true;
                        stack.push(w as usize);
                    }
                }
            }
        }
        Some(seen)
    }
}
