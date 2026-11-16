// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Stepping mode: an external driver (a testbench or the regression driver's generated `main`)
//! owns time and the top-level inputs, the way a C++ `main` drives a Verilated model.
//!
//! ```text
//! it.start()?;                       // time-0 initialisation (what `run` does before its loop)
//! it.set_input("clk", &bv)?;         // drive a top-level input port
//! it.eval()?;                        // run the current time step to quiescence
//! it.ctx.time_inc(5);                // the driver advances time itself
//! it.finish_run()?;                  // `final` blocks
//! ```
//!
//! `eval` is `Vtop::eval()`: it settles every region at the current time and also releases the
//! delayed events (`#n`) whose time is not later than `ctx.time`, so a design with delays runs
//! when the driver moves time past them (`next_time_slot` says where). `run` is unchanged and
//! remains the self-driven mode.
//!
//! Verilator read: `include/verilated.h` `VerilatedModel::eval/eventsPending/nextTimeSlot`,
//! `V3EmitCModel.cpp` (`eval_step`). Departure: Verilator's scheduler orders by trigger
//! evaluation, here the interpreter's regions apply (unchanged).

use crate::bitvec::BitVec;
use crate::interp::{ExitStatus, Interp, PTy};
use crate::value::{Loc, Root, Value};
use carc_ir::{Idx, PortDir, VarKind};
use std::collections::HashMap;

/// Stepping-mode bookkeeping.
#[derive(Default)]
pub(crate) struct DriveState {
    started: bool,
    /// The time for which the Preponed region already ran.
    preponed_for: Option<u64>,
    /// External driver id per top-level input cell.
    drivers: HashMap<usize, usize>,
}

/// A top-level port of the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopPort {
    pub name: String,
    pub width: u32,
    pub signed: bool,
    pub dir: PortDir,
}

impl Interp<'_> {
    /// Time-0 initialisation: variable initialisers, class statics, user nets, Preponed sampling
    /// and process start-up. Idempotent.
    pub fn start(&mut self) -> Result<(), String> {
        if self.drive.started {
            return Ok(());
        }
        self.drive.started = true;
        self.init_pkg_vars()?;
        self.init_class_statics()?;
        self.init_vars()?;
        self.init_user_nets()?;
        self.collect_preponed();
        self.run_preponed()?;
        self.drive.preponed_for = Some(self.ctx.time);
        self.spawn_all()?;
        if self.opts.x_initial_edge {
            self.settle()?;
            self.fire_initial_edges();
        } else {
            let due = self.t0_const_edges();
            if !due.is_empty() {
                self.settle()?;
                self.fire_t0_const_edges(due);
            }
        }
        Ok(())
    }

    fn ensure_preponed(&mut self) -> Result<(), String> {
        if self.drive.preponed_for != Some(self.ctx.time) {
            self.stat_step();
            self.drive.preponed_for = Some(self.ctx.time);
            self.activations = 0;
            self.steps = 0;
            self.run_preponed()?;
        }
        Ok(())
    }

    /// Run the design at the current time to quiescence (`Vtop::eval`). Starts the design on the
    /// first call.
    pub fn eval(&mut self) -> Result<(), String> {
        self.start()?;
        loop {
            self.ensure_preponed()?;
            self.settle()?;
            self.postponed()?;
            if !self.postponed_procs.is_empty() {
                self.run_postponed_procs()?;
                self.settle()?;
            }
            self.lrm_step();
            if self.finish.is_some() {
                return Ok(());
            }
            match self.timeq.keys().next().copied() {
                Some(t) if t <= self.ctx.time => {
                    let items = self.timeq.remove(&t).unwrap_or_default();
                    self.release_items(items);
                }
                _ => return Ok(()),
            }
        }
    }

    /// `eventsPending()`: delayed events are scheduled.
    pub fn events_pending(&self) -> bool {
        !self.timeq.is_empty()
    }

    /// `nextTimeSlot()`: the time of the earliest delayed event.
    pub fn next_time_slot(&self) -> Option<u64> {
        self.timeq.keys().next().copied()
    }

    /// Run the `final` blocks (`Vtop::final`).
    pub fn finish_run(&mut self) -> Result<(), String> {
        let r = self.run_finals();
        self.lrm.close();
        self.ports.close(self.ctx.time);
        r
    }

    /// How the run ended so far: `Finish`/`Stop`/`Error` once requested, else `Quiescent`.
    pub fn exit_status(&self) -> ExitStatus {
        self.finish.clone().unwrap_or(ExitStatus::Quiescent)
    }

    /// The top-level ports of the first top module, in declaration order.
    pub fn top_ports(&self) -> Vec<TopPort> {
        self.top_port_list()
            .into_iter()
            .map(|(_, _, tp)| tp)
            .collect()
    }

    /// Every port of every top module with the instance and variable it is. With several top
    /// modules a port name that more than one of them has is prefixed `<top>.` (Verilator names
    /// it `<top>__02E<port>`); names that are unique stay plain.
    fn top_port_list(&self) -> Vec<(carc_ir::InstId, carc_ir::VarId, TopPort)> {
        let multi = self.d.tops.len() > 1;
        let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        if multi {
            for &top in &self.d.tops {
                for v in &self.d.defs[self.d.insts[top].def].vars {
                    if matches!(v.kind, VarKind::Port { .. }) {
                        *count.entry(v.name.as_str()).or_default() += 1;
                    }
                }
            }
        }
        let mut out = Vec::new();
        for &top in &self.d.tops {
            let def = &self.d.defs[self.d.insts[top].def];
            for (vid, v) in def.vars.iter_enumerated() {
                let VarKind::Port { dir } = &v.kind else {
                    continue;
                };
                let Some(bi) = self.d.types.bits_info(v.ty) else {
                    continue;
                };
                let name = if multi && count.get(v.name.as_str()).copied().unwrap_or(0) > 1 {
                    format!("{}.{}", self.d.insts[top].name.as_str(), v.name.as_str())
                } else {
                    v.name.as_str().to_string()
                };
                out.push((
                    top,
                    vid,
                    TopPort {
                        name,
                        width: bi.width,
                        signed: bi.signed,
                        dir: *dir,
                    },
                ));
            }
        }
        out
    }

    fn top_port_cell(&self, name: &str) -> Option<usize> {
        let (top, vid, _) = self
            .top_port_list()
            .into_iter()
            .find(|(_, _, tp)| tp.name == name)?;
        Some(self.inst_cells[top.index()][vid.index()])
    }

    /// Whether the first top module has a port called `name`.
    pub fn has_top_port(&self, name: &str) -> bool {
        self.top_port_cell(name).is_some()
    }

    /// Current value of a top-level port (or any top-level variable of bit-vector type).
    pub fn get_top(&self, name: &str) -> Option<BitVec> {
        let c = self.top_port_cell(name)?;
        match &self.cells[c].value {
            Value::Bits(b) => Some(b.clone()),
            _ => None,
        }
    }

    /// Drive a top-level input port. The value is resized (zero-extended or truncated) to the
    /// port width; waiters on the port wake, to run at the next `eval`.
    pub fn set_input(&mut self, name: &str, v: &BitVec) -> Result<(), String> {
        let c = self
            .top_port_cell(name)
            .ok_or_else(|| format!("no top-level port '{name}'"))?;
        self.start()?;
        self.ensure_preponed()?;
        let ty = self.cells[c].ty;
        let w = self.d.types.bits_info(ty).map_or(v.width(), |i| i.width);
        let driver = match self.drive.drivers.get(&c) {
            Some(d) => *d,
            None => {
                let d = self.fresh_driver();
                self.drive.drivers.insert(c, d);
                d
            }
        };
        let loc = Loc {
            root: Root::Cell(c),
            steps: Vec::new(),
        };
        self.store(&loc, PTy::T(ty), Value::Bits(v.resize(w)), Some(driver));
        Ok(())
    }
}
