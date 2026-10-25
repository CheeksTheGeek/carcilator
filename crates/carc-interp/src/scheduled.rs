// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Scheduled execution mode: run the static part of a `carc_schedule::Schedule` in schedule
//! order and leave the `Dynamic` partition to the event queue.

use crate::interp::Interp;
use crate::value::Value;
use carc_ir::Idx;
use carc_schedule::Schedule;

impl<'d> Interp<'d> {
    /// Run in scheduled mode: statically scheduled units execute in `schedule` order, everything
    /// else is event driven exactly as in the default mode.
    #[must_use]
    pub fn with_schedule(mut self, schedule: Schedule) -> Self {
        self.schedule = Some(schedule);
        self
    }

    /// Every variable of every instance and package as `(name, value)`, in design order. Used by
    /// tests to compare final states of two execution modes.
    pub fn dump_state(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for (pi, p) in self.d.packages.iter_enumerated() {
            for (vi, v) in p.vars.iter_enumerated() {
                out.push((
                    format!("pkg{}.{}", pi.index(), v.name),
                    self.cells[self.pkg_cells[pi.index()][vi.index()]].value.clone(),
                ));
            }
        }
        for (ii, inst) in self.d.insts.iter_enumerated() {
            for (vi, v) in self.d.defs[inst.def].vars.iter_enumerated() {
                out.push((
                    format!("{}#{}.{}", inst.name, ii.index(), v.name),
                    self.cells[self.inst_cells[ii.index()][vi.index()]].value.clone(),
                ));
            }
        }
        out
    }
}
