// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Whole-design driver: runs every analysis per Definition, in parallel across Definitions.

use crate::activity::{ActivityOptions, ActivityPlan};
use crate::arcs::Arcs;
use crate::comb::CombGraph;
use crate::domains::Domains;
use crate::drivers::Drivers;
use crate::footprint::{Env, Summaries, discover_funcs, for_each_place, solve_summaries};
use crate::global::GlobalView;
use crate::layout::Layout;
use crate::slots::{Ctx, SlotTable};
use crate::units::{Unit, UnitId, UnitOrigin, analyze_conn, analyze_proc};
use carc_ir::*;
use rayon::prelude::*;
use std::collections::HashSet;

/// Options.
#[derive(Clone, Copy, Debug)]
pub struct AnalysisOptions {
    /// Use rayon across Definitions and across the processes of a large Definition.
    pub parallel: bool,
    /// Activity partition tuning.
    pub activity: ActivityOptions,
    /// Build [`DefAnalysis::arcs`] (each state element's combinational cone and leaves). Nothing
    /// in the generators reads them, and they cost memory quadratic in the design (HammerBlade
    /// 16x8: 1.69 M state units, killed at 40 GB), so [`AnalysisOptions::lean`] leaves them out.
    pub arcs: bool,
}

impl AnalysisOptions {
    /// What the code generators use: no arcs, unless `CARC_ARCS=1` asks for them (A/B switch).
    pub fn lean() -> Self {
        AnalysisOptions {
            arcs: std::env::var_os("CARC_ARCS").is_some(),
            ..Default::default()
        }
    }
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        AnalysisOptions {
            parallel: true,
            activity: ActivityOptions::default(),
            arcs: true,
        }
    }
}

/// Every analysis of one Definition.
#[derive(Clone, Debug)]
pub struct DefAnalysis {
    /// The Definition.
    pub def: DefId,
    /// Its storage roots.
    pub slots: SlotTable,
    /// Transitive function summaries.
    pub summaries: Summaries,
    /// Processes and port connections.
    pub units: IndexVec<UnitId, Unit>,
    /// Who writes what.
    pub drivers: Drivers,
    /// Clock domains.
    pub domains: Domains,
    /// The combinational graph with its loops.
    pub comb: CombGraph,
    /// State elements with their cones.
    pub arcs: Arcs,
    /// Activity partitions.
    pub activity: ActivityPlan,
}

impl DefAnalysis {
    /// Unit of a process.
    pub fn unit_of_proc(&self, p: ProcId) -> Option<UnitId> {
        self.units
            .iter_enumerated()
            .find(|(_, u)| u.origin == UnitOrigin::Proc(p))
            .map(|(i, _)| i)
    }
}

/// An input port that is driven from outside and also written inside its own Definition.
#[derive(Clone, Debug)]
pub struct PortConflict {
    /// An instance exhibiting it.
    pub inst: InstId,
    /// The port.
    pub port: VarId,
    /// The writers inside the child Definition.
    pub units: Vec<UnitId>,
}

/// Result for a whole design.
#[derive(Clone, Debug)]
pub struct Analysis {
    /// Per Definition.
    pub defs: IndexVec<DefId, DefAnalysis>,
    /// Cross-instance driver conflicts.
    pub port_conflicts: Vec<PortConflict>,
    /// Every instance's units in one storage space (cells), with design-wide drivers and
    /// combinational graph.
    pub global: GlobalView,
}

/// Analyse every Definition of the design.
pub fn analyze_design(d: &Design, opts: AnalysisOptions) -> Analysis {
    let layout = Layout::new(&d.types);
    let ids: Vec<DefId> = d.defs.indices().collect();
    let results: Vec<DefAnalysis> = if opts.parallel {
        ids.par_iter()
            .map(|&id| analyze_def(d, &layout, id, opts))
            .collect()
    } else {
        ids.iter()
            .map(|&id| analyze_def(d, &layout, id, opts))
            .collect()
    };
    let mut defs = IndexVec::new();
    for r in results {
        defs.push(r);
    }
    let mut port_conflicts = Vec::new();
    let mut seen: HashSet<(DefId, VarId)> = HashSet::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        let da = &defs[inst.def];
        for pb in &inst.ports {
            let port = match pb {
                PortBinding::Connect { port, .. } | PortBinding::Alias { port, .. } => *port,
                PortBinding::Unconnected { .. } => continue,
            };
            let v = &d.defs[inst.def].vars[port];
            if !matches!(
                v.kind,
                VarKind::Port {
                    dir: PortDir::Input
                }
            ) {
                continue;
            }
            let slot = da.slots.var(port);
            let mut us: Vec<UnitId> = da.drivers.of_slot(slot).iter().map(|e| e.unit).collect();
            us.sort_unstable();
            us.dedup();
            if !us.is_empty() && seen.insert((inst.def, port)) {
                port_conflicts.push(PortConflict {
                    inst: iid,
                    port,
                    units: us,
                });
            }
        }
    }
    let global = GlobalView::build(d, &defs, opts.parallel);
    Analysis {
        defs,
        port_conflicts,
        global,
    }
}

/// Analyse one Definition.
pub fn analyze_def(d: &Design, layout: &Layout, def: DefId, opts: AnalysisOptions) -> DefAnalysis {
    let df = &d.defs[def];
    let mut slots = SlotTable::new(d, layout, def);
    // Function discovery over all bodies of the Definition.
    let roots: Vec<(&Body, Ctx)> = df.bodies.iter().map(|b| (b, Ctx::Def)).collect();
    let fenv = Env {
        d,
        def,
        layout,
        slots: &slots,
    };
    let order = discover_funcs(fenv, &roots);
    // Intern every slot before any scan.
    for b in df.bodies.iter() {
        for_each_place(b, &mut |p| slots.intern_root(d, layout, Ctx::Def, p));
    }
    for k in &order {
        if let Ctx::Pkg(pk) = k.0 {
            let pkg = &d.packages[pk];
            if let Some(body) = pkg.funcs.get(k.1).and_then(|f| pkg.bodies.get(f.body)) {
                for_each_place(body, &mut |p| slots.intern_root(d, layout, Ctx::Pkg(pk), p));
            }
        }
    }
    let env = Env {
        d,
        def,
        layout,
        slots: &slots,
    };
    let summaries = solve_summaries(env, &order);

    // Units.
    let mut conns: Vec<(BodyId, InstId, VarId)> = Vec::new();
    let mut seen_conn: HashSet<BodyId> = HashSet::new();
    for inst in d.insts.iter().filter(|i| i.def == def) {
        for &c in &inst.children {
            for pb in &d.insts[c].ports {
                if let PortBinding::Connect { port, conn } = pb
                    && seen_conn.insert(*conn)
                {
                    conns.push((*conn, c, *port));
                }
            }
        }
    }
    let proc_ids: Vec<ProcId> = df.procs.indices().collect();
    let par = opts.parallel && proc_ids.len() > 256;
    let mut proc_units: Vec<Unit> = if par {
        proc_ids
            .par_iter()
            .map(|&p| analyze_proc(env, &summaries, &df.procs[p], p))
            .collect()
    } else {
        proc_ids
            .iter()
            .map(|&p| analyze_proc(env, &summaries, &df.procs[p], p))
            .collect()
    };
    let conn_units: Vec<Unit> = conns
        .iter()
        .map(|&(b, c, port)| {
            analyze_conn(
                env,
                &summaries,
                UnitOrigin::Conn {
                    body: b,
                    child: c,
                    port,
                },
                &df.bodies[b],
            )
        })
        .collect();
    proc_units.extend(conn_units);
    let mut units: IndexVec<UnitId, Unit> = IndexVec::new();
    for u in proc_units {
        units.push(u);
    }

    crate::units::promote_level_latches(env, &mut units);
    let drivers = Drivers::build(&units, &slots);
    let domains = Domains::build(env, &summaries, &mut units, &drivers);
    let mut comb = CombGraph::build(&units);
    comb.rank_candidates(|s| slots.slots[s].bits);
    let arcs = if opts.arcs {
        Arcs::build(&units, &comb, opts.parallel)
    } else {
        Arcs::default()
    };
    let activity = ActivityPlan::build(&units, &comb, &domains, opts.activity);
    DefAnalysis {
        def,
        slots,
        summaries,
        units,
        drivers,
        domains,
        comb,
        arcs,
        activity,
    }
}
