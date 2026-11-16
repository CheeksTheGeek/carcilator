// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `release` of a variable that a continuous assignment drives (IEEE 1800-2023 10.6.2).
//!
//! "Releasing a variable that is driven by a continuous assignment ... shall reestablish that
//! assignment and schedule a reevaluation": the variable takes the driver's *current* value again,
//! not the value it held when the force began or the forced value. The engines keep a forced
//! variable's cell fixed (a write is discarded) and know nothing of who drives it, so after every
//! `release` of such a variable this pass inserts a call of the driver: a function that is a copy
//! of the driver's body, called on the instance that owns the driver (`Callee::Func` in the same
//! instance, `Callee::Hier` from another one).
//!
//! The drivers of a variable `v` of instance `T` are
//! - the `ContAssign` processes of `T`'s definition that write `v` (`assign v = e;`, a gate or
//!   `wire` initialiser lowered the same way), and
//! - the output-port connections of `T`'s children that write `v` (23.3.3: `.q(v)` is a continuous
//!   assignment `v = child.q`, whose body is the `PortBinding::Connect` of the child, a body of
//!   `T`'s definition).
//!
//! Not covered because the engines already re-resolve them at the release: nets of bit-vector type
//! (the drivers' resolved value, 10.6.2 "the net shall immediately be assigned the value
//! determined by the drivers") and ports (a port is resolved on the net it connects to).
//! `always_comb`/`always_ff` writes are not continuous assignments: such a variable keeps the
//! forced value until the next procedural write (10.6.2), which is also what the engines do.

use carc_ir::index::Idx;
use carc_ir::{
    Arg, BodyId, Callee, DefId, Design, FuncId, HierPath, HierRoot, InstId, Lifetime, Op, Place,
    PortBinding, ProcKind, VarId, VarKind, WriteKind,
};
use std::collections::HashMap;

/// A driver to call after a release: the instance (`path` from the releasing instance), the
/// definition and body that run there.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Action {
    path: HierPath,
    def: DefId,
    body: BodyId,
}

/// The `(path, variable)` roots a release place names (`Place::Var` is the instance itself).
fn roots(p: &Place, out: &mut Vec<(HierPath, VarId)>) {
    match p {
        Place::Var(v) => out.push((HierPath::here(), *v)),
        Place::Hier(h, v) => out.push((h.clone(), *v)),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => roots(b, out),
        Place::Concat(ps) => ps.iter().for_each(|q| roots(q, out)),
        Place::Local(_) | Place::Pkg(..) | Place::ClassField(..) | Place::ClassStatic(..) => {}
    }
}

fn resolve(d: &Design, at: InstId, p: &HierPath) -> Option<InstId> {
    let mut cur = match p.root {
        HierRoot::Up(n) => {
            let mut c = at;
            for _ in 0..n {
                c = d.insts[c].parent?;
            }
            c
        }
        HierRoot::Top(k) => *d.tops.get(k as usize)?,
    };
    for &s in &p.steps {
        cur = *d.insts[cur].children.get(s as usize)?;
    }
    Some(cur)
}

/// Does `body` write (a part of) the variable `v` of its own instance?
fn writes_var(d: &Design, def: DefId, body: BodyId, v: VarId) -> bool {
    d.defs[def].bodies[body].values.iter().any(|vd| {
        let Op::Write { place, .. } = &vd.op else {
            return false;
        };
        let mut r = Vec::new();
        roots(place, &mut r);
        r.iter().any(|(h, x)| *x == v && *h == HierPath::here())
    })
}

/// The drivers to re-run after a release of `v` of instance `t`; `path` leads to `t`.
fn drivers(d: &Design, t: InstId, path: &HierPath, v: VarId, out: &mut Vec<Action>) {
    let def = d.insts[t].def;
    let var = &d.defs[def].vars[v];
    match &var.kind {
        // The engines re-resolve a net (of bit-vector type) and a port from their drivers.
        VarKind::Net { .. } if d.types.is_bits(var.ty) => return,
        VarKind::Port { .. } | VarKind::Param { .. } => return,
        _ => {}
    }
    let mut push = |a: Action| {
        if !out.contains(&a) {
            out.push(a);
        }
    };
    for (_, p) in d.defs[def].procs.iter_enumerated() {
        if p.kind == ProcKind::ContAssign
            && !d.defs[def].bodies[p.body].may_suspend()
            && writes_var(d, def, p.body, v)
        {
            push(Action {
                path: path.clone(),
                def,
                body: p.body,
            });
        }
    }
    for &c in &d.insts[t].children {
        for pb in &d.insts[c].ports {
            if let PortBinding::Connect { conn, .. } = pb
                && !d.defs[def].bodies[*conn].may_suspend()
                && writes_var(d, def, *conn, v)
            {
                push(Action {
                    path: path.clone(),
                    def,
                    body: *conn,
                });
            }
        }
    }
}

/// Insert, after every `release` of a continuously driven variable, the calls that re-run its
/// drivers.
pub(crate) fn run(d: &mut Design) {
    // The release sites of each definition: (body, block position, op position, roots).
    type Site = (BodyId, usize, usize, Vec<(HierPath, VarId)>);
    let mut sites: HashMap<DefId, Vec<Site>> = HashMap::new();
    for (did, def) in d.defs.iter_enumerated() {
        for (bid, body) in def.bodies.iter_enumerated() {
            for (bi, blk) in body.blocks.iter().enumerate() {
                for (oi, &vid) in blk.ops.iter().enumerate() {
                    if let Op::Write {
                        place,
                        kind: WriteKind::Release,
                        ..
                    } = &body.values[vid].op
                    {
                        let mut r = Vec::new();
                        roots(place, &mut r);
                        if !r.is_empty() {
                            sites.entry(did).or_default().push((bid, bi, oi, r));
                        }
                    }
                }
            }
        }
    }
    if sites.is_empty() {
        return;
    }
    // Per site, the actions; every instance of the definition must agree (the body is shared).
    let mut plan: Vec<(DefId, BodyId, usize, usize, Vec<Action>)> = Vec::new();
    for (&did, ss) in &sites {
        let insts: Vec<InstId> = d
            .insts
            .iter_enumerated()
            .filter(|(_, i)| i.def == did)
            .map(|(i, _)| i)
            .collect();
        for (bid, bi, oi, rs) in ss {
            let mut agreed: Option<Vec<Action>> = None;
            let mut ok = !insts.is_empty();
            for &i in &insts {
                let mut acts = Vec::new();
                for (h, v) in rs {
                    if let Some(t) = resolve(d, i, h) {
                        // the path from the releasing instance to the driver's instance is the
                        // release place's own
                        drivers(d, t, h, *v, &mut acts);
                    }
                }
                match &agreed {
                    None => agreed = Some(acts),
                    Some(a) if *a == acts => {}
                    Some(_) => ok = false,
                }
            }
            if let (true, Some(a)) = (ok, agreed)
                && !a.is_empty()
            {
                plan.push((did, *bid, *bi, *oi, a));
            }
        }
    }
    if plan.is_empty() {
        return;
    }
    // One function per driver body.
    let mut funcs: HashMap<(DefId, BodyId), FuncId> = HashMap::new();
    let void = d.types.void();
    let mut n = 0usize;
    for (_, _, _, _, acts) in &plan {
        for a in acts {
            funcs.entry((a.def, a.body)).or_insert_with(|| {
                let def = &mut d.defs[a.def];
                let body = def.bodies[a.body].clone();
                let bid = def.bodies.push(body);
                n += 1;
                def.funcs.push(carc_ir::Func {
                    name: carc_ir::Symbol::new(&format!("__Vredrive{n}")),
                    kind: carc_ir::FuncKind::Function,
                    ret: void,
                    lifetime: Lifetime::Static,
                    body: bid,
                    loc: carc_ir::SrcLoc::NONE,
                })
            });
        }
    }
    // Insert the calls; later positions of a block first so earlier ones stay valid.
    plan.sort_by_key(|(did, bid, bi, oi, _)| {
        (did.index(), bid.index(), *bi, std::cmp::Reverse(*oi))
    });
    for (did, bid, bi, oi, acts) in plan {
        let mut ids = Vec::new();
        for a in &acts {
            let f = funcs[&(a.def, a.body)];
            let callee = if a.path == HierPath::here() {
                Callee::Func(f)
            } else {
                Callee::Hier(a.path.clone(), f)
            };
            let body = &mut d.defs[did].bodies[bid];
            let loc = body.values[body.blocks[carc_ir::BlockId::new(bi)].ops[oi]].loc;
            let vid = body.values.push(carc_ir::ValueDef {
                ty: void,
                op: Op::Call {
                    callee,
                    args: Vec::<Arg>::new(),
                },
                loc,
            });
            ids.push(vid);
        }
        let blk = &mut d.defs[did].bodies[bid].blocks[carc_ir::BlockId::new(bi)];
        for (k, vid) in ids.into_iter().enumerate() {
            blk.ops.insert(oi + 1 + k, vid);
        }
    }
}
