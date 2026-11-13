// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Constant wide arguments of functions: one specialised copy of the callee per constant.
//!
//! `function automatic f(cfg_t Cfg, logic [63:0] addr)` called as `f(<6434-bit literal>, a)` (CVA6's
//! `ariane_pkg::is_inside_execute_regions(ArianeCfg, addr)`, the configuration struct of the core is an
//! elaboration constant) reads its wide parameter only through whole reads and constant or indexed
//! selects of them. The native generator's four-state bodies hold values of at most `QMAX` (1024) bits as
//! typed planes, so a call with such an argument made the whole unit (and, through the schedule, every
//! unit that reads it or that it feeds) an event-kernel process at the LRM default. With the constant
//! bound into a copy of the callee the reads of the parameter are the literal itself, the constant
//! selects fold (`fold`) to narrow literals, and what is left of the wide value is at most the
//! indexed array of the configuration.
//!
//! Exact by construction: a read of an input parameter that nothing writes is its argument; the
//! argument is a literal (every call of that copy passes the same bits, X and Z included). Only
//! `automatic` functions (a `static` one shares its locals between all calls), without suspension, whose
//! parameter local is only ever read as a whole (no part select of the local, no write, no use as an
//! output) are copied. `CARC_NO_CONSTARG=1` turns the pass off. Not applied to tasks, methods, hierarchical
//! calls or `ref` arguments.

use carc_ir::Idx;
use carc_ir::{
    Arg, ArgDir, BodyId, Callee, Const, ConstBits, Design, FuncId, FuncKind, Lifetime, LocalId, Op,
    PkgId, Place, ValueId,
};
use std::collections::HashMap;

/// A parameter of at least this many four-state bits is specialised (the typed four-state bodies hold
/// at most 1024 bits per value).
const WIDE: u32 = 1024;
/// A limit on the copies one design may make.
const MAX_COPIES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Owner {
    Def(usize),
    Pkg(usize),
}

/// Does `p` start at the local `l` (through selects, fields or concatenations)?
fn rooted_at(p: &Place, l: LocalId) -> bool {
    match p {
        Place::Local(x) => *x == l,
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => rooted_at(b, l),
        Place::Concat(ps) => ps.iter().any(|q| rooted_at(q, l)),
        _ => false,
    }
}

fn arg_place_rooted(a: &Arg, l: LocalId) -> bool {
    matches!(a, Arg::Place(p) if rooted_at(p, l))
}

/// Is the local `l` of `body` referenced only by whole reads?
fn only_whole_reads(body: &carc_ir::Body, l: LocalId) -> bool {
    for v in body.values.iter() {
        let bad = match &v.op {
            Op::Read(p) => rooted_at(p, l) && *p != Place::Local(l),
            Op::Write { place, .. } => rooted_at(place, l),
            Op::Agg { target, .. } => rooted_at(target, l),
            Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => rooted_at(p, l),
            Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => {
                args.iter().any(|a| arg_place_rooted(a, l))
            }
            _ => false,
        };
        if bad {
            return false;
        }
    }
    true
}

struct Job {
    owner: Owner,
    body: usize,
    value: ValueId,
    target: (Owner, FuncId),
    k: usize,
    bits: ConstBits,
}

fn bodies_of(d: &Design, o: Owner) -> usize {
    match o {
        Owner::Def(i) => d.defs[carc_ir::DefId::new(i)].bodies.len(),
        Owner::Pkg(i) => d.packages[PkgId::new(i)].bodies.len(),
    }
}

fn body_of(d: &Design, o: Owner, b: usize) -> &carc_ir::Body {
    match o {
        Owner::Def(i) => &d.defs[carc_ir::DefId::new(i)].bodies[BodyId::new(b)],
        Owner::Pkg(i) => &d.packages[PkgId::new(i)].bodies[BodyId::new(b)],
    }
}

fn func_of(d: &Design, o: Owner, f: FuncId) -> &carc_ir::Func {
    match o {
        Owner::Def(i) => &d.defs[carc_ir::DefId::new(i)].funcs[f],
        Owner::Pkg(i) => &d.packages[PkgId::new(i)].funcs[f],
    }
}

/// The calls that pass a wide literal to a copyable function, in a deterministic order.
fn find_jobs(d: &Design, from: &[(Owner, usize)]) -> Vec<Job> {
    let mut jobs = Vec::new();
    for &(o, bi) in from {
        let body = body_of(d, o, bi);
        for (vid, v) in body.values.iter_enumerated() {
            let Op::Call { callee, args } = &v.op else {
                continue;
            };
            let target = match (callee, o) {
                (Callee::Func(f), _) => (o, *f),
                (Callee::Pkg(p, f), _) => (Owner::Pkg(p.index()), *f),
                _ => continue,
            };
            let func = func_of(d, target.0, target.1);
            if func.kind != FuncKind::Function || func.lifetime != Lifetime::Automatic {
                continue;
            }
            let cb = body_of(d, target.0, func.body.index());
            if cb.may_suspend() || cb.params.len() != args.len() {
                continue;
            }
            for (k, a) in args.iter().enumerate() {
                let Arg::Val(av) = a else { continue };
                let Op::Const(Const::Bits(bits)) = &body.values[*av].op else {
                    continue;
                };
                let l = cb.params[k];
                let local = &cb.locals[l];
                if local.dir != Some(ArgDir::Input) {
                    continue;
                }
                let wide = d
                    .types
                    .bits_info(local.ty)
                    .is_some_and(|i| i.four_state && i.width >= WIDE);
                if wide
                    && bits.width == d.types.bits_info(local.ty).map_or(0, |i| i.width)
                    && only_whole_reads(cb, l)
                {
                    jobs.push(Job {
                        owner: o,
                        body: bi,
                        value: vid,
                        target,
                        k,
                        bits: bits.clone(),
                    });
                    // one argument per call and round: the copy has the others still as parameters
                    break;
                }
            }
        }
    }
    jobs
}

/// Specialise the calls that pass a wide literal. Returns the number of copies made.
pub fn specialise_wide_const_args(d: &mut Design) -> usize {
    if std::env::var_os("CARC_NO_CONSTARG").is_some() {
        return 0;
    }
    let mut copies: HashMap<(Owner, FuncId, usize, ConstBits), FuncId> = HashMap::new();
    let mut scan: Vec<(Owner, usize)> = Vec::new();
    for i in 0..d.defs.len() {
        for b in 0..bodies_of(d, Owner::Def(i)) {
            scan.push((Owner::Def(i), b));
        }
    }
    for i in 0..d.packages.len() {
        for b in 0..bodies_of(d, Owner::Pkg(i)) {
            scan.push((Owner::Pkg(i), b));
        }
    }
    let mut made = 0usize;
    let narrow = d.types.bits(1, false, false);
    // a copy may itself call a function with a literal argument (after its own parameter became one)
    for _round in 0..8 {
        let jobs = find_jobs(d, &scan);
        if jobs.is_empty() {
            break;
        }
        scan.clear();
        let mut changed = false;
        for j in jobs {
            let key = (j.target.0, j.target.1, j.k, j.bits.clone());
            let new_f = if let Some(f) = copies.get(&key) {
                *f
            } else {
                if made >= MAX_COPIES {
                    continue;
                }
                let func = func_of(d, j.target.0, j.target.1).clone();
                let mut body = body_of(d, j.target.0, func.body.index()).clone();
                let p = body.params.remove(j.k);
                let ty = body.locals[p].ty;
                // the local is unused now: a one-bit type keeps the emitters from declaring a wide four-state local
                body.locals[p].dir = None;
                body.locals[p].ty = narrow;
                for v in body.values.iter_mut() {
                    if v.op == Op::Read(Place::Local(p)) {
                        v.op = Op::Const(Const::Bits(j.bits.clone()));
                        v.ty = ty;
                    }
                }
                let new_body;
                let new_f;
                match j.target.0 {
                    Owner::Def(i) => {
                        let def = &mut d.defs[carc_ir::DefId::new(i)];
                        new_body = def.bodies.push(body);
                        let mut nf = func;
                        nf.body = new_body;
                        new_f = def.funcs.push(nf);
                    }
                    Owner::Pkg(i) => {
                        let pk = &mut d.packages[PkgId::new(i)];
                        new_body = pk.bodies.push(body);
                        let mut nf = func;
                        nf.body = new_body;
                        new_f = pk.funcs.push(nf);
                    }
                }
                made += 1;
                copies.insert(key, new_f);
                scan.push((j.target.0, new_body.index()));
                new_f
            };
            // the call: the copy, without the argument
            let body = match j.owner {
                Owner::Def(i) => &mut d.defs[carc_ir::DefId::new(i)].bodies[BodyId::new(j.body)],
                Owner::Pkg(i) => &mut d.packages[PkgId::new(i)].bodies[BodyId::new(j.body)],
            };
            if let Op::Call { callee, args } = &mut body.values[j.value].op {
                args.remove(j.k);
                *callee = match (&*callee, j.target.0) {
                    (Callee::Func(_), _) => Callee::Func(new_f),
                    (Callee::Pkg(p, _), _) => Callee::Pkg(*p, new_f),
                    (c, _) => c.clone(),
                };
                changed = true;
            }
            scan.push((j.owner, j.body));
        }
        if !changed {
            break;
        }
    }
    made
}
