// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared plumbing of the foreign modules: parameter and pin helpers, the time base, and the process-wide rule registry that lets the several modules of one
//! testbench print ONE `ETH RULES [..] <sorted ids>` line (the module that ends the run prints it).

use carcilator_rt::foreign::{Init, Io};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Most violations printed per instance (all are counted).
pub const PRINT_LIMIT: u64 = 40;

pub fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("tsn: instance {} has no input port `{n}`", init.instance))
}

pub fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("tsn: instance {} has no output port `{n}`", init.instance))
}

pub fn param(init: &Init<'_>, n: &str, d: i64) -> i64 {
    init.param_int(n).unwrap_or(d)
}

/// An input bit; an unknown value reads as `x_as`.
pub fn bit(io: &Io<'_>, i: usize, x_as: bool) -> bool {
    if io.input_has_x(i) { x_as } else { io.input_u64(i) & 1 != 0 }
}

struct Registry {
    ids: BTreeSet<String>,
    total: u64,
}

static REG: Mutex<Registry> = Mutex::new(Registry { ids: BTreeSet::new(), total: 0 });

pub fn register(id: &str) {
    let mut r = REG.lock().unwrap();
    r.ids.insert(id.to_string());
    r.total += 1;
}

static COUNTERS: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

/// Add `n` to the named process-wide counter (the modules of one testbench share them).
pub fn bump(key: &str, n: u64) {
    let mut c = COUNTERS.lock().unwrap();
    if let Some(e) = c.iter_mut().find(|e| e.0 == key) {
        e.1 += n;
    } else {
        c.push((key.to_string(), n));
    }
}

pub fn count(key: &str) -> u64 {
    COUNTERS.lock().unwrap().iter().find(|e| e.0 == key).map_or(0, |e| e.1)
}

/// The sorted violated rule ids so far, and the number of violations.
pub fn rules() -> (Vec<String>, u64) {
    let r = REG.lock().unwrap();
    (r.ids.iter().cloned().collect(), r.total)
}

/// Simulation time in ps with the `TIME_UNIT_FS` guard of the periph wrappers (a combinational module checks the period of its `wake` clock).
pub struct TimeBase {
    unit_fs: u64,
    wake_ps: u64,
    last_rise: Option<u64>,
    prev: Option<bool>,
    checked: bool,
}

impl TimeBase {
    pub fn new(init: &Init<'_>) -> TimeBase {
        TimeBase { unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64, wake_ps: param(init, "WAKE_PS", 0).max(0) as u64, last_rise: None, prev: None, checked: false }
    }

    pub fn ps(&self, io: &Io<'_>) -> u64 {
        let t = io.time();
        if self.unit_fs == 1000 { t } else { (t as u128 * self.unit_fs as u128 / 1000) as u64 }
    }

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
                io.fatal(&format!("{who}: the first wake period is {period_ps} ps but WAKE_PS = {want} ps: TIME_UNIT_FS = {} is not the design's time precision", self.unit_fs));
            }
        }
        self.last_rise = Some(t);
    }
}

/// Violation counting and printing for one instance.
pub struct Reporter {
    pub name: String,
    pub total: u64,
    printed: u64,
    quiet: bool,
    /// `+TSN_PER_RULE=<n>`: print the first `n` violations of EACH rule id instead of the first `PRINT_LIMIT` overall (a design that breaks one rule on every character
    /// would otherwise hide every other rule it breaks); the counts per rule id are printed by `finish`.
    per_rule: Option<u64>,
    by_id: std::collections::BTreeMap<String, u64>,
}

impl Reporter {
    pub fn new(init: &Init<'_>) -> Reporter {
        Reporter {
            name: init.instance.to_string(),
            total: 0,
            printed: 0,
            quiet: init.test_plusarg("TSN_QUIET"),
            per_rule: init.plusarg("TSN_PER_RULE=").and_then(|v| v.parse().ok()),
            by_id: std::collections::BTreeMap::new(),
        }
    }

    /// Report one violation: `family` is the checker ("TSN", "I2C", "CEC"), `id` the rule id.
    pub fn violation(&mut self, io: &mut Io<'_>, family: &str, id: &str, line: &str) {
        self.total += 1;
        register(id);
        let n = self.by_id.entry(id.to_string()).or_insert(0);
        *n += 1;
        let shown = match self.per_rule {
            Some(k) => *n <= k,
            None => self.printed < PRINT_LIMIT,
        };
        if !self.quiet && shown {
            self.printed += 1;
            io.print(&format!("{family} VIOLATION [{}] {line}\n", self.name));
        }
    }

    /// `<id>=<count>` of every rule id seen by this instance, sorted.
    pub fn counts(&self) -> String {
        self.by_id.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
    }
}

/// Print the closing lines (`<proto> E2E PASS|FAIL`, `ETH RULES [..] ids`) and finish.
pub fn finish(io: &mut Io<'_>, proto: &str, name: &str, result: Result<String, String>) {
    let (ids, _) = rules();
    match result {
        Ok(counters) if ids.is_empty() => io.print(&format!("{proto} E2E PASS [{name}] {counters}\n")),
        Ok(counters) => io.print(&format!("{proto} E2E FAIL [{name}]: rule violations ({counters})\n")),
        Err(why) => io.print(&format!("{proto} E2E FAIL [{name}]: {why}\n")),
    }
    io.print(&format!("TSN RULES [{name}] {}\n", ids.join(" ")));
    io.finish();
}

/// Print the violations of `log` not yet printed.
pub fn report_new<R: periph::rules::HasId>(io: &mut Io<'_>, rep: &mut Reporter, log: &tsn::rules::Log<R>, printed: &mut usize) {
    while *printed < log.v.len() {
        let v = &log.v[*printed];
        let (id, line) = (v.rule.rid(), format!("{v}"));
        *printed += 1;
        rep.violation(io, "TSN", id, &line);
    }
}

/// The same for a log of the `eth` checkers embedded in a TSN monitor (rule ids `ETH-*`).
pub fn report_new_eth<R: periph::rules::HasId>(io: &mut Io<'_>, rep: &mut Reporter, log: &eth::rules::Log<R>, printed: &mut usize) {
    while *printed < log.v.len() {
        let v = &log.v[*printed];
        let (id, line) = (v.rule.rid(), format!("{v}"));
        *printed += 1;
        rep.violation(io, "TSN", id, &line);
    }
}

/// `+SEED=n` (default 0): the seed of a sweep run.
pub fn seed(init: &Init<'_>) -> usize {
    init.plusarg("SEED=").and_then(|v| v.parse().ok()).unwrap_or(0)
}
