// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Scheduled execution mode: run the static part of a `carc_schedule::Schedule` in schedule
//! order and leave the `Dynamic` partition to the event queue.

use crate::interp::Interp;
use crate::value::Value;
use carc_ir::{BodyId, DefId, Idx, InstId};
use carc_schedule::{Placement, Schedule};

impl<'d> Interp<'d> {
    /// Run in scheduled mode: statically scheduled units execute in `schedule` order, everything
    /// else is event driven exactly as in the default mode.
    #[must_use]
    pub fn with_schedule(mut self, schedule: Schedule) -> Self {
        self.schedule = Some(schedule);
        self
    }

    /// The interpreter's storage cell of every variable: `(per instance, per package)`, indexed
    /// `[inst][var]` / `[pkg][var]`. The scheduler's cell numbering (`carc_analyze::global`) must
    /// equal it; tests assert that.
    pub fn cell_tables(&self) -> (&[Vec<usize>], &[Vec<usize>]) {
        (&self.inst_cells, &self.pkg_cells)
    }

    /// Every variable of every instance and package as `(name, value)`, in design order. Used by
    /// tests to compare final states of two execution modes.
    pub fn dump_state(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for (pi, p) in self.d.packages.iter_enumerated() {
            for (vi, v) in p.vars.iter_enumerated() {
                out.push((
                    format!("pkg{}.{}", pi.index(), v.name),
                    self.cells[self.pkg_cells[pi.index()][vi.index()]]
                        .value
                        .clone(),
                ));
            }
        }
        for (ii, inst) in self.d.insts.iter_enumerated() {
            for (vi, v) in self.d.defs[inst.def].vars.iter_enumerated() {
                out.push((
                    format!("{}#{}.{}", inst.name, ii.index(), v.name),
                    self.cells[self.inst_cells[ii.index()][vi.index()]]
                        .value
                        .clone(),
                ));
            }
        }
        out
    }

    /// Schedule position of a process or port connection of an instance, if it is statically
    /// scheduled as comb or clocked logic. `key.1` is a process index, or, past the
    /// Definition's processes, the connection body's index after them (see `spawn_all`).
    pub(crate) fn static_key(
        &self,
        def: DefId,
        key: Option<(InstId, usize)>,
    ) -> Option<(u8, u32, u32, u32)> {
        let (inst, pi) = key?;
        let sched = self.schedule.as_ref()?;
        let ds = sched.defs.get(def)?;
        let u = match ds.proc_unit.get(pi) {
            Some(u) => (*u)?,
            None => {
                let body = BodyId::new(pi - ds.proc_unit.len());
                ds.conn_unit.iter().find(|(b, _)| *b == body)?.1
            }
        };
        let ui = u.index() as u32;
        let ii = inst.index() as u32;
        match sched.placement(inst, u) {
            Placement::Ico | Placement::Comb => Some((0, sched.comb_rank(inst, u), ui, ii)),
            Placement::Clocked(g) => Some((1, *g as u32, ui, ii)),
            _ => None,
        }
    }

    /// Run the earliest woken static unit. Combinational units come first in levelized order, so
    /// a clocked body runs only once the combinational logic has settled; an iteration bound
    /// reports `DIDNOTCONVERGE` like Verilator's `--converge-limit`.
    pub(crate) fn run_static_one(&mut self) -> Result<(), String> {
        let Some((key, tid)) = self.pending_static.pop_first() else {
            return Ok(());
        };
        if key.0 == 0 {
            let limit = self
                .schedule
                .as_ref()
                .map_or(10_000, |s| s.options.converge_limit);
            let n = self.comb_runs.entry(tid).or_insert(0);
            *n += 1;
            if *n > limit {
                return Err(format!(
                    "DIDNOTCONVERGE: combinational logic did not converge after \
                     '--converge-limit' of {limit} tries"
                ));
            }
        } else {
            self.comb_runs.clear();
        }
        self.run_thread(tid)
    }
}
