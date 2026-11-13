// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The whole-design soundness rule of static concurrent assertions (`docs/spikes/v9-svast2.md`).
//!
//! The elaborator lowers a single-clock concurrent assertion as a *static clocked unit* that reads
//! the variables of the property itself at the clock edge, instead of Preponed shadows
//! (`docs/spikes/v9-svast.md`). IEEE 1800-2023 16.5.1 defines the sampled value as the value in the
//! Preponed region, i.e. at the start of the time step. The live read is that value only if nothing
//! changes the variable in the time step before the clocked group of the edge runs. Which writers
//! can do that is a property of the whole design, which is why the check runs after elaboration,
//! over the [`GlobalView`] (every instance's units in one storage space); the instances whose
//! assertion fails get a definition that lowers it with the shadows.
//!
//! # The rule
//!
//! Cell-granular, over the cells of the global view. A unit *family* is the assertion's clocked
//! unit and the clocked units of its `$past`/`$rose`/... chains; they write only variables of their
//! own (the *family cells*). Two properties of every cell are computed.
//!
//! * **Unstable.** The cell can change in the Active/Inactive region of a time step, possibly
//!   before a clocked group of that time step runs: it is written blockingly by an `initial`,
//!   delay-timed or edge-triggered process (not by a Preponed/Reactive/Observed/Postponed/final
//!   process, which run outside that window), written by a delayed non-blocking assignment (it
//!   lands in the Active region of a later time step), forced, or written by a unit that waits on a
//!   named event; and, transitively, every cell written by a combinational unit (continuous
//!   assignment, `always_comb`/`always @*`, port connection) that reads an unstable cell.
//! * **Rank.** The round of the time step after which the cell can change. A static time step is
//!   a sequence of rounds (`carc_schedule::Schedule`): the triggers are computed, the fired clocked
//!   groups run and read the values left by the previous round, their non-blocking writes commit
//!   and the combinational logic settles. A cell that nothing in the design changes after the
//!   start of the time step has rank 0 (so has one written only by processes that run before the
//!   first round: delay-timed code, which is "unstable" anyway); a cell written by a group that
//!   runs in round `g` has rank `g`; combinational logic passes the largest rank of its inputs on.
//!   A clocked unit runs in round `1 + max rank of its clock cells`. A cell written by a
//!   Reactive/Observed/Postponed process, by a delayed assignment, or by a unit that waits on a
//!   named event has the cap (never earlier). The rank is the longest derivation path, so two
//!   clocks of the same estimate are taken to fire in the same round (see Approximation).
//!
//! A family is sound iff every one of its units has
//!
//! 1. a clock below the cap (round `g` = `1 + max rank of the clock cells`), and
//! 2. only data cells that are not unstable, are plain variables and are either rank 0 or have
//!    rank at least `g`: the cell then holds, when the group runs, the value it had at the start
//!    of the time step (no commit of the step has landed yet), which is the Preponed value. The
//!    data cells are the cells the unit reads except its family cells; a cell it only waits on (the
//!    clock) is not data, a clock read as data is (and is unstable whenever a process drives it).
//!
//! Anything the analysis cannot see disqualifies: a unit with an incomplete footprint or a DPI call
//! with unbounded reach anywhere in the design (it may write any variable), a unit touching package,
//! class, unresolved or variant storage, a family without clock cells.
//!
//! # Approximation and known gaps
//!
//! * Combinational logic passes ranks on by the largest input, except a *latch* (a combinational unit
//!   that does not write on every path and has control reads, the clock-gate `if (!clk) en = x;`):
//!   it follows its control reads only, because the output of a latch changes when the latch opens,
//!   and a gate `clk & en` has its edges with the edge of `clk`. A latch open while the clock is high
//!   (a glitching gate) is not modelled.
//! * Two clocks with equal rank estimates fire in the same round: a clock mux whose derived input is
//!   not selected is estimated at the derived rank, as are the flops it clocks, so that a checker
//!   observing those flops is accepted, as an ordinary flop of that domain would see them.
//! * At time 0 a combinational value may still be unsettled when a clock edge occurs in the first
//!   time step; the shadow lowering reads the initial value there, the live read the settled one.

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

/// The rank of a cell that nothing earlier than the end of the time step settles.
const CAP: u16 = 64;

/// A combinational unit that may keep its old value and says which cells decide when it writes: it
/// follows those (see the module docs).
fn latch_control(u: &crate::units::Unit) -> Option<&AccessSet> {
    if !u.class.is_comb_like() || u.writes.subtract(&u.must_writes).is_empty() {
        return None;
    }
    u.control_reads.as_ref().filter(|c| !c.is_empty())
}

/// The `(instance, item)` pairs of the static assertions that are not sound over the whole
/// design (see the module docs): the instances get the Preponed shadows for those items.
pub fn unsound_sites(d: &Design, a: &Analysis, sites: &[StaticSite]) -> Vec<(InstId, usize)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let g: &GlobalView = &a.global;
    let nu = g.units.len();
    let nc = g.ncells();
    let facts: Vec<DefFacts> = d.defs.indices().map(|id| def_facts(d, id)).collect();

    // --- Per unit facts and seeds ---
    let mut rank = vec![0u16; nc];
    let mut unstable = vec![false; nc];
    let mut unknown_writer = false;
    let mut unst_q: Vec<usize> = Vec::new();
    let mut t0 = vec![false; nc];
    let mut t0_q: Vec<usize> = Vec::new();
    // the same for clocks: a latch follows its control cells only
    let mut t0c = vec![false; nc];
    let mut t0c_q: Vec<usize> = Vec::new();
    let mut t0c_by = vec![u32::MAX; nc];
    let mut unst_by = vec![u32::MAX; nc];
    let mut t0_by = vec![u32::MAX; nc];
    let mark_unst =
        |v: &mut Vec<bool>, q: &mut Vec<usize>, by_arr: &mut Vec<u32>, c: CellId, by: usize| {
            if !v[c.index()] {
                v[c.index()] = true;
                by_arr[c.index()] = by as u32;
                q.push(c.index());
            }
        };
    // `fixed[u]`: the unit's outputs are at the cap whatever its inputs are.
    let mut fixed = vec![false; nu];
    let mut comb_like = vec![false; nu];
    let mut read_count = vec![0u32; nc + 1];
    let all_inputs = |u: &crate::units::Unit| -> Vec<CellId> {
        let mut v: Vec<CellId> = cells(&u.reads).chain(cells(&u.trigger)).collect();
        for w in &u.watches {
            v.extend(cells(&w.acc));
            v.extend(cells(&w.iff_reads));
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut inputs: Vec<Vec<CellId>> = Vec::with_capacity(nu);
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
            Some(
                ProcKind::Preponed | ProcKind::Reactive | ProcKind::Observed | ProcKind::Postponed
            )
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
        let delayed = facts[def.index()].delayed_nba;
        // Cells nothing orders before the end of the time step.
        if late_kind || ev_wait {
            fixed[gi] = true;
        }
        if late_kind || ev_wait || delayed || !u.forced.is_empty() {
            for c in cells(&u.writes_nba)
                .filter(|_| late_kind || ev_wait || delayed)
                .chain(cells(&u.forced))
                .chain(cells(&u.writes_blk).filter(|_| late_kind || ev_wait))
            {
                rank[c.index()] = CAP;
            }
        }
        // An `initial` that never suspends runs once, at time 0: its writes can only race a clock
        // edge of time 0 (see the module docs), and the family check looks at that.
        let time0 = u.class == UnitClass::Initial && !u.flags.suspends && !ev_wait;
        if time0 {
            for c in cells(&u.writes_blk) {
                mark_unst(&mut t0, &mut t0_q, &mut t0_by, c, gi);
                mark_unst(&mut t0c, &mut t0c_q, &mut t0c_by, c, gi);
            }
        } else if (!outside_window && !is_comb) || ev_wait {
            for c in cells(&u.writes_blk) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
            }
        }
        if ev_wait || delayed {
            for c in cells(&u.writes_nba) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
            }
        }
        for c in cells(&u.forced) {
            mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
        }
        let ins = all_inputs(u);
        for c in &ins {
            read_count[c.index() + 1] += 1;
        }
        inputs.push(ins);
    }
    // Reader index: cell -> units that read it or wait on it.
    for i in 0..nc {
        read_count[i + 1] += read_count[i];
    }
    let mut fill = read_count.clone();
    let mut readers = vec![0u32; read_count[nc] as usize];
    for (gi, ins) in inputs.iter().enumerate() {
        for c in ins {
            let p = &mut fill[c.index()];
            readers[*p as usize] = gi as u32;
            *p += 1;
        }
    }
    let readers_of = |c: usize| &readers[read_count[c] as usize..read_count[c + 1] as usize];

    // --- Ranks: a monotone fixpoint, capped ---
    let rank_in = |gi: usize, rank: &[u16]| -> u16 {
        let u = &g.units[UnitId::new(gi)];
        let of = |s: &AccessSet| cells(s).map(|c| rank[c.index()]).max().unwrap_or(0);
        match u.class {
            UnitClass::Clocked | UnitClass::Hybrid => {
                let mut m = of(&u.trigger);
                for w in &u.watches {
                    m = m.max(of(&w.acc)).max(of(&w.iff_reads));
                }
                m
            }
            _ => {
                if let Some(ctl) = latch_control(u) {
                    of(ctl)
                } else {
                    let mut m = of(&u.reads);
                    for w in &u.watches {
                        m = m.max(of(&w.acc)).max(of(&w.iff_reads));
                    }
                    m
                }
            }
        }
    };
    let mut queue: Vec<u32> = (0..nu as u32).collect();
    let mut queued = vec![true; nu];
    while let Some(gi) = queue.pop() {
        let gi = gi as usize;
        queued[gi] = false;
        if fixed[gi] {
            continue;
        }
        let u = &g.units[UnitId::new(gi)];
        let rin = rank_in(gi, &rank);
        let edge = matches!(u.class, UnitClass::Clocked | UnitClass::Hybrid);
        // blocking writes land in the round of the unit; non-blocking ones commit at its end
        let (blk, nba) = if edge {
            let r = (rin + 1).min(CAP);
            (r, r)
        } else {
            (rin, (rin + 1).min(CAP))
        };
        let mut raise = |c: CellId, r: u16| {
            if rank[c.index()] < r {
                rank[c.index()] = r;
                for &x in readers_of(c.index()) {
                    if !std::mem::replace(&mut queued[x as usize], true) {
                        queue.push(x);
                    }
                }
            }
        };
        for c in cells(&u.writes_blk) {
            raise(c, blk);
        }
        for c in cells(&u.writes_nba) {
            raise(c, nba);
        }
    }

    // --- Unstable: propagation through combinational logic ---
    let mut unit_unst = vec![false; nu];
    while let Some(c) = unst_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            if !comb_like[ui] || std::mem::replace(&mut unit_unst[ui], true) {
                continue;
            }
            let u = &g.units[UnitId::new(ui)];
            for w in cells(&u.writes) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, w, ui);
            }
        }
    }

    let mut unit_t0 = vec![false; nu];
    while let Some(c) = t0_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            if !comb_like[ui] || std::mem::replace(&mut unit_t0[ui], true) {
                continue;
            }
            let u = &g.units[UnitId::new(ui)];
            for w in cells(&u.writes) {
                mark_unst(&mut t0, &mut t0_q, &mut t0_by, w, ui);
            }
        }
    }

    let mut unit_t0c = vec![false; nu];
    while let Some(c) = t0c_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            let u = &g.units[UnitId::new(ui)];
            if !comb_like[ui] {
                continue;
            }
            if let Some(ctl) = latch_control(u)
                && !ctl.touches(CellId::new(c))
            {
                continue;
            }
            if std::mem::replace(&mut unit_t0c[ui], true) {
                continue;
            }
            for w in cells(&u.writes) {
                mark_unst(&mut t0c, &mut t0c_q, &mut t0c_by, w, ui);
            }
        }
    }

    // --- The sites ---
    let mut by_def: Vec<Vec<InstId>> = vec![Vec::new(); d.defs.len()];
    for (iid, inst) in d.insts.iter_enumerated() {
        by_def[inst.def.index()].push(iid);
    }
    let debug = std::env::var_os("CARC_SVA_DEBUG").is_some();
    let name = |c: CellId| match g.cells[c].kind {
        CellKind::Var(i, v) => format!(
            "{}.{}",
            d.insts[i].name.as_str(),
            d.defs[d.insts[i].def].vars[v].name.as_str()
        ),
        k => format!("{k:?}"),
    };
    let why_chain = |start: CellId, by_arr: &[u32], flag: &[bool]| -> String {
        let mut out = String::new();
        let mut cur = start;
        for hop in 0..300 {
            let by = by_arr[cur.index()];
            if by == u32::MAX {
                break;
            }
            let u = &g.units[UnitId::new(by as usize)];
            let r = g.unit_ref(UnitId::new(by as usize));
            let def = d.insts[r.inst].def;
            let kind = match u.origin {
                UnitOrigin::Proc(p) => format!("{:?}", d.defs[def].procs[p].kind),
                UnitOrigin::Conn { .. } => "Conn".to_string(),
            };
            let seed = !comb_like[by as usize]
                || !inputs[by as usize]
                    .iter()
                    .any(|c| flag[c.index()] && *c != cur);
            if seed || !matches!(kind.as_str(), "Conn" | "ContAssign") {
                out += &format!(
                    " <-[{hop}] {}:{:?}/{kind}{}",
                    d.insts[r.inst].name.as_str(),
                    u.class,
                    if seed {
                        format!(" (seed {})", name(cur))
                    } else {
                        String::new()
                    }
                );
            }
            if seed {
                break;
            }
            match inputs[by as usize]
                .iter()
                .find(|c| flag[c.index()] && **c != cur)
            {
                Some(n) => cur = *n,
                None => break,
            }
        }
        out
    };
    let why_unst = |c: CellId| why_chain(c, &unst_by, &unstable);
    let why_t0 = |c: CellId| why_chain(c, &t0c_by, &t0c);
    let ctx = Ctx {
        why_t0: &why_t0,
        why_unst: &why_unst,
        g,
        rank: &rank,
        unstable: &unstable,
        t0: &t0,
        t0c: &t0c,
        name: &name,
        debug,
    };
    let mut out = Vec::new();
    for s in sites {
        let mut reasons: Vec<String> = Vec::new();
        let mut n = 0;
        for &inst in &by_def[s.def.index()] {
            let why = if unknown_writer {
                Some(
                    "a unit with an incomplete footprint or an unbounded DPI call exists"
                        .to_string(),
                )
            } else {
                why_unsound(&ctx, s, inst)
            };
            if let Some(w) = why {
                out.push((inst, s.item));
                n += 1;
                if debug && !reasons.contains(&w) && reasons.len() < 6 {
                    reasons.push(w);
                }
            }
        }
        if debug {
            eprintln!(
                "sva: def {} item {}: {n} of {} instances refused{}",
                d.defs[s.def].name.as_str(),
                s.item,
                by_def[s.def.index()].len(),
                if reasons.is_empty() {
                    String::new()
                } else {
                    format!(", e.g. {reasons:?}")
                }
            );
        }
    }
    out
}

struct Ctx<'a> {
    why_t0: &'a dyn Fn(CellId) -> String,
    why_unst: &'a dyn Fn(CellId) -> String,
    g: &'a GlobalView,
    rank: &'a [u16],
    unstable: &'a [bool],
    t0: &'a [bool],
    t0c: &'a [bool],
    name: &'a dyn Fn(CellId) -> String,
    debug: bool,
}

/// Why the family of `s` in `inst` is not sound, if it is not.
fn why_unsound(cx: &Ctx<'_>, s: &StaticSite, inst: InstId) -> Option<String> {
    let g = cx.g;
    let fam: Vec<UnitId> = s
        .procs
        .iter()
        .map(|p| {
            g.gid(UnitRef {
                inst,
                unit: UnitId::new(p.index()),
            })
        })
        .collect();
    let mut own: Vec<CellId> = Vec::new();
    for &f in &fam {
        own.extend(cells(&g.units[f].writes));
    }
    own.sort_unstable();
    own.dedup();
    fam.iter().find_map(|&f| {
        let u = &g.units[f];
        if u.incomplete || g.is_nonlocal(f) {
            return Some("incomplete or non-local unit".to_string());
        }
        let mut ks: Vec<CellId> = cells(&u.trigger).collect();
        for w in &u.watches {
            ks.extend(cells(&w.acc));
            ks.extend(cells(&w.iff_reads));
        }
        if ks.is_empty() {
            return Some("no clock cells".to_string());
        }
        let kr = ks.iter().map(|c| cx.rank[c.index()]).max().unwrap_or(0);
        if kr >= CAP {
            let c = ks.iter().find(|c| cx.rank[c.index()] >= CAP).copied()?;
            return Some(format!("clock {} is written after the first round", (cx.name)(c)));
        }
        let round = kr + 1;
        // A clock edge at time 0 samples the values before the `initial` blocks ran: when the
        // clock itself is set by an `initial` that never suspends (or computed from such cells),
        // the data they set is unstable as well.
        let clk_t0 = ks.iter().any(|c| cx.t0c[c.index()]);
        if cx.debug && clk_t0 {
            let c = ks.iter().find(|c| cx.t0c[c.index()]).unwrap();
            eprintln!("sva-dbg: clock {} is time-0 tainted{}", (cx.name)(*c), (cx.why_t0)(*c));
        }
        cells(&u.reads_data).find_map(|c| {
            if own.binary_search(&c).is_ok() {
                return None;
            }
            if !matches!(g.cells[c].kind, CellKind::Var(..)) {
                return Some(format!("reads {}", (cx.name)(c)));
            }
            if cx.debug && cx.unstable[c.index()] {
                for gi in 0..g.units.len() {
                    let w = &g.units[UnitId::new(gi)];
                    if w.writes.touches(c) {
                        eprintln!(
                            "sva-dbg: cell {} written by unit {gi} class {:?} blk={} nba={} flags.suspends={} origin={:?}",
                            (cx.name)(c),
                            w.class,
                            w.writes_blk.touches(c),
                            w.writes_nba.touches(c),
                            w.flags.suspends,
                            w.origin
                        );
                    }
                }
            }
            if cx.unstable[c.index()] || (clk_t0 && cx.t0[c.index()]) {
                return Some(format!(
                    "unstable data {}{}",
                    (cx.name)(c),
                    if cx.debug { (cx.why_unst)(c) } else { String::new() }
                ));
            }
            let r = cx.rank[c.index()];
            (r != 0 && r < round).then(|| {
                format!(
                    "data {} (rank {r}) changes before the clock edge (round {round}) of {}",
                    (cx.name)(c),
                    if cx.debug { (cx.name)(ks[0]) } else { String::new() }
                )
            })
        })
    })
}
