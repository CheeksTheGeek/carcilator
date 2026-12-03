// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared plumbing of the sdx foreign modules (a copy of periph-carc/src/common.rs): time base with the time-unit guard, pin reads, violation printing.

use carcilator_rt::foreign::{Init, Io};
use periph::Violation;
use periph::rules::HasId;

/// Most violations printed per instance (all are counted).
pub const PRINT_LIMIT: u64 = 40;

pub fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("sdx: instance {} has no input port `{n}`", init.instance))
}

pub fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("sdx: instance {} has no output port `{n}`", init.instance))
}

pub fn param(init: &Init<'_>, n: &str, d: i64) -> i64 {
    init.param_int(n).unwrap_or(d)
}

/// An input bit; an unknown value reads as `x_as` (an I2C line with no driver is pulled HIGH).
pub fn bit(io: &Io<'_>, i: usize, x_as: bool) -> bool {
    if io.input_has_x(i) { x_as } else { io.input_u64(i) & 1 != 0 }
}

/// An input as a value with X bits read as 0.
pub fn val(io: &Io<'_>, i: usize) -> u64 {
    io.input_u64(i)
}

/// Simulation time in ps, with the check that `TIME_UNIT_FS` (the design's time precision, default 1000 = 1 ps) is right:
/// the period of the `wake` clock must match `WAKE_PS` (the copy of ddr4-carc's guard).
pub struct TimeBase {
    unit_fs: u64,
    wake_ps: u64,
    last_rise: Option<u64>,
    prev: Option<bool>,
    checked: bool,
}

impl TimeBase {
    pub fn new(init: &Init<'_>) -> TimeBase {
        TimeBase {
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            wake_ps: param(init, "WAKE_PS", 0).max(0) as u64,
            last_rise: None,
            prev: None,
            checked: false,
        }
    }

    pub fn ps(&self, io: &Io<'_>) -> u64 {
        let t = io.time();
        if self.unit_fs == 1000 { t } else { (t as u128 * self.unit_fs as u128 / 1000) as u64 }
    }

    /// Feed the `wake` input level; a mismatching clock period is fatal.
    pub fn guard(&mut self, io: &mut Io<'_>, who: &str, wake: bool) {
        if self.checked || self.wake_ps == 0 {
            return;
        }
        let rising = self.prev == Some(false) && wake;
        self.prev = Some(wake);
        if !rising {
            return;
        }
        let t = io.time();
        if let Some(prev) = self.last_rise {
            let period_ps = (t - prev) as u128 * self.unit_fs as u128 / 1000;
            let want = self.wake_ps as u128;
            self.checked = true;
            if period_ps * 4 < want * 3 || period_ps * 3 > want * 4 {
                io.fatal(&format!(
                    "{who}: the first wake period is {period_ps} ps but WAKE_PS = {want} ps: TIME_UNIT_FS = {} is not the design's time precision",
                    self.unit_fs
                ));
            }
        }
        self.last_rise = Some(t);
    }
}

/// Violation counting and printing for one instance.
pub struct Reporter {
    pub proto: &'static str,
    pub name: String,
    pub total: u64,
    printed: u64,
    quiet: bool,
    strict: bool,
    /// `+PERIPH_PER_RULE=<n>`: print the first `n` violations of EACH rule id instead of the first `PRINT_LIMIT` overall (a design that breaks one rule on every
    /// transaction would otherwise hide the other rules it breaks); `counts()` lists the number per rule id.
    per_rule: Option<u64>,
    by_id: std::collections::BTreeMap<&'static str, u64>,
}

impl Reporter {
    pub fn new(proto: &'static str, init: &Init<'_>) -> Reporter {
        Reporter {
            proto,
            name: init.instance.to_string(),
            total: 0,
            printed: 0,
            quiet: init.test_plusarg("PERIPH_QUIET"),
            strict: init.test_plusarg("PERIPH_STRICT"),
            per_rule: init.plusarg("PERIPH_PER_RULE=").and_then(|v| v.parse().ok()),
            by_id: std::collections::BTreeMap::new(),
        }
    }

    /// `<id>=<count>` of every rule id seen by this instance, sorted.
    pub fn counts(&self) -> String {
        self.by_id.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
    }

    pub fn violation<R: HasId>(&mut self, io: &mut Io<'_>, v: &Violation<R>) {
        self.total += 1;
        let n = self.by_id.entry(v.rule.rid()).or_insert(0);
        *n += 1;
        let shown = match self.per_rule {
            Some(k) => *n <= k,
            None => self.printed < PRINT_LIMIT,
        };
        if !self.quiet && shown {
            self.printed += 1;
            io.print(&format!("{} VIOLATION [{}] {}\n", self.proto, self.name, v));
        }
        if self.strict {
            io.fatal(&format!("{} FATAL [{}] (+PERIPH_STRICT) {}", self.proto, self.name, v));
        }
    }
}
