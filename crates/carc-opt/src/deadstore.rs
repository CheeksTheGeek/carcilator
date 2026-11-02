// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dead *storage* elimination at definition level: variables that are written but never read.
//!
//! Verilator counterpart: `V3Dead::deadifyAllScoped/deadifyAll` (`V3Dead.cpp`) deletes variables
//! with no remaining references (it counts `AstVarRef`s with `access().isReadOrRW()`), skipping
//! `isSigPublic`, `isTrace` (only when tracing is off), ports and parameters; `V3Unused` warns about
//! them. We do the same on CIR with one extra concern: the *whole design* must be searched for
//! references, since a `Place::Hier` in another definition, a `PortBinding::Alias` target or a
//! modport member may name the variable.
//!
//! A variable is dead when ALL of these hold: it is `VarKind::Variable`; not `public`; not
//! `no_trace == false` while `Options::trace` is on (traced variables are observable); no body of
//! the definition mentions it other than as the target of a whole or partial
//! `Op::Write` (event terms, `Arg::Place`, aggregate targets, triggers, reads count as uses); no
//! other definition/instance reaches it through `Place::Hier`, alias or modport; its initialiser
//! body is absent or has no effects (the initialiser's value computation is then dead code).
//!
//! The writes are removed. **Declarations are retained** (deliberate departure from V3Dead):
//! `VarId`s are positional and appear in `Place::Hier`, `PortBinding`, `Modport`, and `Alias`;
//! renumbering them is a cross-definition rewrite that can't be done body-parallel. A retained
//! declaration with no writes costs only its storage, which a code generator can drop with the
//! same "no references" test.

use carc_ir::*;
use std::collections::HashSet;

/// Variables of `def` that are referenced from outside `def`'s own bodies (by hierarchical
/// references from anywhere, alias bindings or modports): `(def, var)`.
pub fn externally_referenced(d: &Design) -> HashSet<(DefId, VarId)> {
    let mut out = HashSet::new();
    // Resolve a path starting at `inst` to the instance it names.
    let resolve = |inst: InstId, path: &HierPath| -> Option<InstId> {
        let mut cur = match path.root {
            HierRoot::Up(n) => {
                let mut c = inst;
                for _ in 0..n {
                    c = d.insts[c].parent?;
                }
                c
            }
            HierRoot::Top(n) => *d.tops.get(n as usize)?,
        };
        for &s in &path.steps {
            cur = *d.insts[cur].children.get(s as usize)?;
        }
        Some(cur)
    };
    // Which instances execute each definition.
    let mut by_def: Vec<Vec<InstId>> = vec![Vec::new(); d.defs.len()];
    for (i, inst) in d.insts.iter_enumerated() {
        by_def[inst.def.index()].push(i);
    }
    for (di, def) in d.defs.iter_enumerated() {
        let insts = &by_def[di.index()];
        let mut visit_body = |b: &Body| {
            for blk in b.blocks.iter() {
                for &v in &blk.ops {
                    crate::util::op_places(&b.values[v].op, &mut |p| {
                        hier_targets(p, &mut |h, var| {
                            for &inst in insts {
                                match resolve(inst, h) {
                                    Some(t) => {
                                        out.insert((d.insts[t].def, var));
                                    }
                                    // Unresolvable: be conservative about every def.
                                    None => conservative(d, var, &mut out),
                                }
                            }
                            if insts.is_empty() {
                                conservative(d, var, &mut out);
                            }
                        })
                    });
                }
                crate::util::term_places(&blk.term, &mut |p| {
                    hier_targets(p, &mut |_, var| conservative(d, var, &mut out))
                });
            }
        };
        def.bodies.iter().for_each(&mut visit_body);
    }
    // Package and class bodies (a class declared in a module reaches the module's variables by
    // an upward path) have no instance of their own: any variable they name stays live.
    let outside = pkgs_and_classes(d);
    for b in outside {
        for blk in b.blocks.iter() {
            for &v in &blk.ops {
                crate::util::op_places(&b.values[v].op, &mut |p| {
                    hier_targets(p, &mut |_, var| conservative(d, var, &mut out))
                });
            }
            crate::util::term_places(&blk.term, &mut |p| {
                hier_targets(p, &mut |_, var| conservative(d, var, &mut out))
            });
        }
    }
    for inst in d.insts.iter() {
        for pb in &inst.ports {
            if let PortBinding::Alias { target, .. } = pb {
                // The alias is relative to the parent.
                match inst.parent.and_then(|p| resolve(p, &target.path)) {
                    Some(t) => {
                        out.insert((d.insts[t].def, target.var));
                    }
                    None => conservative(d, target.var, &mut out),
                }
            }
        }
    }
    for (di, def) in d.defs.iter_enumerated() {
        for mp in &def.modports {
            for (v, _) in &mp.members {
                out.insert((di, *v));
            }
        }
    }
    out
}

fn pkgs_and_classes(d: &Design) -> impl Iterator<Item = &Body> {
    d.packages
        .iter()
        .flat_map(|p| p.bodies.iter())
        .chain(d.classes.iter().flat_map(|c| c.bodies.iter()))
}

fn conservative(d: &Design, var: VarId, out: &mut HashSet<(DefId, VarId)>) {
    for di in d.defs.indices() {
        out.insert((di, var));
    }
}

fn hier_targets<'a>(p: &'a Place, f: &mut impl FnMut(&'a HierPath, VarId)) {
    match p {
        Place::Hier(h, v) => f(h, *v),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => hier_targets(b, f),
        Place::Concat(ps) => ps.iter().for_each(|p| hier_targets(p, f)),
        _ => {}
    }
}

/// Per-definition dead variable flags (`dead[v]`).
pub fn dead_vars(d: &Design, di: DefId, ext: &HashSet<(DefId, VarId)>, trace: bool) -> Vec<bool> {
    let def = &d.defs[di];
    let nv = def.vars.len();
    let mut used = vec![false; nv];
    let mark = |p: &Place, used: &mut Vec<bool>| {
        crate::util::place_vars(p, &mut |v| used[v.index()] = true)
    };
    // A process's own sensitivity list watches its places: a variable only written and waited on
    // (`always @(negedge clk)` with `clk` driven by an initial block) is live.
    for pr in def.procs.iter() {
        if let Sensitivity::Explicit(ev) = &pr.sens {
            for t in &ev.terms {
                mark(&t.place, &mut used);
            }
        }
    }
    for b in def.bodies.iter() {
        for blk in b.blocks.iter() {
            for &v in &blk.ops {
                match &b.values[v].op {
                    // A plain (non-concat) write target is not a use of the variable.
                    Op::Write { place, .. } if !matches!(place, Place::Concat(_)) => {}
                    op => crate::util::op_places(op, &mut |p| mark(p, &mut used)),
                }
            }
            crate::util::term_places(&blk.term, &mut |p| mark(p, &mut used));
        }
    }
    let mut dead = vec![false; nv];
    for (vi, var) in def.vars.iter_enumerated() {
        let init_ok = match var.init {
            None => true,
            Some(b) => def.bodies[b].blocks.iter().all(|blk| {
                blk.ops
                    .iter()
                    .all(|&v| !def.bodies[b].values[v].op.has_effect())
            }),
        };
        dead[vi.index()] = matches!(var.kind, VarKind::Variable { .. })
            && !var.attrs.public
            && !var.attrs.forceable
            && !(trace && !var.attrs.no_trace)
            && !used[vi.index()]
            && !ext.contains(&(di, vi))
            && init_ok;
    }
    dead
}

/// Pass: delete `Write`s whose target is a dead variable (see module docs). The value
/// computations feeding them are removed by the following DCE.
pub struct DeadVarWrites;

impl crate::Pass for DeadVarWrites {
    fn name(&self) -> &'static str {
        "dead-var-writes"
    }

    fn run(&self, body: &mut Body, cx: &crate::Cx, stats: &mut crate::Stats) -> bool {
        let dead = &cx.info.dead_vars;
        if dead.iter().all(|d| !*d) {
            return false;
        }
        let mut kill = vec![false; body.values.len()];
        let mut n = 0u64;
        for blk in body.blocks.iter() {
            for &v in &blk.ops {
                if let Op::Write { place, .. } = &body.values[v].op
                    && let Some(Place::Var(var)) = place.root()
                    && !matches!(place, Place::Concat(_))
                    && dead.get(var.index()).copied().unwrap_or(false)
                {
                    kill[v.index()] = true;
                    n += 1;
                }
            }
        }
        if n == 0 {
            return false;
        }
        stats.dead_var_writes += n;
        for blk in body.blocks.iter_mut() {
            blk.ops.retain(|v| !kill[v.index()]);
        }
        true
    }
}
