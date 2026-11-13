// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The whole-design soundness rule of static concurrent assertions (`docs/spikes/v9-svast2.md`).
//!
//! The elaborator lowers a single-clock concurrent assertion as a *static clocked unit* that reads
//! the variables of the property itself at the clock edge, instead of Preponed shadows
//! (`docs/spikes/v9-svast.md`). IEEE 1800-2023 16.5.1 defines the sampled value as the value in the
//! Preponed region, i.e. at the start of the time step. The live read is that value only if nothing
//! changes the variable in the time step before the clocked group of the edge runs. Which writers
//! can do that is a property of the whole design, which is why the check runs after elaboration,
//! over the [`GlobalView`] (every instance's units in one storage space), and a failing assertion
//! is elaborated again with the shadow lowering.
//!
//! # The rule
//!
//! Cell-granular, over the cells of the global view. A unit *family* is the assertion's clocked
//! unit and the clocked units of its `$past`/`$rose`/... chains; they write only variables of their
//! own (the *family cells*).
//!
//! * **Late cells.** A change of the cell can happen after the first Active/Inactive region of a
//!   time step has drained: it is written non-blockingly by any unit, or blockingly by an
//!   edge-triggered unit or by a Reactive/Observed/Postponed process, or by a unit that waits on a
//!   named event; and, transitively, every cell written by a unit that reads a late cell.
//! * **Unstable cells.** A change of the cell can happen in the Active/Inactive region of a time
//!   step, i.e. possibly before a clocked group of that time step runs: it is written blockingly
//!   by an `initial`/delay-timed/edge-triggered process (not by a Preponed/Reactive/Observed/
//!   Postponed/final process, which run outside the window), written by a delayed non-blocking
//!   assignment (it lands in the Active region of a later time step), forced, or written by a
//!   unit that waits on a named event; and, transitively, every cell written by a combinational
//!   unit (continuous assignment, `always_comb`/`always @*`, port connection) that reads an
//!   unstable cell.
//!
//! A family is sound iff every one of its units has
//!
//! 1. a clock that is not late: the edge happens in the first Active region of its time step, so
//!    every non-blocking assignment of the step commits after the clocked group has read (the static
//!    schedule runs the group before the commit of the edge), and
//! 2. no unstable data cell: every cell it reads as data and that is not a family cell. A cell the
//!    unit only waits on (the clock) is not data; a clock read as data is, and is unstable whenever a
//!    process drives it.
//!
//! then the value read at the edge is the value the cell had at the start of the time step (cells
//! that only non-blocking assignments and combinational logic of such cells change are settled by
//! the commit of an earlier time step; values changed from outside between evaluations, i.e. top
//! inputs, are in place before the step starts, as they are for the Preponed process).
//!
//! Anything the analysis cannot see disqualifies: a unit with an incomplete footprint or a DPI call
//! with unbounded reach anywhere in the design (it may write any variable), a unit touching package,
//! class, unresolved or variant storage, a family without clock cells.
//!
//! Known gap (documented, not closed): at time 0 a combinational value may still be unsettled when
//! a clock edge occurs in the first time step; the shadow lowering reads the initial value there, the
//! live read the settled one.

use crate::access::AccessSet;
use crate::design::Analysis;
use crate::global::{CellId, CellKind, GlobalView, UnitRef};
use crate::units::{UnitClass, UnitId, UnitOrigin};
use carc_ir::*;

/// One static concurrent assertion of a Definition: the process items it came from and the
/// processes of its family (the clocked unit and its sampled-value chains).
#[derive(Clone, Debug)]
pub struct StaticSite {
    /// The Definition.
    pub def: DefId,
    /// The item of the Definition the assertion was lowered from (the elaborator's key).
    pub item: usize,
    /// The family's processes.
    pub procs: Vec<ProcId>,
}

/// Per Definition facts that need the IR bodies.
struct DefFacts {
    /// A delayed non-blocking assignment exists in some body of the Definition.
    delayed_nba: bool,
    /// Per process: the body waits on a named event.
    event_wait: Vec<bool>,
}

fn def_facts(d: &Design, def: DefId) -> DefFacts {
    let df = &d.defs[def];
    let delayed_nba = df.bodies.iter().any(|b| {
        b.values.iter().any(|v| {
            matches!(
                v.op,
                Op::Write {
                    kind: WriteKind::NonBlocking { delay: Some(_) },
                    ..
                }
            )
        })
    });
    let event_wait = df
        .procs
        .iter()
        .map(|p| {
            df.bodies[p.body].blocks.iter().any(|b| match &b.term {
                Terminator::Wait { event, .. } => event.terms.iter().any(|t| t.edge == Edge::Event),
                _ => false,
            }) || matches!(&p.sens, Sensitivity::Explicit(e) if e.terms.iter().any(|t| t.edge == Edge::Event))
        })
        .collect();
    DefFacts {
        delayed_nba,
        event_wait,
    }
}

fn cells(s: &AccessSet) -> impl Iterator<Item = CellId> + '_ {
    let mut last = None;
    s.iter().filter_map(move |a| {
        if last == Some(a.slot) {
            None
        } else {
            last = Some(a.slot);
            Some(a.slot)
        }
    })
}

/// The `(definition, item)` pairs of the static assertions that are not sound over the whole
/// design (see the module docs): the elaborator lowers them with the Preponed shadows.
pub fn unsound_sites(d: &Design, a: &Analysis, sites: &[StaticSite]) -> Vec<(DefId, usize)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let g: &GlobalView = &a.global;
    let nu = g.units.len();
    let nc = g.ncells();
    let facts: Vec<DefFacts> = d.defs.indices().map(|id| def_facts(d, id)).collect();

    // --- Seeds ---
    let mut late = vec![false; nc];
    let mut unstable = vec![false; nc];
    let mut unknown_writer = false;
    let mut late_q: Vec<usize> = Vec::new();
    let mut unst_q: Vec<usize> = Vec::new();
    let mark = |v: &mut Vec<bool>, q: &mut Vec<usize>, c: CellId| {
        if !v[c.index()] {
            v[c.index()] = true;
            q.push(c.index());
        }
    };
    // Per unit: comb-like (propagates unstable), and CSR of the cells it reads (reader index).
    let mut comb_like = vec![false; nu];
    let mut read_count = vec![0u32; nc + 1];
    for gi in 0..nu {
        let gid = UnitId::new(gi);
        let r = g.unit_ref(gid);
        let u = &g.units[gid];
        let def = d.insts[r.inst].def;
        let kind = match u.origin {
            UnitOrigin::Proc(p) => Some(d.defs[def].procs[p].kind),
            UnitOrigin::Conn { .. } => None,
        };
        let ev_wait = match u.origin {
            UnitOrigin::Proc(p) => facts[def.index()].event_wait[p.index()],
            UnitOrigin::Conn { .. } => false,
        };
        let outside_window = matches!(
            kind,
            Some(ProcKind::Preponed | ProcKind::Reactive | ProcKind::Observed | ProcKind::Postponed)
        ) || u.class == UnitClass::Final;
        let late_kind = matches!(
            kind,
            Some(ProcKind::Reactive | ProcKind::Observed | ProcKind::Postponed)
        );
        let is_comb = u.class.is_comb_like();
        comb_like[gi] = is_comb && !outside_window;
        if u.incomplete || u.flags.dpi || u.flags.opaque_calls {
            unknown_writer = true;
        }
        for c in cells(&u.reads) {
            read_count[c.index() + 1] += 1;
        }
        for c in cells(&u.writes_nba) {
            mark(&mut late, &mut late_q, c);
            if facts[def.index()].delayed_nba {
                mark(&mut unstable, &mut unst_q, c);
            }
        }
        let edge_unit = matches!(u.class, UnitClass::Clocked | UnitClass::Hybrid);
        if late_kind || edge_unit || ev_wait {
            for c in cells(&u.writes_blk) {
                mark(&mut late, &mut late_q, c);
            }
        }
        if (!outside_window && !is_comb) || ev_wait {
            for c in cells(&u.writes_blk) {
                mark(&mut unstable, &mut unst_q, c);
            }
        }
        if ev_wait {
            for c in cells(&u.writes_nba) {
                mark(&mut unstable, &mut unst_q, c);
            }
        }
        for c in cells(&u.forced) {
            mark(&mut late, &mut late_q, c);
            mark(&mut unstable, &mut unst_q, c);
        }
    }
    // Reader index: cell -> units reading it.
    for i in 0..nc {
        read_count[i + 1] += read_count[i];
    }
    let mut fill = read_count.clone();
    let mut readers = vec![0u32; read_count[nc] as usize];
    for gi in 0..nu {
        for c in cells(&g.units[UnitId::new(gi)].reads) {
            let p = &mut fill[c.index()];
            readers[*p as usize] = gi as u32;
            *p += 1;
        }
    }
    let readers_of = |c: usize| &readers[read_count[c] as usize..read_count[c + 1] as usize];

    // --- Propagation ---
    let mut unit_late = vec![false; nu];
    while let Some(c) = late_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            if std::mem::replace(&mut unit_late[ui], true) {
                continue;
            }
            let u = &g.units[UnitId::new(ui)];
            for w in cells(&u.writes) {
                mark(&mut late, &mut late_q, w);
            }
        }
    }
    let mut unit_unst = vec![false; nu];
    while let Some(c) = unst_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            if !comb_like[ui] || std::mem::replace(&mut unit_unst[ui], true) {
                continue;
            }
            let u = &g.units[UnitId::new(ui)];
            for w in cells(&u.writes) {
                mark(&mut unstable, &mut unst_q, w);
            }
        }
    }

    // --- The sites ---
    let mut by_def: Vec<Vec<InstId>> = vec![Vec::new(); d.defs.len()];
    for (iid, inst) in d.insts.iter_enumerated() {
        by_def[inst.def.index()].push(iid);
    }
    let mut out = Vec::new();
    for s in sites {
        let ok = !unknown_writer
            && by_def[s.def.index()].iter().all(|&inst| {
                let fam: Vec<UnitId> = s
                    .procs
                    .iter()
                    .map(|p| g.gid(UnitRef { inst, unit: UnitId::new(p.index()) }))
                    .collect();
                let mut own: Vec<CellId> = Vec::new();
                for &f in &fam {
                    own.extend(cells(&g.units[f].writes));
                }
                own.sort_unstable();
                own.dedup();
                fam.iter().all(|&f| {
                    let u = &g.units[f];
                    if u.incomplete || g.is_nonlocal(f) {
                        return false;
                    }
                    // the clock cells
                    let mut ks: Vec<CellId> = cells(&u.trigger).collect();
                    for w in &u.watches {
                        ks.extend(cells(&w.acc));
                        ks.extend(cells(&w.iff_reads));
                    }
                    if ks.is_empty() || ks.iter().any(|c| late[c.index()]) {
                        return false;
                    }
                    cells(&u.reads_data).all(|c| {
                        own.binary_search(&c).is_ok()
                            || (matches!(g.cells[c].kind, CellKind::Var(..)) && !unstable[c.index()])
                    })
                })
            });
        if !ok {
            out.push((s.def, s.item));
        }
    }
    out
}
