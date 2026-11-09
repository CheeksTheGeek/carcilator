// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Inert `force`/`assign` followers. IEEE 1800-2023 10.6.2 makes a forced variable follow its
//! expression, so elaboration (`carc-elab` `force.rs`) gives every site with a non-constant
//! expression a process that re-applies it when an operand changes. A site whose operands can
//! never change after time 0 needs none (the one-shot write at the `force` is exact): every
//! variable it reads is written by no body of the design (declaration initialisers apart), is not
//! a port, not `public`, and is not named from another definition. Such a follower is replaced by
//! an empty `initial`. A call (other than the random-number functions, which have no operand to
//! follow) or any storage that is not a plain variable of the definition keeps the follower.
//! `CARC_NO_INERT_FOLLOWERS=1` switches the pass off.

use carc_ir::*;
use std::collections::HashSet;

fn bookkeeping(name: &str) -> bool {
    ["__Vfact", "__Vfsnap", "__Vfepoch", "__Vaepoch", "__Vfon"]
        .iter()
        .any(|p| {
            name.strip_prefix(p)
                .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Replace every follower whose operands are constants after time 0; returns how many.
pub fn drop_inert(d: &mut Design) -> usize {
    if std::env::var_os("CARC_NO_INERT_FOLLOWERS").is_some() {
        return 0;
    }
    let ext = crate::deadstore::externally_referenced(d);
    let log = std::env::var_os("CARC_FOLLOWER_LOG").is_some();
    let mut dropped = 0;
    for di in d.defs.indices().collect::<Vec<_>>() {
        let def = &d.defs[di];
        if !def
            .vars
            .iter()
            .any(|v| bookkeeping(v.name.as_str()) && v.name.as_str().starts_with("__Vfact"))
        {
            continue;
        }
        // variables something writes (or that the outside world may)
        let mut written: HashSet<usize> = HashSet::new();
        for (vi, v) in def.vars.iter_enumerated() {
            if matches!(v.kind, VarKind::Port { .. })
                || v.attrs.public
                || v.attrs.public_rd
                || v.attrs.forceable
                || ext.contains(&(di, vi))
            {
                written.insert(vi.index());
            }
        }
        let mut mark = |p: &Place| {
            let mut roots = Vec::new();
            fn walk(p: &Place, out: &mut Vec<Place>) {
                match p {
                    Place::Concat(ps) => ps.iter().for_each(|q| walk(q, out)),
                    q => out.push(q.clone()),
                }
            }
            walk(p, &mut roots);
            for r in roots {
                if let Some(Place::Var(v)) = r.root() {
                    written.insert(v.index());
                }
            }
        };
        for body in def.bodies.iter() {
            for blk in body.blocks.iter() {
                for &v in &blk.ops {
                    match &body.values[v].op {
                        Op::Read(_) | Op::Trigger(_) | Op::NbTrigger(_) | Op::Triggered(_) => {}
                        op => crate::util::op_places(op, &mut |p| mark(p)),
                    }
                }
            }
        }
        // followers are the only readers of the force state, and write only by force
        let mut inert = Vec::new();
        for (pi, pr) in def.procs.iter_enumerated() {
            if pr.kind != ProcKind::Always {
                continue;
            }
            let body = &def.bodies[pr.body];
            let mut follower = false;
            let mut keep = false;
            let mut why: Vec<String> = Vec::new();
            for blk in body.blocks.iter() {
                for &v in &blk.ops {
                    match &body.values[v].op {
                        Op::Read(p) => match p.root() {
                            Some(Place::Var(x)) => {
                                let n = def.vars[*x].name.as_str();
                                if n.starts_with("__Vfact") {
                                    follower = true;
                                }
                                if !bookkeeping(n) && written.contains(&x.index()) {
                                    keep = true;
                                    if log {
                                        why.push(format!("operand `{n}` is written"));
                                    }
                                }
                            }
                            Some(Place::Local(_)) => {}
                            _ => {
                                keep = true;
                                if log {
                                    why.push("operand is not a plain variable".to_string());
                                }
                            }
                        },
                        Op::Write { kind, .. } => {
                            if !matches!(
                                kind,
                                WriteKind::Force | WriteKind::Release | WriteKind::ProcAssign
                            ) {
                                keep = true;
                            }
                        }
                        Op::SysCall(f, args) => {
                            let rnd =
                                matches!(f, SysFn::Random | SysFn::Urandom | SysFn::UrandomRange)
                                    && args.iter().all(|a| matches!(a, Arg::Val(_)));
                            if !rnd {
                                keep = true;
                                if log {
                                    why.push("system call".to_string());
                                }
                            }
                        }
                        Op::Call { .. } if log => {
                            keep = true;
                            why.push("call".to_string());
                        }
                        Op::Call { .. }
                        | Op::DpiCall { .. }
                        | Op::Dpi(..)
                        | Op::Agg { .. }
                        | Op::Trigger(_)
                        | Op::NbTrigger(_)
                        | Op::Triggered(_) => keep = true,
                        _ => {}
                    }
                }
            }
            if follower && keep && !body.may_suspend() {
                for w in &why {
                    eprintln!("follower kept: {w}");
                }
            }
            if follower && !keep && !body.may_suspend() {
                inert.push(pi);
            }
        }
        for pi in inert {
            let bid = d.defs[di].procs[pi].body;
            let body = &mut d.defs[di].bodies[bid];
            for blk in body.blocks.iter_mut() {
                blk.ops.clear();
                blk.term = Terminator::Return(None);
            }
            body.values = Default::default();
            let pr = &mut d.defs[di].procs[pi];
            pr.kind = ProcKind::Initial;
            pr.sens = Sensitivity::None;
            dropped += 1;
        }
    }
    dropped
}
