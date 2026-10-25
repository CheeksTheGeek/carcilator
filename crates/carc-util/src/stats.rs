// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Statistics collection and the `--stats` report.
//!
//! Ported from Verilator `V3Stats.h` (`V3Statistic`, `V3Stats::addStat*`, the `STAT_*`
//! names; lines 76-140) and `V3StatsReport.cpp` (`StatsReport::sumit` :34, `stars` :56,
//! `stages` :90, `getStatSum` :163, `V3Statistic::dump` :181, `infoHeader` :222).
//! `V3Stats.cpp`'s `StatsVisitor` (per-node-type counts) belongs to the AST crate.

use std::fmt::Write as _;
use std::path::Path;

/// Verilator: V3Stats.h `STAT_*` names read back by the summary report.
pub const STAT_CPP_CHARS: &str = "Output, C++ bytes written";
pub const STAT_CPP_FILES: &str = "Output, C++ files written";
pub const STAT_CPUTIME: &str = "CPU time, Total (sec)";
pub const STAT_MODEL_SIZE: &str = "Size prediction, Model total (bytes)";
pub const STAT_SOURCE_CHARS: &str = "Input, Verilog bytes read";
pub const STAT_SOURCE_MODULES: &str = "Input, Verilog modules read";
pub const STAT_WALLTIME: &str = "Wall time, Total (sec)";
pub const STAT_WALLTIME_BUILD: &str = "Wall time, Build (sec)";
pub const STAT_WALLTIME_CVT: &str = "Wall time, Conversion (sec)";
pub const STAT_WALLTIME_ELAB: &str = "Wall time, Elaboration (sec)";

/// Verilator: V3Stats.h:76 `V3Statistic`.
#[derive(Clone, Debug, PartialEq)]
pub struct Statistic {
    pub name: String,
    pub value: f64,
    pub precision: usize,
    pub stage: String,
    pub sumit: bool,
    pub perf: bool,
    pub printit: bool,
}

/// The `Information:` block of the report (`V3Stats::infoHeader`).
#[derive(Clone, Debug, Default)]
pub struct StatsInfo {
    pub version: String,
    pub arguments: String,
    pub build_jobs: u32,
    pub verilate_jobs: u32,
}

/// All statistics of one run.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    all: Vec<Statistic>,
    pub info: StatsInfo,
}

impl Stats {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(
        &mut self,
        stage: &str,
        name: &str,
        value: f64,
        precision: usize,
        sumit: bool,
        perf: bool,
    ) {
        self.all.push(Statistic {
            name: name.to_owned(),
            value,
            precision,
            stage: stage.to_owned(),
            sumit,
            perf,
            printit: true,
        });
    }

    /// Verilator: V3Stats.h `addStat(name, value)`: a global (`*` stage) statistic.
    pub fn add(&mut self, key: &'static str, n: f64) {
        self.push("*", key, n, 0, false, false);
    }

    /// Verilator: V3Stats.h `addStat(name, value, precision)`.
    pub fn add_precise(&mut self, key: &str, n: f64, precision: usize) {
        self.push("*", key, n, precision, false, false);
    }

    /// Verilator: V3Stats.h `addStat(stage, name, value, precision)`.
    pub fn add_stage(&mut self, stage: &str, name: &str, value: f64, precision: usize) {
        self.push(stage, name, value, precision, false, false);
    }

    /// Verilator: V3Stats.h `addStatSum`. Summed with same-named entries when reported;
    /// a zero count is dropped (avoids memory blow-up from frequent zero adds).
    pub fn add_sum(&mut self, name: impl AsRef<str>, count: f64) {
        if count == 0.0 {
            return;
        }
        self.push("*", name.as_ref(), count, 0, true, false);
    }

    /// Verilator: V3Stats.h `addStatPerf` (performance section, 6 digits).
    pub fn add_perf(&mut self, name: &str, value: f64) {
        self.push("*", name, value, 6, true, true);
    }

    /// Verilator: V3StatsReport.cpp:163 `getStatSum`. Value of the first entry with this
    /// name (call [`Stats::calculate`] first to include summation), or 0.
    pub fn get_stat_sum(&self, name: &str) -> f64 {
        self.all
            .iter()
            .find(|s| s.name == name)
            .map_or(0.0, |s| s.value)
    }

    /// All recorded statistics in insertion order.
    pub fn entries(&self) -> &[Statistic] {
        &self.all
    }

    /// Indices sorted by name; equal names keep insertion order (a `std::multimap`).
    fn by_name(&self, keep: impl Fn(&Statistic) -> bool) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.all.len())
            .filter(|&i| keep(&self.all[i]))
            .collect();
        v.sort_by(|&a, &b| self.all[a].name.cmp(&self.all[b].name));
        v
    }

    /// Verilator: V3StatsReport.cpp:34 `sumit` / `StatsReport::calculate`: combine
    /// adjacent same-name same-stage `sumit` statistics into the first.
    pub fn calculate(&mut self) {
        let order = self.by_name(|_| true);
        let mut lastp: Option<usize> = None;
        for i in order {
            if let Some(l) = lastp {
                let (lp, rp) = (&self.all[l], &self.all[i]);
                if lp.sumit
                    && lp.printit
                    && rp.printit
                    && lp.name == rp.name
                    && lp.stage == rp.stage
                {
                    let v = rp.value;
                    self.all[l].value += v;
                    self.all[i].printit = false;
                    continue;
                }
            }
            lastp = Some(i);
        }
    }

    /// Verilator: V3StatsReport.cpp:181 `V3Statistic::dump`.
    fn dump_one(os: &mut String, s: &Statistic) {
        let _ = write!(os, " {:>9.prec$}", s.value, prec = s.precision);
    }

    fn stars(&self, os: &mut String) {
        let sel = self.by_name(|s| s.stage == "*" && s.printit);
        let max_width = sel
            .iter()
            .map(|&i| self.all[i].name.len())
            .max()
            .unwrap_or(0);
        os.push_str("\nGlobal Statistics:\n\n");
        for &i in &sel {
            let s = &self.all[i];
            if s.perf {
                continue;
            }
            let _ = write!(os, "  {:<w$}", s.name, w = max_width);
            Self::dump_one(os, s);
            os.push('\n');
        }
        os.push_str("\nPerformance Statistics:\n\n");
        for &i in &sel {
            let s = &self.all[i];
            if !s.perf {
                continue;
            }
            let _ = write!(os, "  {:<w$}", s.name, w = max_width);
            Self::dump_one(os, s);
            os.push('\n');
        }
        os.push('\n');
    }

    fn stages(&self, os: &mut String) {
        os.push_str("Stage Statistics:\n");
        let mut stages: Vec<&str> = Vec::new();
        let mut max_width = 0usize;
        for s in self.all.iter().filter(|s| s.stage != "*" && s.printit) {
            max_width = max_width.max(s.name.len());
            if !stages.contains(&s.stage.as_str()) {
                stages.push(&s.stage);
            }
        }
        let by_name = self.by_name(|s| s.stage != "*" && s.printit);
        // Verilator computes `maxWidth - 5 - 2` in size_t; clamp instead of wrapping.
        let pad = max_width.saturating_sub(7);
        let _ = write!(os, "  Stat     {:<pad$}", "");
        for st in &stages {
            let _ = write!(os, " {st:<9}");
        }
        os.push('\n');
        let _ = write!(os, "  -------- {:<pad$}", "");
        for _ in &stages {
            let _ = write!(os, " {:<9}", "-------");
        }
        let mut last_name = "__NONE__".to_owned();
        let mut last_comma_name = "__NONE__".to_owned();
        let mut col = 0usize;
        for &i in &by_name {
            let s = &self.all[i];
            if last_name != s.name {
                last_name = s.name.clone();
                let comma_name = last_name.split(',').next().unwrap_or("").to_owned();
                if last_comma_name != comma_name {
                    last_comma_name = comma_name;
                    os.push('\n');
                }
                os.push('\n');
                col = 0;
                let _ = write!(os, "  {:<w$}", s.name, w = max_width);
            }
            while col < stages.len() && stages[col] != s.stage {
                let _ = write!(os, "{:<10}", "");
                col += 1;
            }
            Self::dump_one(os, s);
            col += 1;
        }
        os.push('\n');
    }

    /// Verilator: V3StatsReport.cpp:117 `StatsReport` constructor: the full report text.
    /// Sums `sumit` statistics first, as the constructor does.
    pub fn render(&mut self) -> String {
        let mut os = String::from("Verilator Statistics Report\n\n");
        let i = &self.info;
        let _ = write!(
            os,
            "Information:\n  Version: {}\n  Arguments: {}\n  Build jobs: {}\n  Verilate jobs: {}\n",
            i.version, i.arguments, i.build_jobs, i.verilate_jobs
        );
        self.calculate();
        self.stars(&mut os);
        self.stages(&mut os);
        os
    }

    /// Write the `--stats` file (`<prefix>__stats.txt`).
    pub fn dump(&mut self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let text = self.render();
        std::fs::write(path, text)
    }
}
