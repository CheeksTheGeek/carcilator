// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Instance inlining: one Definition, one instance (design-v2 section 3.3, "static hierarchy").
//!
//! [`flatten`] merges every instance of a hierarchical design into its top Definition. The result
//! has a single instance, no children and no hierarchical places, so the single-instance static
//! partition of a code generator (and the dynamic kernel for what the schedule leaves dynamic)
//! applies to designs whose hierarchy the per-Definition path cannot take: aliased ports (storage
//! shared by two instances), child `initial`/`final` blocks and other dynamic units of a child.
//!
//! # Verilator code read
//!
//! * `src/V3Inline.cpp:16-26, 41-42` (the idea and `INLINE_MODS_SMALLER = 100`) and `:691-738`
//!   (`InlineMarkVisitor`'s decision): a module cell is inlined into its parent when it is small
//!   or used once, unless a `/*verilator no_inline_module*/`-style flag forbids it.
//! * `src/V3Inline.cpp` `InlineRelinkVisitor::visit(AstPin)` / `AstVarRef`: a pin whose connection
//!   is a plain variable of the parent makes the child's port variable another name for it, so a
//!   port connection costs nothing after inlining. [`flatten`] does the same for `PortBinding::Alias`
//!   (inout/ref/interface members, always) and for copy-only `Connect` bodies (see below).
//!
//! # Departures
//!
//! * Verilator decides per module; this is a fallback taken only when the per-Definition static
//!   plan (`carc-codegen-native`'s `stat::plan`) is refused, and it inlines *every* instance of the
//!   design (no size heuristic). Instances of one Definition each get their own copy of the used
//!   functions, processes and bodies.
//! * `%m` in a hoisted body is rewritten to `%m.<path of the instance below the top>`, which
//!   prints what the interpreter prints for the original instance whatever the model-name prefix.
//! * Unsupported (the caller keeps the original error): `program` instances, `context` DPI imports
//!   and DPI exports outside the top, definitions with different value domains,
//!   hierarchical references that do not resolve, aliased variables of different types or with
//!   two initialisers.

use carc_ir::*;
use std::collections::HashMap;

/// A flattened design and what was merged.
#[derive(Debug)]
pub struct Flat {
    /// The design: one definition, one instance, `tops == [InstId(0)]`.
    pub design: Design,
    /// Instances merged into the top (every instance but the top).
    pub inlined: usize,
    /// Variables that share storage with another variable (aliased ports and copy-only
    /// connections), i.e. variables that did not get a copy of their own.
    pub shared_vars: usize,
    /// Copy-only port connections folded into a shared variable (a subset of `shared_vars`).
    pub merged_copies: usize,
}

type Res<T> = Result<T, String>;

/// Merge every instance of `d` into its top Definition.
///
/// # Errors
/// A reason (see the module doc) when the design cannot be flattened; `d` is not changed.
pub fn flatten(d: &Design) -> Res<Flat> {
    Flattener::new(d, false)?.run()
}

/// [`flatten`] for a design nothing outside the model can call into (no DPI import, no C++ main,
/// no testbench): a DPI export of another definition or of a package has no caller, so it is
/// dropped instead of refusing the flatten. OpenTitan declares `export "DPI-C"` in
/// `prim_util_memload` and `ibex_if_stage`, one per instance, for a C++ harness the model is not
/// built with.
///
/// # Errors
/// As [`flatten`].
pub fn flatten_unreachable_exports(d: &Design) -> Res<Flat> {
    Flattener::new(d, true)?.run()
}

struct Flattener<'a> {
    d: &'a Design,
    top: InstId,
    /// Instances in preorder (top first).
    order: Vec<InstId>,
    /// Dotted name below the top ("" for the top).
    path: HashMap<InstId, String>,
    /// First union-find node of each instance's variables.
    base: HashMap<InstId, usize>,
    uf: Vec<usize>,
    /// Owner (position in `order`) of each node: the lowest one is the representative.
    owner: Vec<usize>,
    fd: Definition,
    /// (instance, var) node -> flat variable.
    vmap: Vec<Option<VarId>>,
    bmap: HashMap<(InstId, BodyId), BodyId>,
    fmap: HashMap<(InstId, FuncId), FuncId>,
    pmap: HashMap<(InstId, ProcId), ProcId>,
    queue: Vec<(InstId, BodyId)>,
    scope_off: HashMap<InstId, u32>,
    /// Exports outside the top definition are dropped (no caller can reach them).
    drop_exports: bool,
    /// Nets a folded copy connection (`merge_copies`) fills from a variable or an output port variable: the merged
    /// storage is that variable, which starts at X (LRM 6.8, 23.3.3), not an undriven net (Z).
    var_nets: Vec<usize>,
    /// Nodes something writes (set by `merge_copies`).
    written: Vec<usize>,
}

impl<'a> Flattener<'a> {
    fn new(d: &'a Design, drop_exports: bool) -> Res<Self> {
        if d.tops.len() != 1 {
            return Err("more than one top".into());
        }
        let top = d.tops[0];
        let tdef = &d.defs[d.insts[top].def];
        let mut order = Vec::new();
        let mut stack = vec![top];
        let mut path: HashMap<InstId, String> = HashMap::new();
        path.insert(top, String::new());
        while let Some(i) = stack.pop() {
            order.push(i);
            let pre = path[&i].clone();
            for &c in d.insts[i].children.iter().rev() {
                let n = d.insts[c].name.as_str();
                path.insert(
                    c,
                    if pre.is_empty() {
                        n.to_string()
                    } else {
                        format!("{pre}.{n}")
                    },
                );
                stack.push(c);
            }
        }
        if order.len() < 2 {
            return Err("nothing to flatten".into());
        }
        for &i in &order {
            let df = &d.defs[d.insts[i].def];
            if df.kind == DefKind::Program {
                return Err("a program instance".into());
            }
            // A definition under another `timescale` flattens: each copied body keeps its
            // instance's unit (`Body::time_unit`), which scales its delays and prints its
            // `$time`/`%t` as the hierarchy does.
            if df.four_state != tdef.four_state {
                return Err("instances with different value domains".into());
            }
        }
        if d.imports.iter().any(|i| i.context) {
            return Err("a context DPI import in a hierarchy".into());
        }
        for e in &d.exports {
            if !drop_exports && (e.pkg.is_some() || e.def.is_some_and(|x| x != d.insts[top].def)) {
                return Err("DPI export outside the top definition".into());
            }
        }
        let mut base = HashMap::new();
        let mut owner = Vec::new();
        let mut n = 0usize;
        let mut off = HashMap::new();
        let mut scopes = 0u32;
        for (k, &i) in order.iter().enumerate() {
            base.insert(i, n);
            let df = &d.defs[d.insts[i].def];
            n += df.vars.len();
            owner.extend(std::iter::repeat_n(k, df.vars.len()));
            off.insert(i, scopes);
            scopes += scope_count(df);
        }
        let mut fd = Definition::new(tdef.name.as_str(), tdef.kind);
        fd.time_unit = tdef.time_unit;
        fd.time_precision = tdef.time_precision;
        fd.modports = tdef.modports.clone();
        fd.four_state = tdef.four_state;
        fd.loc = tdef.loc;
        Ok(Flattener {
            d,
            top,
            order,
            path,
            base,
            uf: (0..n).collect(),
            owner,
            fd,
            vmap: vec![None; n],
            bmap: HashMap::new(),
            fmap: HashMap::new(),
            pmap: HashMap::new(),
            queue: Vec::new(),
            scope_off: off,
            drop_exports,
            var_nets: Vec::new(),
            written: Vec::new(),
        })
    }

    fn def(&self, i: InstId) -> &'a Definition {
        &self.d.defs[self.d.insts[i].def]
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.uf[x] != x {
            self.uf[x] = self.uf[self.uf[x]];
            x = self.uf[x];
        }
        x
    }

    /// Make the two variables one; the one owned by the lower instance (top first) represents.
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        let (r, o) = if (self.owner[a], a) <= (self.owner[b], b) {
            (a, b)
        } else {
            (b, a)
        };
        self.uf[o] = r;
    }

    fn node(&self, i: InstId, v: VarId) -> usize {
        self.base[&i] + v.index()
    }

    fn resolve(&self, at: InstId, p: &HierPath) -> Res<InstId> {
        let mut cur = match p.root {
            HierRoot::Up(n) => {
                let mut c = at;
                for _ in 0..n {
                    c = self.d.insts[c]
                        .parent
                        .ok_or("hierarchical reference above the top")?;
                }
                c
            }
            HierRoot::Top(k) => *self
                .d
                .tops
                .get(k as usize)
                .ok_or("hierarchical reference to a missing top")?,
        };
        for &s in &p.steps {
            cur = *self.d.insts[cur]
                .children
                .get(s as usize)
                .ok_or("hierarchical reference to a missing child")?;
        }
        Ok(cur)
    }

    fn run(mut self) -> Res<Flat> {
        let d = self.d;
        // ---- aliased ports ----------------------------------------------------------------
        for &c in &self.order.clone() {
            let Some(parent) = d.insts[c].parent else {
                continue;
            };
            for pb in &d.insts[c].ports {
                if let PortBinding::Alias { port, target } = pb {
                    let ti = self.resolve(parent, &target.path)?;
                    let (a, b) = (self.node(c, *port), self.node(ti, target.var));
                    let (ta, tb) = (self.def(c).vars[*port].ty, self.def(ti).vars[target.var].ty);
                    if ta != tb {
                        return Err("an aliased port of a different type than its target".into());
                    }
                    self.union(a, b);
                }
            }
        }
        // ---- copy-only connections ----------------------------------------------------------
        let merged = self.merge_copies()?;
        let merged_copies = merged.len();
        // the roots of the merged classes that are a variable behind a net (lane v9-nvz)
        let var_roots: std::collections::HashSet<usize> = {
            let nets = std::mem::take(&mut self.var_nets);
            let wr = std::mem::take(&mut self.written);
            // only a class nothing writes: it is a constant x. A written one keeps the net (its procedural writers
            // keep the static partition, and the codegen starts it as the variable, `fast.rs PROC_NETS`).
            let written: std::collections::HashSet<usize> =
                wr.into_iter().map(|n| self.find(n)).collect();
            nets.into_iter()
                .map(|n| self.find(n))
                .filter(|r| !written.contains(r))
                .collect()
        };
        let as_var = |kind: &mut VarKind| {
            if matches!(
                kind,
                VarKind::Net {
                    resolution: Resolution::Wire,
                    ..
                }
            ) {
                *kind = VarKind::Variable {
                    lifetime: Lifetime::Static,
                };
            }
        };
        // ---- flat variables ---------------------------------------------------------------
        let mut inits: HashMap<usize, usize> = HashMap::new();
        for &i in &self.order.clone() {
            let df = self.def(i);
            for (v, var) in df.vars.iter_enumerated() {
                let n = self.node(i, v);
                let r = self.find(n);
                if var.init.is_some() {
                    *inits.entry(r).or_default() += 1;
                }
            }
        }
        if inits.values().any(|c| *c > 1) {
            return Err("an aliased variable with two initialisers".into());
        }
        // top variables keep their ids (a top variable that another one aliases keeps its slot too)
        let tdef = self.def(self.top);
        for (v, var) in tdef.vars.iter_enumerated() {
            let mut nv = var.clone();
            nv.init = None;
            let n = self.node(self.top, v);
            if var_roots.contains(&self.find(n)) {
                as_var(&mut nv.kind);
            }
            let id = self.fd.vars.push(nv);
            debug_assert_eq!(id, v);
            if self.find(n) == n {
                self.vmap[n] = Some(id);
            }
        }
        let mut shared = 0usize;
        for &i in &self.order.clone() {
            let df = self.def(i);
            let nm = self.path[&i].clone();
            for (v, var) in df.vars.iter_enumerated() {
                let n = self.node(i, v);
                let r = self.find(n);
                if self.vmap[r].is_none() {
                    // the representative is not a top slot: a variable of a lower instance
                    let mut nv = var.clone();
                    nv.init = None;
                    if var_roots.contains(&r) {
                        as_var(&mut nv.kind);
                    }
                    if !nm.is_empty() {
                        nv.name = Symbol::new(&format!("{nm}.{}", var.name.as_str()));
                        if let VarKind::Port { .. } = nv.kind {
                            nv.kind = VarKind::Variable {
                                lifetime: Lifetime::Static,
                            };
                        }
                    }
                    let id = self.fd.vars.push(nv);
                    self.vmap[r] = Some(id);
                }
                if r != n {
                    shared += 1;
                }
            }
        }
        // top variables aliased among themselves resolve through the map of their root
        // ---- processes: allocate, then remap --------------------------------------------------
        struct Pending {
            inst: InstId,
            id: ProcId,
            body: BodyId,
        }
        let mut pending: Vec<Pending> = Vec::new();
        let mut drives: Vec<(ProcId, DriveStrength)> = Vec::new();
        let mut conn_procs: Vec<(InstId, ProcId, BodyId)> = Vec::new();
        // `initial` blocks start in Verilator's order (`Design::vl_order`): the block that takes
        // an `initial` slot is another instance's, every other process keeps its place.
        let initial_at = d.vl_initial_slots();
        for &i in &self.order.clone() {
            let df = self.def(i);
            for (p, pr) in df.procs.iter_enumerated() {
                let (src, sp, pr) = match initial_at.get(&(i, p.index())) {
                    Some(&(i2, p2)) if pr.kind == ProcKind::Initial => {
                        let q = carc_ir::id::<ProcId>(p2);
                        (i2, q, &self.def(i2).procs[q])
                    }
                    _ => (i, p, pr),
                };
                let id = self.fd.procs.push(pr.clone());
                self.pmap.insert((src, sp), id);
                pending.push(Pending {
                    inst: src,
                    id,
                    body: pr.body,
                });
            }
            for (p, s) in &df.drives {
                drives.push((self.pmap[&(i, *p)], *s));
            }
            for &c in &d.insts[i].children {
                for pb in &d.insts[c].ports {
                    if let PortBinding::Connect { conn, .. } = pb {
                        if merged.contains(&(i, *conn)) {
                            continue;
                        }
                        let id = self.fd.procs.push(Process {
                            kind: ProcKind::ContAssign,
                            sens: Sensitivity::Implicit,
                            body: *conn,
                            loc: SrcLoc::NONE,
                        });
                        conn_procs.push((i, id, *conn));
                    }
                }
            }
        }
        self.fd.drives = drives;
        for (i, id, conn) in conn_procs {
            pending.push(Pending {
                inst: i,
                id,
                body: conn,
            });
        }
        for p in &pending {
            let nb = self.request(p.inst, p.body);
            self.fd.procs[p.id].body = nb;
            let mut sens = self.fd.procs[p.id].sens.clone();
            if let Sensitivity::Explicit(ev) = &mut sens {
                self.remap_event(p.inst, ev)?;
            }
            self.fd.procs[p.id].sens = sens;
        }
        // variable initialisers (the representative's)
        for &i in &self.order.clone() {
            let df = self.def(i);
            for (v, var) in df.vars.iter_enumerated() {
                if let Some(b) = var.init {
                    let r = self.find(self.node(i, v));
                    let fv = self.vmap[r].expect("mapped");
                    let nb = self.request(i, b);
                    self.fd.vars[fv].init = Some(nb);
                }
            }
        }
        // exports
        let top_def = d.insts[self.top].def;
        let mut exports: Vec<DpiExport> = d
            .exports
            .iter()
            .filter(|e| {
                !self.drop_exports || (e.pkg.is_none() && e.def.is_none_or(|x| x == top_def))
            })
            .cloned()
            .collect();
        for e in &mut exports {
            e.def = e.def.map(|_| DefId::new(0));
            e.func = self.request_func(self.top, e.func);
        }
        while let Some((i, b)) = self.queue.pop() {
            self.remap_body(i, b)?;
        }
        let mut out = d.clone();
        // The seeds of the static processes and initializer objects follow the instance tree
        // (IEEE 1800-2023 18.14.1), which this design no longer has: carry them over.
        let (pk, ik) = d.static_rng_keys();
        let mut sr = carc_ir::StaticRng::default();
        for (&(src, sp), &id) in &self.pmap {
            if let Some(k) = pk.get(&(src.index(), sp.index())) {
                sr.procs.push((0, id.index() as u32, *k));
            }
        }
        for &i in &self.order.clone() {
            for (v, var) in self.def(i).vars.iter_enumerated() {
                if var.init.is_some()
                    && let Some(k) = ik.get(&(i.index(), v.index()))
                {
                    let r = self.find(self.node(i, v));
                    let fv = self.vmap[r].expect("mapped");
                    sr.inits.push((0, fv.index() as u32, *k));
                }
            }
        }
        sr.procs.sort_unstable();
        sr.inits.sort_unstable();
        out.static_rng = Some(sr);
        let tinst = &d.insts[self.top];
        let mut defs = IndexVec::new();
        defs.push(self.fd);
        out.defs = defs;
        let mut insts = IndexVec::new();
        let ti = insts.push(Instance {
            name: tinst.name.clone(),
            def: DefId::new(0),
            parent: None,
            children: vec![],
            ports: tinst.ports.clone(),
            loc: tinst.loc,
        });
        out.insts = insts;
        out.tops = vec![ti];
        out.exports = exports;
        Ok(Flat {
            design: out,
            inlined: self.order.len() - 1,
            shared_vars: shared,
            merged_copies,
        })
    }

    /// Whole-variable `(instance, variable)` named by `p`, if it is one.
    fn whole(&self, at: InstId, p: &Place) -> Option<(InstId, VarId)> {
        match p {
            Place::Var(v) => Some((at, *v)),
            Place::Hier(path, v) => Some((self.resolve(at, path).ok()?, *v)),
            _ => None,
        }
    }

    /// Fold port connections that only copy one whole variable to another (`dst = src`, equal
    /// types, `dst` written by nothing else and without an initialiser) into one shared variable,
    /// as `V3Inline` does for a pin whose connection is a plain variable. Returns the folded
    /// connections as (parent instance, body).
    fn merge_copies(&mut self) -> Res<std::collections::HashSet<(InstId, BodyId)>> {
        let d = self.d;
        // Everything that may write a variable, by node: procedural and continuous writes,
        // aggregate targets and by-reference arguments.
        let mut writes: HashMap<usize, u32> = HashMap::new();
        for &i in &self.order {
            let mut bump = |me: &Self, p: &Place, at: InstId| {
                let mut stack = vec![p];
                while let Some(p) = stack.pop() {
                    match p {
                        Place::Var(_) | Place::Hier(..) => {
                            let r = match p {
                                Place::Var(v) => Some((at, *v)),
                                Place::Hier(path, v) => me.resolve(at, path).ok().map(|t| (t, *v)),
                                _ => None,
                            };
                            match r {
                                Some((t, v)) => *writes.entry(me.node(t, v)).or_default() += 1,
                                None => return false,
                            }
                        }
                        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => {
                            stack.push(b)
                        }
                        Place::Concat(ps) => stack.extend(ps.iter()),
                        _ => {}
                    }
                }
                true
            };
            for b in self.def(i).bodies.iter() {
                for vd in b.values.iter() {
                    let ok = match &vd.op {
                        Op::Write { place, .. } => bump(self, place, i),
                        Op::Agg { target, .. } => bump(self, target, i),
                        Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => {
                            args.iter().all(|a| match a {
                                Arg::Place(p) => bump(self, p, i),
                                _ => true,
                            })
                        }
                        _ => true,
                    };
                    if !ok {
                        return Ok(Default::default());
                    }
                }
            }
        }
        let mut out = std::collections::HashSet::new();
        for &c in &self.order.clone() {
            let Some(p) = d.insts[c].parent else { continue };
            for pb in &d.insts[c].ports {
                let PortBinding::Connect { conn, .. } = pb else {
                    continue;
                };
                let body = &self.def(p).bodies[*conn];
                let [v0, v1] = body.values.as_slice() else {
                    continue;
                };
                let (
                    Op::Read(sp),
                    Op::Write {
                        place: dp,
                        value,
                        kind: WriteKind::Blocking,
                    },
                ) = (&v0.op, &v1.op)
                else {
                    continue;
                };
                if body.values.iter_enumerated().next().map(|(id, _)| id) != Some(*value) {
                    continue;
                }
                let (Some((si, sv)), Some((di, dv))) = (self.whole(p, sp), self.whole(p, dp))
                else {
                    continue;
                };
                let (sn, dn) = (self.node(si, sv), self.node(di, dv));
                let dvar = &self.def(di).vars[dv];
                if self.find(sn) == self.find(dn)
                    || writes.get(&dn) != Some(&1)
                    || dvar.init.is_some()
                    || self.def(si).vars[sv].ty != dvar.ty
                {
                    continue;
                }
                if matches!(
                    dvar.kind,
                    VarKind::Net {
                        resolution: Resolution::Wire,
                        ..
                    }
                ) && matches!(
                    self.def(si).vars[sv].kind,
                    VarKind::Port {
                        dir: PortDir::Output
                    } | VarKind::Variable { .. }
                ) {
                    self.var_nets.push(dn);
                }
                self.union(sn, dn);
                // the folded connection no longer writes it
                writes.insert(dn, 0);
                out.insert((p, *conn));
            }
        }
        self.written = writes
            .iter()
            .filter(|(_, c)| **c > 0)
            .map(|(n, _)| *n)
            .collect();
        Ok(out)
    }

    /// The flat body for body `b` of the instance `i`, cloned and queued on first use.
    fn request(&mut self, i: InstId, b: BodyId) -> BodyId {
        if let Some(x) = self.bmap.get(&(i, b)) {
            return *x;
        }
        let nb = self.fd.bodies.push(self.def(i).bodies[b].clone());
        self.bmap.insert((i, b), nb);
        self.queue.push((i, nb));
        // `queue` holds (instance, flat body): the clone is remapped in place
        nb
    }

    fn request_func(&mut self, i: InstId, f: FuncId) -> FuncId {
        if let Some(x) = self.fmap.get(&(i, f)) {
            return *x;
        }
        let mut func = self.def(i).funcs[f].clone();
        let nf = self.fd.funcs.push(func.clone());
        self.fmap.insert((i, f), nf);
        func.body = self.request(i, func.body);
        self.fd.funcs[nf] = func;
        nf
    }

    fn var_of(&mut self, i: InstId, v: VarId) -> VarId {
        let r = {
            let n = self.node(i, v);
            self.find(n)
        };
        self.vmap[r].expect("every variable mapped")
    }

    fn remap_place(&mut self, at: InstId, p: &mut Place) -> Res<()> {
        match p {
            Place::Var(v) => *v = self.var_of(at, *v),
            Place::Hier(path, v) => {
                let t = self.resolve(at, path)?;
                *p = Place::Var(self.var_of(t, *v));
            }
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => {
                self.remap_place(at, b)?
            }
            Place::Concat(ps) => {
                for q in ps {
                    self.remap_place(at, q)?;
                }
            }
            Place::Local(_) | Place::Pkg(..) | Place::ClassField(..) | Place::ClassStatic(..) => {}
        }
        Ok(())
    }

    fn remap_event(&mut self, at: InstId, ev: &mut EventExpr) -> Res<()> {
        for t in &mut ev.terms {
            self.remap_place(at, &mut t.place)?;
            if let Some(b) = t.iff {
                t.iff = Some(self.request(at, b));
            }
        }
        Ok(())
    }

    fn remap_target(&mut self, at: InstId, t: &mut Target) {
        match t {
            Target::Func(f) => *f = self.request_func(at, *f),
            Target::Process(p) => *p = self.pmap[&(at, *p)],
            Target::Scope(s) => *s += self.scope_off[&at],
            Target::ForkChildren => {}
        }
    }

    fn remap_body(&mut self, at: InstId, nb: BodyId) -> Res<()> {
        let mut body = std::mem::replace(
            &mut self.fd.bodies[nb],
            Body {
                blocks: IndexVec::new(),
                values: IndexVec::new(),
                locals: IndexVec::new(),
                entry: BlockId::new(0),
                params: vec![],
                time_unit: None,
                no_time0: false,
            },
        );
        let suffix = self.path[&at].clone();
        for vd in body.values.iter_mut() {
            match &mut vd.op {
                Op::Read(p) | Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => {
                    self.remap_place(at, p)?
                }
                Op::Write { place, .. } => self.remap_place(at, place)?,
                Op::Agg { target, with, .. } => {
                    self.remap_place(at, target)?;
                    if let Some(b) = *with {
                        *with = Some(self.request(at, b));
                    }
                }
                Op::Call { callee, args } => {
                    match callee {
                        Callee::Func(f) => *f = self.request_func(at, *f),
                        Callee::Hier(path, f) => {
                            let t = self.resolve(at, path)?;
                            *callee = Callee::Func(self.request_func(t, *f));
                        }
                        _ => {}
                    }
                    for a in args {
                        if let Arg::Place(p) = a {
                            self.remap_place(at, p)?;
                        }
                    }
                }
                Op::SysCall(f, args) => {
                    match f {
                        SysFn::Display { fmt, .. }
                        | SysFn::SFormatF { fmt }
                        | SysFn::Severity { fmt, .. }
                            if !suffix.is_empty() =>
                        {
                            *fmt = rewrite_m(fmt, &suffix);
                        }
                        // A scoped assertion control (20.11) names the instance below the top: the
                        // label carries the path, `<path>\u{1}<label>` (`assert_ctl_get_at`).
                        SysFn::AssertCtlGet { label, .. } if !suffix.is_empty() => {
                            *label = format!("{}\u{1}{label}", suffix.trim_start_matches('.'));
                        }
                        // The per-instance FSM coverage report (`covpts::op::PT_FSM` = 68) names its
                        // instance by the path below the top, which the runtime appends to the top.
                        SysFn::Cov { op: 68, text } if !suffix.is_empty() => {
                            *text = suffix.clone();
                        }
                        // `$printtimescale` names its own module and unit, not the flat one's.
                        SysFn::PrintTimescale(paren) => {
                            let name = self.def(at).name.as_str();
                            let name = if *paren {
                                format!("({name})")
                            } else {
                                name.to_string()
                            };
                            *f = SysFn::Display {
                                kind: DisplayKind::Display,
                                fmt: format!(
                                    "Time scale of {} is {} / {}",
                                    name,
                                    scale_str(i32::from(self.def(at).time_unit.0)),
                                    scale_str(i32::from(if *paren {
                                        self.def(at).time_precision.0
                                    } else {
                                        self.d.timescale.precision.0
                                    })),
                                ),
                                fd: false,
                            };
                        }
                        _ => {}
                    }
                    for a in args {
                        if let Arg::Place(p) = a {
                            self.remap_place(at, p)?;
                        }
                    }
                }
                Op::DpiCall { args, .. } => {
                    for a in args {
                        if let Arg::Place(p) = a {
                            self.remap_place(at, p)?;
                        }
                    }
                }
                Op::Disable(t) => self.remap_target(at, t),
                Op::ScopeLeave(s) => *s += self.scope_off[&at],
                _ => {}
            }
        }
        for bl in body.blocks.iter_mut() {
            match &mut bl.term {
                Terminator::WaitCond { cond_body, .. } => *cond_body = self.request(at, *cond_body),
                Terminator::Wait { event, .. } => self.remap_event(at, event)?,
                Terminator::Disable(t) => self.remap_target(at, t),
                Terminator::ScopeEnter { scope, .. } => *scope += self.scope_off[&at],
                _ => {}
            }
        }
        // The copy keeps the unit of the instance it came from (the flat Definition has the top's).
        let (unit, top_unit) = (
            self.def(at).time_unit,
            self.d.defs[self.d.insts[self.top].def].time_unit,
        );
        if unit != top_unit {
            body.time_unit = Some(unit);
        }
        self.fd.bodies[nb] = body;
        Ok(())
    }
}

/// `1ns` style text of a time exponent (the interpreter's `scale_str`).
fn scale_str(e: i32) -> String {
    let k = e.div_euclid(3).clamp(-5, 0);
    let mag = 10i64.pow((e - 3 * k).clamp(0, 2) as u32);
    let u = ["fs", "ps", "ns", "us", "ms", "s"][(k + 5) as usize];
    format!("{mag}{u}")
}

/// Highest named-block scope number used by `df`, plus one.
fn scope_count(df: &Definition) -> u32 {
    let mut n = 0u32;
    for b in df.bodies.iter() {
        for vd in b.values.iter() {
            match &vd.op {
                Op::ScopeLeave(s) | Op::Disable(Target::Scope(s)) => n = n.max(*s + 1),
                _ => {}
            }
        }
        for bl in b.blocks.iter() {
            match &bl.term {
                Terminator::ScopeEnter { scope, .. }
                | Terminator::Disable(Target::Scope(scope)) => n = n.max(*scope + 1),
                _ => {}
            }
        }
    }
    n
}

/// Append `.path` after every `%m`/`%M` conversion of `fmt` (`%%` is skipped).
fn rewrite_m(fmt: &str, path: &str) -> String {
    let b = fmt.as_bytes();
    let mut out = String::with_capacity(fmt.len() + 16);
    let esc = path.replace('%', "%%");
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            let s = i;
            while i < b.len() && b[i] != b'%' {
                i += 1;
            }
            out.push_str(&fmt[s..i]);
            continue;
        }
        if b.get(i + 1) == Some(&b'%') {
            out.push_str("%%");
            i += 2;
            continue;
        }
        let s = i;
        i += 1;
        while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'-' | b'0' | b'.' | b'+')) {
            i += 1;
        }
        if i < b.len() {
            i += fmt[i..].chars().next().map_or(1, char::len_utf8);
        }
        out.push_str(&fmt[s..i]);
        if matches!(b.get(i - 1), Some(b'm' | b'M')) {
            out.push('.');
            out.push_str(&esc);
        }
    }
    out
}
