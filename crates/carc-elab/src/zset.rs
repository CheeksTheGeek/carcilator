// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Which nets must keep their four-state type in a two-state design.
//!
//! A design with tri-state constructs used to elaborate a second time with *every* net four-state
//! (`Mode::nets4`), so one `assign pad = oe ? d : 1'bz` made thousands of unrelated nets four-state
//! and kept the static path (two-state values only) from taking any of the design. Z can only reach
//! a net from a real source, so the second pass keeps four-state types for the nets that can carry
//! it: the sources themselves (nets declared `tri*`/`trireg`, `inout` ports, nets or assigns with a
//! drive strength, gates and UDPs with Z outputs or pulls, assigns with a Z literal) and everything
//! reachable from them through continuous assigns, port connections and port aliases (a fixed
//! point over the net graph, computed on the IR of the first pass). The first pass is two-state, so
//! its structure (definition and process indices, variable names) is what the second pass looks
//! the answer up by.
//!
//! Z does not flow through a procedural block or a two-state variable (they were never four-state
//! in this mode), so those are not edges.

use carc_ir::{Design, HierPath, HierRoot, Idx, InstId, Op, Place, PortBinding, VarId};
use std::collections::{HashMap, HashSet};

/// Z sources recorded while the first pass collected the design.
#[derive(Default, Clone, Debug)]
pub(crate) struct ZSeeds {
    /// Nets and `inout` ports by declaration: (definition, variable name).
    pub decl: Vec<(usize, String)>,
    /// Processes that are sources: (definition, process index).
    pub procs: Vec<(usize, usize)>,
    /// Every variable the second pass would type with `keep4(true)`: (definition, name).
    pub cand: HashSet<(usize, String)>,
    /// Plain variables that carry Z only through continuous assigns and port connections: a
    /// procedural block neither reads Z out of them nor writes it into them.
    pub var_cand: HashSet<(usize, String)>,
    /// Variables that a procedural assignment drives with a Z literal, as (definition, path from
    /// it, variable): they become resolved nets with one driver per process (V3Tristate,
    /// `VarAttrs::proc_tri`).
    pub ptv_raw: Vec<(usize, Option<HierPath>, VarId)>,
}

/// The nets and processes that need four-state expressions in the second pass.
#[derive(Default, Debug)]
pub(crate) struct ZSet {
    /// (definition index, variable name).
    pub nets: HashSet<(usize, String)>,
    /// Processes (definition index, process index) that write a net of `nets` or are sources.
    pub procs: HashSet<(usize, usize)>,
    /// The variables of `ZSeeds::ptv` (definition, name) the second pass converts to nets.
    pub ptv: HashSet<(usize, String)>,
    /// Variable initialisers (definition index, variable index) that case-compare a net holding
    /// Z (`logic b = 1'bz === a[1];`): the second pass keeps them four-state.
    pub inits: HashSet<(usize, usize)>,
}

type Node = (InstId, VarId);

/// A place's variable root, with the hierarchical path when it has one.
fn roots(p: &Place, out: &mut Vec<Ref>) {
    match p {
        Place::Var(v) => out.push((None, *v)),
        Place::Hier(h, v) => out.push((Some(h.clone()), *v)),
        Place::Index(b, _) | Place::Slice(b, _, _, _) | Place::Field(b, _) => roots(b, out),
        Place::Concat(ps) => ps.iter().for_each(|q| roots(q, out)),
        Place::Local(_) | Place::Pkg(..) | Place::ClassField(..) | Place::ClassStatic(..) => {}
    }
}

fn resolve(d: &Design, from: InstId, path: &HierPath) -> Option<InstId> {
    let mut cur = match path.root {
        HierRoot::Up(n) => {
            let mut c = from;
            for _ in 0..n {
                c = d.insts[c].parent?;
            }
            c
        }
        HierRoot::Top(n) => *d.tops.get(n as usize)?,
    };
    for s in &path.steps {
        cur = *d.insts[cur].children.get(*s as usize)?;
    }
    Some(cur)
}

/// A variable with the hierarchical path that reaches it (`None`: the instance's own).
type Ref = (Option<HierPath>, VarId);

/// Reads and writes of a body.
type Io = (Vec<Ref>, Vec<Ref>);

/// Reads and writes of a body as (path, variable) pairs.
fn body_io(b: &carc_ir::Body) -> Io {
    let (mut rd, mut wr) = (Vec::new(), Vec::new());
    for v in &b.values {
        match &v.op {
            Op::Read(p) => roots(p, &mut rd),
            Op::Write { place, .. } => roots(place, &mut wr),
            _ => {}
        }
    }
    (rd, wr)
}

/// The variables (definition, name) that procedural blocks drive with Z, at the storage that
/// holds them: the recorded variable, followed through interface-port aliases to the interface's
/// own variable. Only plain variables and ports of bit-vector type become nets.
fn ptv_set(d: &Design, seeds: &ZSeeds) -> HashSet<(usize, String)> {
    let mut alias: HashMap<Node, Node> = HashMap::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        for &c in &inst.children {
            for pb in &d.insts[c].ports {
                if let PortBinding::Alias { port, target } = pb
                    && let Some(t) = resolve(d, iid, &target.path)
                {
                    alias.insert((c, *port), (t, target.var));
                }
            }
        }
    }
    let mut out = HashSet::new();
    for (di, h, v) in &seeds.ptv_raw {
        for (iid, inst) in d.insts.iter_enumerated() {
            if inst.def.index() != *di {
                continue;
            }
            let inst = match h {
                None => Some(iid),
                Some(p) => resolve(d, iid, p),
            };
            let Some(mut cur) = inst.map(|i| (i, *v)) else {
                continue;
            };
            for _ in 0..64 {
                match alias.get(&cur) {
                    Some(t) => cur = *t,
                    None => break,
                }
            }
            let def = &d.defs[d.insts[cur.0].def];
            let var = &def.vars[cur.1];
            if matches!(
                var.kind,
                carc_ir::VarKind::Variable { .. } | carc_ir::VarKind::Port { .. }
            ) && d.types.is_bits(var.ty)
            {
                out.insert((d.insts[cur.0].def.index(), var.name.as_str().to_string()));
            }
        }
    }
    out
}

pub(crate) fn compute(d: &Design, seeds: &ZSeeds) -> ZSet {
    let name_of = |inst: InstId, v: VarId| -> (usize, String) {
        let def = d.insts[inst].def;
        (def.index(), d.defs[def].vars[v].name.as_str().to_string())
    };
    let ptv = ptv_set(d, seeds);
    let cand = |n: Node| {
        let k = name_of(n.0, n.1);
        seeds.cand.contains(&k) || seeds.var_cand.contains(&k)
    };
    let is_var = |n: Node| {
        let k = name_of(n.0, n.1);
        seeds.var_cand.contains(&k) && !ptv.contains(&k)
    };
    let resolve_node = |from: InstId, h: &Option<HierPath>, v: VarId| -> Option<Node> {
        let inst = match h {
            None => from,
            Some(p) => resolve(d, from, p)?,
        };
        Some((inst, v))
    };
    // flow edges: a value read from `r` can reach `w`
    let mut succ: HashMap<Node, Vec<Node>> = HashMap::new();
    let mut alias: Vec<(Node, Node)> = Vec::new();
    // per (definition, process): the instances' written nodes, for the seed processes and the
    // final process set
    let mut proc_writes: HashMap<(usize, usize), Vec<Node>> = HashMap::new();
    let mut seed_nodes: Vec<Node> = Vec::new();
    let by_def: HashMap<usize, Vec<InstId>> = {
        let mut m: HashMap<usize, Vec<InstId>> = HashMap::new();
        for (iid, inst) in d.insts.iter_enumerated() {
            m.entry(inst.def.index()).or_default().push(iid);
        }
        m
    };
    let seed_procs: HashSet<(usize, usize)> = seeds.procs.iter().copied().collect();
    let mut add_flow = |from: InstId, io: &Io, proc_key: Option<(usize, usize)>, cont: bool| {
        // a procedural block does not move Z through a plain variable
        let ok = |n: &Node| cand(*n) && (cont || !is_var(*n));
        let rd: Vec<Node> =
            io.0.iter()
                .filter_map(|(h, v)| resolve_node(from, h, *v))
                .filter(|n| ok(n))
                .collect();
        let wr: Vec<Node> =
            io.1.iter()
                .filter_map(|(h, v)| resolve_node(from, h, *v))
                .filter(|n| ok(n))
                .collect();
        for w in &wr {
            for r in &rd {
                succ.entry(*r).or_default().push(*w);
            }
        }
        if let Some(k) = proc_key {
            proc_writes.entry(k).or_default().extend(wr.iter().copied());
            if seed_procs.contains(&k) {
                seed_nodes.extend(wr);
            }
        }
    };
    // procedural blocks that compare with `===`/`!==`/`==?`: (definition, process) -> the nodes
    // they read. One that reads a node holding Z must see it four-state.
    let mut case_readers: HashMap<(usize, usize), Vec<Node>> = HashMap::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        let def = &d.defs[inst.def];
        // bodies are scanned once per instance (the hierarchical paths resolve per instance);
        // `io` is cheap compared with elaboration
        for (pi, p) in def.procs.iter_enumerated() {
            let io = body_io(&def.bodies[p.body]);
            if p.kind != carc_ir::ProcKind::ContAssign
                && def.bodies[p.body].values.iter().any(|v| {
                    matches!(
                        v.op,
                        Op::Bin(
                            carc_ir::BinOp::CaseEq
                                | carc_ir::BinOp::CaseNe
                                | carc_ir::BinOp::WildEq
                                | carc_ir::BinOp::WildNe,
                            ..
                        )
                    )
                })
            {
                let rd = io.0.iter().filter_map(|(h, v)| resolve_node(iid, h, *v));
                case_readers
                    .entry((inst.def.index(), pi.index()))
                    .or_default()
                    .extend(rd.filter(|n| cand(*n)));
            }
            add_flow(
                iid,
                &io,
                Some((inst.def.index(), pi.index())),
                p.kind == carc_ir::ProcKind::ContAssign,
            );
        }
        for &c in &inst.children {
            for pb in &d.insts[c].ports {
                match pb {
                    PortBinding::Connect { conn, .. } => {
                        let io = body_io(&def.bodies[*conn]);
                        add_flow(iid, &io, None, true);
                    }
                    PortBinding::Alias { port, target } => {
                        if let Some(t) = resolve_node(iid, &Some(target.path.clone()), target.var) {
                            alias.push(((c, *port), t));
                        }
                    }
                    PortBinding::Unconnected { .. } => {}
                }
            }
        }
    }
    for (a, b) in &alias {
        succ.entry(*a).or_default().push(*b);
        succ.entry(*b).or_default().push(*a);
    }
    for (di, name) in seeds.decl.iter().chain(ptv.iter()) {
        for &i in by_def.get(di).into_iter().flatten() {
            if let Some(v) = d.defs[d.insts[i].def]
                .vars
                .iter_enumerated()
                .find(|(_, x)| x.name.as_str() == name)
                .map(|(v, _)| v)
            {
                seed_nodes.push((i, v));
            }
        }
    }
    // reachability
    let mut hot: HashSet<Node> = HashSet::new();
    let mut work = seed_nodes;
    while let Some(n) = work.pop() {
        if !hot.insert(n) {
            continue;
        }
        work.extend(succ.get(&n).into_iter().flatten().copied());
    }
    // the type is per definition; aliased ends must share it
    let mut nets: HashSet<(usize, String)> = hot.iter().map(|n| name_of(n.0, n.1)).collect();
    loop {
        let before = nets.len();
        for (a, b) in &alias {
            let (ka, kb) = (name_of(a.0, a.1), name_of(b.0, b.1));
            if nets.contains(&ka) || nets.contains(&kb) {
                nets.insert(ka);
                nets.insert(kb);
            }
        }
        if nets.len() == before {
            break;
        }
    }
    let mut procs: HashSet<(usize, usize)> = seed_procs;
    for (k, ws) in &proc_writes {
        if ws.iter().any(|n| nets.contains(&name_of(n.0, n.1))) {
            procs.insert(*k);
        }
    }
    // a procedural block that case-compares a net or variable that can hold Z
    for (k, rd) in &case_readers {
        if rd.iter().any(|n| nets.contains(&name_of(n.0, n.1))) {
            procs.insert(*k);
        }
    }
    // a variable initialiser that case-compares a net or variable that can hold Z
    let mut inits: HashSet<(usize, usize)> = HashSet::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        let def = &d.defs[inst.def];
        for (vid, v) in def.vars.iter_enumerated() {
            let Some(b) = v.init else { continue };
            let body = &def.bodies[b];
            let case_cmp = body.values.iter().any(|x| {
                matches!(
                    x.op,
                    Op::Bin(
                        carc_ir::BinOp::CaseEq
                            | carc_ir::BinOp::CaseNe
                            | carc_ir::BinOp::WildEq
                            | carc_ir::BinOp::WildNe,
                        ..
                    )
                )
            });
            if case_cmp
                && body_io(body)
                    .0
                    .iter()
                    .filter_map(|(h, r)| resolve_node(iid, h, *r))
                    .any(|n| nets.contains(&name_of(n.0, n.1)))
            {
                inits.insert((inst.def.index(), vid.index()));
            }
        }
    }
    ZSet {
        nets,
        procs,
        ptv,
        inits,
    }
}
