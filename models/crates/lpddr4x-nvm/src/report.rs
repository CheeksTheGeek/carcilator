// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The violation sink shared by the LPDDR4X core and the SPI port.

use crate::rules::{Rule, Violation};

#[derive(Debug, Default)]
pub struct Sink {
    pub v: Vec<Violation>,
    /// Time (ps) and CK rising-edge index of the evaluation in progress.
    pub t: u64,
    pub cycle: u64,
    pub trace: Vec<String>,
    pub trace_on: bool,
    /// Violations since creation, by rule (for tests and the carc summary).
    pub total: u64,
}

impl Sink {
    pub fn report(&mut self, rule: Rule, command: Option<&'static str>, bank: Option<u32>, detail: String) {
        self.total += 1;
        self.v.push(Violation { rule, t_ps: self.t, cycle: self.cycle, command, bank, detail, src: rule.src() });
    }

    pub fn trace(&mut self, f: impl FnOnce() -> String) {
        if self.trace_on {
            let s = f();
            self.trace.push(format!("t={} cyc={} {}", self.t, self.cycle, s));
        }
    }
}
