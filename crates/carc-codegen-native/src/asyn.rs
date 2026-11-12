// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Async machines: bodies that fork or call tasks that wait (design-v2 section 3.7).
//!
//! The decision of which bodies become machines lives here ([`Cx::body_async`],
//! [`Cx::func_async`]); the statements of a machine are emitted by `body.rs` (`Em::asyn`), the
//! thread kernel it runs on is `carcilator_rt::native::coro`.
//!
//! Verilator reference: `V3Timing.cpp` (a function that may suspend becomes a coroutine, and so does
//! every function that calls one: `TimingSuspendableVisitor` propagates `T_SUSPENDEE`) and
//! `V3Fork.cpp` (a fork branch is its own coroutine over copies of the locals it reads). Departures:
//! the propagation is over the CIR call graph with every virtual target (Verilator's is over
//! the AST, with the same all-overrides rule); `join_any`/`join_none` branches copy the locals
//! exactly when `carc-interp` does (`branch_writes_locals`), not per variable.

use crate::body::{Cx, Em, Mode, Own, fkey, funref};
use crate::ty::{Res, storage};
use carc_ir::{Arg, Body, Callee, Idx, Op, Place, Target, Terminator, Type};
use std::fmt::Write as _;

/// True if any block reachable from `start` (not through `resume`) writes a body-local place,
/// directly or through a by-reference call argument (`carc-interp` `sched.rs`).
pub(crate) fn branch_writes_locals(
    body: &Body,
    start: carc_ir::BlockId,
    resume: carc_ir::BlockId,
) -> bool {
    fn has_local(p: &Place) -> bool {
        match p {
            Place::Local(_) => true,
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => has_local(b),
            Place::Concat(v) => v.iter().any(has_local),
            _ => false,
        }
    }
    let mut seen = vec![false; body.blocks.len()];
    seen[resume.index()] = true;
    let mut stack = vec![start];
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut seen[b.index()], true) {
            continue;
        }
        for &v in &body.blocks[b].ops {
            let w = match &body.values[v].op {
                Op::Write { place, .. } => has_local(place),
                Op::Agg { target, .. } => has_local(target),
                Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => args
                    .iter()
                    .any(|a| matches!(a, Arg::Place(p) if has_local(p))),
                _ => false,
            };
            if w {
                return true;
            }
        }
        stack.extend(body.successors(b));
    }
    false
}

impl<'a> Cx<'a> {
    /// The functions a call can reach, as (holder instance, owner, function index): the same
    /// target rules as `Em::emit_call`.
    fn call_targets(
        &self,
        cur: usize,
        own: Own,
        body: &Body,
        callee: &Callee,
    ) -> Vec<(usize, Own, usize)> {
        let mut v = Vec::new();
        match callee {
            Callee::Func(f) => v.push((cur, own, f.index())),
            Callee::Pkg(p, f) => v.push((cur, Own::Pkg(p.index()), f.index())),
            Callee::Hier(path, f) => {
                if let Some(t) = self.walk(cur, path) {
                    v.push((t, Own::Def, f.index()));
                }
            }
            Callee::Static(c, f) | Callee::Method(_, c, f) => {
                v.push((cur, Own::Class(c.index()), f.index()));
            }
            Callee::Virtual(h, slot) => {
                if let Type::Class(c0) = self.d.types.get(body.values[*h].ty) {
                    for (cc, cl) in self.d.classes.iter_enumerated() {
                        if self.d.class_derives(cc, *c0)
                            && let Some(&(oc, of)) = cl.vtable.get(*slot as usize)
                        {
                            v.push((cur, Own::Class(oc.index()), of.index()));
                        }
                    }
                }
            }
        }
        v
    }

    /// Is function `key` generated as an async machine? (It suspends, forks, or calls such a
    /// function.) Only the hierarchical emitter has machines.
    pub(crate) fn func_async(&mut self, key: usize) -> bool {
        if self.hier.is_none() {
            return false;
        }
        if let Some(&b) = self.async_memo.get(&key) {
            return b;
        }
        // A recursive call is assumed not to suspend while its own answer is being computed.
        self.async_memo.insert(key, false);
        let (inst, own, fi) = funref(key);
        let d = self.d;
        let (funcs, bodies) = match own {
            Own::Def => {
                let def = &d.defs[d.insts[carc_ir::InstId::new(inst)].def];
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
        let named = own == Own::Def
            && self
                .disabled_funcs
                .contains(&(d.insts[carc_ir::InstId::new(inst)].def.index(), fi));
        let r = named
            || funcs
                .get(carc_ir::FuncId::new(fi))
                .is_some_and(|f| self.body_async(inst, own, &bodies[f.body], true));
        self.async_memo.insert(key, r);
        r
    }

    /// Must this body be an async machine? A function whose own terminators suspend always is;
    /// a process keeps the frame state machine for those. Both become machines when they fork,
    /// call a function that is one, or use `disable`.
    pub(crate) fn body_async(&mut self, cur: usize, own: Own, body: &Body, is_func: bool) -> bool {
        if self.hier.is_none() {
            return false;
        }
        if is_func && body.may_suspend() {
            return true;
        }
        if body.blocks.iter().any(|b| {
            matches!(
                b.term,
                Terminator::Fork { .. }
                    | Terminator::ScopeEnter { .. }
                    | Terminator::WaitFork { .. }
            )
        }) {
            return true;
        }
        // An event control on a local variable (`wait (obj.ev.triggered)`, `@(local_handle.ev)`)
        // watches the local through the shared locals of a machine.
        if body.blocks.iter().any(|b| {
            matches!(&b.term, Terminator::Wait { event, .. }
                if event.terms.iter().any(|t| matches!(t.place.root(), Some(Place::Local(..)))))
        }) {
            return true;
        }
        for vd in body.values.iter() {
            match &vd.op {
                Op::Disable(Target::ForkChildren | Target::Scope(_) | Target::Func(_)) => {
                    return true;
                }
                Op::Call { callee, .. } => {
                    for (inst, o, fi) in self.call_targets(cur, own, body, callee) {
                        if self.func_async(fkey(inst, o, fi)) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }
}

/// Source of the machine `id` for `body`: its value struct `V<id>`, locals struct `L<id>` and
/// the function `m<id>`. `ret` is the Rust return type (`()` for a process), `mode` is
/// `Process` for a process and `Value` for a function.
pub(crate) fn machine_src<'a>(
    cx: &mut Cx<'a>,
    body: &'a Body,
    id: &str,
    ret: &str,
    mode: Mode,
    func: Option<usize>,
) -> Res<String> {
    let d = cx.d;
    let (unwinds, cur) = (cx.unwinds, cx.cur);
    let mut em = Em::for_async(cx, body, id);
    let slots = em.slots()?;
    let mut s = String::new();
    let _ = writeln!(s, "#[derive(Clone)]\npub struct V{id} {{");
    for (name, t, _) in &slots {
        let _ = writeln!(s, "    pub {name}: {t},");
    }
    let _ = writeln!(
        s,
        "}}\nimpl V{id} {{\n    pub fn new() -> Self {{\n        V{id} {{"
    );
    for (name, _, init) in &slots {
        let _ = writeln!(s, "            {name}: {init},");
    }
    let _ = writeln!(s, "        }}\n    }}\n}}");
    let _ = writeln!(s, "#[derive(Clone)]\npub struct L{id} {{");
    let mut linit = String::new();
    for (lid, l) in body.locals.iter_enumerated() {
        let (t, init) = storage(&d.types, l.ty)?;
        let _ = writeln!(s, "    pub l{}: {t},", lid.index());
        let _ = writeln!(linit, "            l{}: {init},", lid.index());
    }
    let _ = writeln!(
        s,
        "}}\nimpl L{id} {{\n    pub fn new() -> Self {{\n        L{id} {{\n{linit}        }}\n    }}\n}}"
    );
    em.emit_blocks(mode, "")?;
    if !unwinds {
        let _ = writeln!(
            s,
            "fn m{id}(tc: Tc, mut vs: V{id}, lcr: Lc<L{id}>, mut blk: usize, stop: usize) -> Co<{ret}> {{\n    Box::pin(async move {{\n        let (w, k) = wk::<World>();\n{}\n    }})\n}}\n",
            em.out
        );
        return Ok(s);
    }
    // The design disables blocks or tasks: the activation has an id, a named task registers as a
    // scope, and the scopes of the activation end with it (`frame_exit`). The body is an inner
    // block so that its `return`s reach the exit code.
    let reg = match func {
        Some(f) => format!(
            "k.scope_enter(tc.tid, carcilator_rt::native::coro::FUNC_SCOPE | {f}u32, {}u32, fid, carcilator_rt::native::coro::RETURN, blk != {});\n",
            cur,
            body.entry.index()
        ),
        None => String::new(),
    };
    let _ = writeln!(
        s,
        "fn m{id}(tc: Tc, mut vs: V{id}, lcr: Lc<L{id}>, mut blk: usize, stop: usize) -> Co<{ret}> {{\n    Box::pin(async move {{\n        let (w, k) = wk::<World>();\n        let fid = k.new_frame();\n        {reg}let r = async {{\n{}\n        }}.await;\n        k.frame_exit(tc.tid, fid);\n        r\n    }})\n}}\n",
        em.out
    );
    Ok(s)
}

/// Does any event control of the design watch a class field? Then every store to a class field
/// (or other heap location) must notify the heap cell (`carc-interp` `store`).
pub(crate) fn watches_heap(d: &carc_ir::Design) -> bool {
    let has_classes = !d.classes.is_empty();
    // `wait (cond)` over a class field, or (in a design with classes) a call that may read one.
    let cond_reads_heap = |bodies: &carc_ir::IndexVec<carc_ir::BodyId, Body>,
                           c: carc_ir::BodyId| {
        bodies[c].values.iter().any(|vd| match &vd.op {
            carc_ir::Op::Read(p) | carc_ir::Op::Triggered(p) => {
                matches!(p.root(), Some(Place::ClassField(..)))
            }
            carc_ir::Op::Call { .. } => has_classes,
            _ => false,
        })
    };
    let scan = |bodies: &carc_ir::IndexVec<carc_ir::BodyId, Body>| {
        bodies.iter().any(|b| {
            b.blocks.iter().any(|bl| match &bl.term {
                Terminator::Wait { event, .. } => event.terms.iter().any(|t| {
                    matches!(
                        t.place.root(),
                        Some(Place::ClassField(..) | Place::Local(..))
                    )
                }),
                Terminator::WaitCond { cond_body, .. } => cond_reads_heap(bodies, *cond_body),
                _ => false,
            })
        })
    };
    let heap_root = |e: &carc_ir::EventExpr| {
        e.terms.iter().any(|t| {
            matches!(
                t.place.root(),
                Some(Place::ClassField(..) | Place::Local(..))
            )
        })
    };
    d.defs.iter().any(|x| {
        x.procs
            .iter()
            .any(|p| matches!(&p.sens, carc_ir::Sensitivity::Explicit(e) if heap_root(e)))
    }) || d.defs.iter().any(|x| scan(&x.bodies))
        || d.packages.iter().any(|x| scan(&x.bodies))
        || d.classes.iter().any(|x| scan(&x.bodies))
}

/// Does any event control of the design carry an `iff` guard (LRM 9.4.2.3)?
pub(crate) fn has_iff_guards(d: &carc_ir::Design) -> bool {
    let scan = |bodies: &carc_ir::IndexVec<carc_ir::BodyId, Body>| {
        bodies.iter().any(|b| {
            b.blocks.iter().any(|bl| {
                matches!(&bl.term, Terminator::Wait { event, .. }
                    if event.terms.iter().any(|t| t.iff.is_some()))
            })
        })
    };
    d.defs.iter().any(|x| {
        x.procs.iter().any(|p| {
            matches!(&p.sens, carc_ir::Sensitivity::Explicit(e)
                if e.terms.iter().any(|t| t.iff.is_some()))
        }) || scan(&x.bodies)
    }) || d.packages.iter().any(|x| scan(&x.bodies))
        || d.classes.iter().any(|x| scan(&x.bodies))
}
