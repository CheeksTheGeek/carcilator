// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--stats`: the statistics file `<Mdir>/<prefix>__stats.txt`.
//!
//! Verilator reads: `V3StatsReport.cpp:40-260` (the file layout: an `Information:` block, the
//! `Global Statistics:` list of `name  value` lines, then the performance lines
//! `Stage, Elapsed time (sec), <NNN>_<stage>`), `V3Stats::statsStage`.
//! Departures: the counters are Carcilator's own (Verilator's are its optimiser's node counts,
//! which have no meaning here) and so are the stage names (`front`, `elab`, `opt`,
//! `sched-codegen`, `cargo-build`, `released`). A test or script that greps a stage by
//! `\d+_<name>` finds the stage of the same role; the numbers are a measurement of this run.
//!
//! Every field, in file order:
//!
//! `Information:`
//! * `Version`: the driver's version. `Arguments`: the command line.
//! * `Build jobs`: `-j`/`--build-jobs` (1 when neither was given; cargo then uses every CPU).
//! * `Verilate jobs`: `-j`/`--verilate-jobs`.
//!
//! `Global Statistics:` (counts, set by the stage that knows them)
//! * `Input, Verilog files given` / `Input, Verilog bytes read`: the source files on the command
//!   line (their directory-listed `-y` and `` `include `` files are not counted).
//! * `Design, definitions|instances|variables|processes|functions|bodies`: size of the elaborated
//!   CIR design (unique module bodies, hierarchy nodes, variables over all definitions, ...).
//! * `Design, ops before opt` / `Design, ops after opt`: CIR operations in all bodies.
//! * `Optimizations, <what>`: counters of `carc_opt` (constants folded, ops simplified, common
//!   subexpressions removed, dead ops, dead stores, pipeline iterations).
//! * `Codegen, functions|static units|static ops|max function ops|crates`: what the native
//!   generator emitted (`carc_codegen_native::GenReport`).
//! * `Peak Memory Usage (MB)`: peak resident set of the driver process (`VmHWM`); the `cargo` and
//!   `rustc` children are not included.
//!
//! `Performance Statistics:` (seconds of wall time since the stage before; `TOTAL` is their sum)
//! * `Stage, Elapsed time (sec), NNN_front`: slang parse, elaboration and lint.
//! * `NNN_elab`: elaboration to CIR. `NNN_opt`: the CIR optimiser.
//! * `NNN_sched-codegen`: scheduling and generation of the Rust crates (also run, without
//!   writing, for a `--cc --stats` verilation that builds nothing, so the file always reports it).
//! * `NNN_cargo-build`: `cargo build` of the generated workspace (with `--build`/`--binary`).
//! * `NNN_released`: writing the outputs and releasing the design (the last stage).
//! * `Stage, Memory peak (MB), NNN_<stage>`: the driver's peak resident set after the stage.

use carc_options::options::Options;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::Instant;

struct State {
    last: Instant,
    stages: Vec<(String, f64, f64)>,
    counters: BTreeMap<String, u64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let st = g.get_or_insert_with(|| State {
        last: Instant::now(),
        stages: Vec::new(),
        counters: BTreeMap::new(),
    });
    f(st)
}

/// Start the clock (the first stage is measured from here).
pub fn init() {
    with(|s| s.last = Instant::now());
}

/// End a stage: the wall time since the previous stage ended is recorded under `name`.
pub fn stage(name: &str) {
    let mem = peak_mb();
    with(|s| {
        let now = Instant::now();
        let dt = now.duration_since(s.last).as_secs_f64();
        s.last = now;
        let n = s.stages.len() + 1;
        s.stages.push((format!("{n:03}_{name}"), dt, mem));
    });
}

/// Set counter `name` (a `Global Statistics` line).
pub fn count(name: &str, v: u64) {
    with(|s| {
        s.counters.insert(name.to_owned(), v);
    });
}

/// Add `v` to counter `name`.
pub fn add(name: &str, v: u64) {
    with(|s| {
        *s.counters.entry(name.to_owned()).or_insert(0) += v;
    });
}

/// Peak resident set of this process in MB (`VmHWM`), 0 where `/proc` is unavailable.
fn peak_mb() -> f64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return 0.0;
    };
    text.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|r| r.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

/// The file text for the state so far (`released` is added as the last stage).
fn render(opts: &Options, args: &[String]) -> String {
    stage("released");
    count("Peak Memory Usage (MB)", peak_mb().round() as u64);
    let (stages, counters) = with(|s| (s.stages.clone(), s.counters.clone()));
    let mut out = String::from("Carcilator Statistics Report\n\nInformation:\n");
    let _ = writeln!(out, "  Version: Carcilator {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "  Arguments: {}", args.join(" "));
    let _ = writeln!(out, "  Build jobs: {}", opts.build_jobs);
    let _ = writeln!(out, "  Verilate jobs: {}", opts.verilate_jobs);
    out.push_str("\nGlobal Statistics:\n\n");
    let width = counters
        .keys()
        .map(String::len)
        .chain(
            stages
                .iter()
                .map(|(n, ..)| "Stage, Elapsed time (sec), ".len() + n.len()),
        )
        .max()
        .unwrap_or(0);
    for (k, v) in &counters {
        let _ = writeln!(out, "  {k:<width$} {v:>9}");
    }
    out.push_str("\nPerformance Statistics:\n\n");
    let mut total = 0.0;
    for (n, dt, _) in &stages {
        total += dt;
        let k = format!("Stage, Elapsed time (sec), {n}");
        let _ = writeln!(out, "  {k:<width$} {dt:>9.6}");
    }
    let k = "Stage, Elapsed time (sec), TOTAL";
    let _ = writeln!(out, "  {k:<width$} {total:>9.6}");
    for (n, _, mem) in &stages {
        let k = format!("Stage, Memory peak (MB), {n}");
        let _ = writeln!(out, "  {k:<width$} {mem:>9.1}");
    }
    out
}

/// Write `<Mdir>/<prefix>__stats.txt` when `--stats` (or `--stats-vars`) was given.
///
/// # Errors
/// The message of an I/O failure (the caller reports it as `%Error`).
pub fn write(opts: &Options, args: &[String], prefix: &str) -> Result<(), String> {
    if !opts.flag("stats") {
        return Ok(());
    }
    let path = std::path::Path::new(&opts.mdir).join(format!("{prefix}__stats.txt"));
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&path, render(opts, args))
        .map_err(|e| format!("%Error: Can't write file: {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_names_are_numbered_and_counters_listed() {
        init();
        stage("front");
        stage("elab");
        count("Design, instances", 3);
        add("Design, instances", 2);
        let o = Options::parse(&["--stats".to_owned(), "x.v".to_owned()]).expect("options");
        let t = render(&o, &["--stats".to_owned(), "x.v".to_owned()]);
        assert!(t.contains("Stage, Elapsed time (sec), 001_front"), "{t}");
        assert!(t.contains("Stage, Elapsed time (sec), 002_elab"), "{t}");
        assert!(t.contains("Stage, Elapsed time (sec), 003_released"), "{t}");
        assert!(t.contains("Design, instances"), "{t}");
        assert!(t.contains("Peak Memory Usage (MB)"), "{t}");
        let inst = t
            .lines()
            .find(|l| l.contains("Design, instances"))
            .expect("line");
        assert!(inst.trim_end().ends_with(" 5"), "{inst}");
        assert!(t.contains("Build jobs: 1"), "{t}");
    }
}
