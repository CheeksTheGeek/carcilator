// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchical designs for tests: several Definitions, instances with port connections.
//!
//! Each Definition is a [`Spec`] (variables, processes, stimulus) plus child instances. A child
//! port is connected with a [`Conn`], lowered like the elaborator does: a body of the *parent*
//! Definition that reads the parent expression and writes the child port through
//! `Place::Hier(HierPath::child(i), port)` (input), or reads the child port and writes a parent
//! variable (output).
#![allow(dead_code)]
use super::*;

/// How one port of a child instance is connected.
#[derive(Clone, Debug)]
pub enum Conn {
    /// `child.port = expr` where `expr` is over the parent's variables (an input port).
    In(usize, E),
    /// `parent.dst = child.port` (an output port).
    Out(usize, usize),
    /// The child port is another name for the parent's variable (`PortBinding::Alias`).
    Alias(usize, usize),
}

/// One child instance.
#[derive(Clone, Debug)]
pub struct Kid {
    /// Index of the child's Definition in the `HDef` list.
    pub def: usize,
    /// Instance name.
    pub name: &'static str,
    /// Port connections.
    pub conns: Vec<Conn>,
}

/// A Definition with its children.
#[derive(Clone, Debug)]
pub struct HDef {
    pub name: &'static str,
    pub spec: Spec,
    pub kids: Vec<Kid>,
}

impl HDef {
    pub fn new(name: &'static str, spec: Spec) -> HDef {
        HDef {
            name,
            spec,
            kids: vec![],
        }
    }
    /// Add a child; returns its index (for `E::H` / `St::HBlk`).
    pub fn kid(&mut self, def: usize, name: &'static str, conns: Vec<Conn>) -> usize {
        self.kids.push(Kid { def, name, conns });
        self.kids.len() - 1
    }
}

/// A built hierarchical design.
pub struct HBuilt {
    pub d: Design,
    /// `DefId` of each `HDef`.
    pub defs: Vec<DefId>,
    /// Every instance, parent before children (depth first).
    pub insts: Vec<InstId>,
    /// Processes of each `HDef`, in `Spec::procs` order (stimulus last).
    pub procs: Vec<Vec<ProcId>>,
    /// `VarId`s of each `HDef`.
    pub vars: Vec<Vec<VarId>>,
}

impl HBuilt {
    /// The `n`-th instance (in depth-first order) of Definition `hdef`.
    pub fn inst_of(&self, hdef: usize, n: usize) -> InstId {
        self.insts
            .iter()
            .copied()
            .filter(|i| self.d.insts[*i].def == self.defs[hdef])
            .nth(n)
            .expect("instance")
    }
}

/// Build the design whose single top instance is of `defs[top]`.
pub fn build_h(hd: &[HDef], top: usize) -> HBuilt {
    let mut d = Design::new();
    let decl: Vec<_> = hd
        .iter()
        .map(|h| declare(&mut d, h.name, &h.spec))
        .collect();
    let info: Vec<Vec<(TypeId, u32)>> = decl
        .iter()
        .map(|(_, _, tys, ws)| tys.iter().copied().zip(ws.iter().copied()).collect())
        .collect();
    // parent Definition of each Definition (for `E::Up`)
    let mut parent_of: Vec<Option<usize>> = vec![None; hd.len()];
    for (pi, h) in hd.iter().enumerate() {
        for k in &h.kids {
            match parent_of[k.def] {
                None => parent_of[k.def] = Some(pi),
                // `E::Up` is typed after the first parent; a second parent with different
                // variables makes the reference "variant" (see carc_analyze::global).
                Some(_) => {}
            }
        }
    }
    let mut defs_out: Vec<Definition> = Vec::new();
    let mut procs_out: Vec<Vec<ProcId>> = Vec::new();
    let mut vars_out: Vec<Vec<VarId>> = Vec::new();
    // ports of the kids of each Definition
    let mut kid_ports: Vec<Vec<Vec<PortBinding>>> = Vec::new();
    for (di, h) in hd.iter().enumerate() {
        let (mut def, ids, tys, widths) = decl[di].clone();
        let kids_info: Vec<Vec<(TypeId, u32)>> =
            h.kids.iter().map(|k| info[k.def].clone()).collect();
        let up: Vec<(TypeId, u32)> = parent_of[di].map(|p| info[p].clone()).unwrap_or_default();
        let c = Ctx {
            ids: &ids,
            tys: &tys,
            widths: &widths,
            kids: &kids_info,
            up: &up,
        };
        let procs = lower_procs(&mut d, &mut def, &h.spec, &c);
        let mut all_ports = Vec::new();
        for (ci, k) in h.kids.iter().enumerate() {
            let mut ports = Vec::new();
            for cn in &k.conns {
                match cn {
                    Conn::In(port, e) => {
                        let mut b = BodyBuilder::new(&mut d.types);
                        let v = emit(&mut b, &c, e);
                        let v = fit(&mut b, v, info[k.def][*port].1);
                        b.assign(
                            Place::Hier(HierPath::child(ci as u32), VarId::new(*port)),
                            v,
                        );
                        b.ret(None);
                        let conn = def.bodies.push(b.finish());
                        ports.push(PortBinding::Connect {
                            port: VarId::new(*port),
                            conn,
                        });
                    }
                    Conn::Out(port, dst) => {
                        let mut b = BodyBuilder::new(&mut d.types);
                        let r = b.read(
                            Place::Hier(HierPath::child(ci as u32), VarId::new(*port)),
                            info[k.def][*port].0,
                        );
                        let r = fit(&mut b, r, widths[*dst]);
                        b.assign(Place::Var(ids[*dst]), r);
                        b.ret(None);
                        let conn = def.bodies.push(b.finish());
                        ports.push(PortBinding::Connect {
                            port: VarId::new(*port),
                            conn,
                        });
                    }
                    Conn::Alias(port, pvar) => ports.push(PortBinding::Alias {
                        port: VarId::new(*port),
                        target: HierPlace {
                            path: HierPath::here(),
                            var: ids[*pvar],
                        },
                    }),
                }
            }
            all_ports.push(ports);
        }
        kid_ports.push(all_ports);
        defs_out.push(def);
        procs_out.push(procs);
        vars_out.push(ids);
    }
    let defs: Vec<DefId> = defs_out.into_iter().map(|df| d.defs.push(df)).collect();
    let mut insts = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn make(
        d: &mut Design,
        hd: &[HDef],
        defs: &[DefId],
        kid_ports: &[Vec<Vec<PortBinding>>],
        insts: &mut Vec<InstId>,
        di: usize,
        name: &str,
        parent: Option<InstId>,
        ports: Vec<PortBinding>,
    ) -> InstId {
        let id = d.insts.push(Instance {
            name: Symbol::new(name),
            def: defs[di],
            parent,
            children: vec![],
            ports,
            loc: SrcLoc::NONE,
        });
        insts.push(id);
        for (ci, k) in hd[di].kids.iter().enumerate() {
            let c = make(
                d,
                hd,
                defs,
                kid_ports,
                insts,
                k.def,
                k.name,
                Some(id),
                kid_ports[di][ci].clone(),
            );
            d.insts[id].children.push(c);
        }
        id
    }
    let t = make(
        &mut d,
        hd,
        &defs,
        &kid_ports,
        &mut insts,
        top,
        hd[top].name,
        None,
        vec![],
    );
    d.tops.push(t);
    verify(&d).expect("design verifies");
    HBuilt {
        d,
        defs,
        insts,
        procs: procs_out,
        vars: vars_out,
    }
}

/// Run a hierarchical design in both modes; assert identical output, status and final state.
pub fn same_h(name: &str, b: &HBuilt) -> (Schedule, Outcome) {
    let (_, s) = sched_of(&b.d);
    let a = run_default(&b.d, RtOptions::default());
    let c = run_sched(&b.d, RtOptions::default(), s.clone());
    assert!(
        !matches!(a.status, ExitStatus::Error(_)),
        "{name}: default mode failed: {:?}",
        a.status
    );
    assert_eq!(a.status, c.status, "{name}: exit status");
    assert_eq!(a.out, c.out, "{name}: output");
    assert_eq!(a.state, c.state, "{name}: final state");
    (s, a)
}
