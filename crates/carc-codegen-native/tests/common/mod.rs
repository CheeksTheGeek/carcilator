// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The hybrid backend's helpers, with `run_generated` replaced by the native generator, so the
//! hybrid's `ops.rs` / `designs.rs` / `random.rs` run unchanged against the native backend.
#![allow(dead_code, unused_imports)]
#[path = "../../../carc-codegen-rust/tests/common/mod.rs"]
mod hybrid;
use carc_ir::Design;
pub use hybrid::{fin, interp, module, one_initial, show, stop, var};

pub fn rust_equals_interp(d: &Design, name: &str) {
    let want = interp(d);
    let got = run_generated(d, name);
    assert_eq!(want, got, "{name}: native Rust differs from interpreter");
}

/// Generate with the native generator (no fallback), build and run `d`.
pub fn run_generated(d: &Design, name: &str) -> (i32, String) {
    native_run::run(d, name)
}

/// Units the static `eval` of the most recent `run_generated` on this thread ran (0: the whole
/// design went through the event kernel).
pub fn last_static_units() -> usize {
    native_run::LAST_STATIC.with(|c| c.get())
}

/// Units the static planner had to keep on the event kernel because the emitter could not
/// express them (`Incomplete`) in the most recent `run_generated` on this thread.
pub fn last_forced_dynamic() -> usize {
    native_run::LAST_FORCED.with(|c| c.get())
}

/// Event-driven units of the static plan of the most recent `run_generated` on this thread.
pub fn last_dynamic_units() -> usize {
    carc_codegen_native::last_dynamic_units()
}

/// Arrays the most recent `run_generated` on this thread took out of the native fields.
pub fn last_excluded_arrays() -> usize {
    carc_codegen_native::last_excluded_arrays()
}

/// Crates (the binary and the libraries of a split) the most recent `run_generated` on this thread built.
pub fn last_crates() -> usize {
    native_run::LAST_CRATES.with(|c| c.get())
}

/// The stderr of the most recent `run_generated` on this thread (runtime statistics such as `CARC_RT_STATS=1`).
pub fn last_stderr() -> String {
    native_run::LAST_ERR.with(|c| c.borrow().clone())
}

/// The generated Rust source (every `.rs` file of the workspace except the runtime's) of the most
/// recent `run_generated` on this thread.
pub fn last_source() -> String {
    native_run::LAST_SRC.with(|c| c.borrow().clone())
}

/// Like [`run_generated`], with hierarchy inlining off: a hierarchy the per-Definition static plan
/// refuses runs through the event-kernel hierarchy emitter (`hier.rs`).
/// Like [`run_generated`] with `--legacy-change-init` (Verilator 5.053: change terms fire at time 0).
pub fn run_generated_legacy_init(d: &Design, name: &str) -> (i32, String) {
    native_run::CHANGE_INIT.with(|c| c.set(true));
    let out = native_run::run(d, name);
    native_run::CHANGE_INIT.with(|c| c.set(false));
    out
}

pub fn run_generated_hier(d: &Design, name: &str) -> (i32, String) {
    native_run::NO_INLINE.with(|c| c.set(true));
    let out = native_run::run(d, name);
    native_run::NO_INLINE.with(|c| c.set(false));
    out
}

/// Like [`run_generated`], with `max_ops_per_fn` = `max` (tiny values split every body, static
/// unit, start-up list and World initialiser into many functions).
pub fn run_generated_split(d: &Design, name: &str, max: usize, hier: bool) -> (i32, String) {
    native_run::MAX_OPS.with(|c| c.set(max));
    native_run::NO_INLINE.with(|c| c.set(hier));
    let out = native_run::run(d, name);
    native_run::NO_INLINE.with(|c| c.set(false));
    native_run::MAX_OPS.with(|c| c.set(0));
    out
}

/// Like [`run_generated`], with `defs_per_group` Definitions per group crate; returns the output
/// and the number of group crates generated.
pub fn run_generated_grouped(
    d: &Design,
    name: &str,
    defs_per_group: usize,
) -> ((i32, String), usize) {
    let out = native_run::run_opts(d, name, None, Some(defs_per_group));
    (out, native_run::LAST_GROUPS.with(|c| c.get()))
}

/// Like [`run_generated`], with a Rust testbench (`fn testbench(top: &mut V<top>) -> i32`).
pub fn run_generated_tb(d: &Design, name: &str, testbench: &str) -> (i32, String) {
    native_run::run_tb(d, name, Some(testbench))
}

/// Like [`run_generated_tb`], with a traceable model (`--trace`).
pub fn run_generated_trace_tb(d: &Design, name: &str, testbench: &str) -> (i32, String) {
    native_run::TRACE.with(|c| c.set(true));
    let out = native_run::run_tb(d, name, Some(testbench));
    native_run::TRACE.with(|c| c.set(false));
    out
}

mod native_run {
    use carc_ir::Design;
    use std::sync::Mutex;

    thread_local! {
        pub static LAST_STATIC: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static LAST_CRATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static LAST_GROUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static LAST_FORCED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static MAX_OPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub static TRACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub static NO_INLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub static CHANGE_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub static LAST_ERR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
        pub static LAST_SRC: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }

    fn read_sources(dir: &std::path::Path, out: &mut String) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "target") {
                    read_sources(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && let Ok(t) = std::fs::read_to_string(&p)
            {
                out.push_str(&t);
            }
        }
    }

    /// Designs the native generator rejects on purpose (milestone 1), each run by the hybrid
    /// instead: `hier`/`pipeline3` need hierarchy (stage 3), `fork_join` needs fork.
    const EXPECTED_FALLBACK: &[&str] = &["hier", "pipeline3", "fork_join"];

    pub fn run(d: &Design, name: &str) -> (i32, String) {
        run_tb(d, name, None)
    }

    pub fn run_tb(d: &Design, name: &str, testbench: Option<&str>) -> (i32, String) {
        run_opts(d, name, testbench, None)
    }

    pub fn run_opts(
        d: &Design,
        name: &str,
        testbench: Option<&str>,
        defs_per_group: Option<usize>,
    ) -> (i32, String) {
        static CARGO: Mutex<()> = Mutex::new(());
        let bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let tmp = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        // One workspace per process: a test that runs its own binary again as a child (with a
        // generation-time switch set) must not wipe the workspace the parent's other tests are
        // building in. Workspaces of processes that have exited are removed (the test binary's
        // name is the same in every worktree that shares a target directory, so an old workspace
        // lists members whose runtime paths no longer exist).
        let pid = std::process::id();
        let dir = tmp.join(format!("carc-cn-{bin}-{pid}"));
        static FRESH: std::sync::Once = std::sync::Once::new();
        FRESH.call_once(|| {
            let _ = std::fs::remove_dir_all(tmp.join(format!("carc-cn-{bin}")));
            let stem = format!("carc-cn-{bin}-");
            for e in std::fs::read_dir(&tmp).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                let Some(p) = n.strip_prefix(&stem) else {
                    continue;
                };
                if p.parse::<u32>().is_ok_and(|p| {
                    p == pid || !std::path::Path::new(&format!("/proc/{p}")).exists()
                }) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        });
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(|p| std::path::PathBuf::from(p).join("native-tests"))
            .unwrap_or_else(|| tmp.join("carc-cn-target"));
        let prefix: String = format!("n_{name}")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let own = format!("{prefix}_");
        let opts = carc_codegen_native::GenOptions {
            crate_prefix: prefix,
            testbench: testbench.map(str::to_string),
            defs_per_group: defs_per_group.unwrap_or(20),
            inline_hier: !NO_INLINE.with(|c| c.get()),
            change_init: CHANGE_INIT.with(|c| c.get()),
            // `CARC_TEST_MAX_OPS=5 cargo test` runs the whole suite fully split
            max_ops_per_fn: match MAX_OPS.with(|c| c.get()) {
                0 => std::env::var("CARC_TEST_MAX_OPS")
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(3000),
                n => n,
            },
            trace: TRACE
                .with(|c| c.get())
                .then(carc_codegen_native::TraceOpts::default),
            ..Default::default()
        };
        let exe = {
            let _g = CARGO.lock().unwrap_or_else(|e| e.into_inner());
            let rep = match carc_codegen_native::generate(d, &opts, &dir) {
                Ok(r) => r,
                Err(carc_codegen_native::GenError::Unsupported(why))
                    if EXPECTED_FALLBACK.contains(&name) =>
                {
                    eprintln!("FALLBACK {name}: {why}");
                    return super::hybrid::run_generated(d, name);
                }
                Err(e) => panic!("{name}: {e}"),
            };
            if std::env::var_os("CARC_STATIC_LOG").is_some() {
                eprintln!(
                    "NATIVE-STATIC {name} units={} why={:?}",
                    rep.static_units, rep.static_why
                );
            }
            LAST_STATIC.with(|c| c.set(rep.static_units));
            LAST_FORCED.with(|c| c.set(rep.forced_dynamic));
            LAST_SRC.with(|c| {
                let mut src = String::new();
                // The workspace is shared by every test of the binary (one crate set per
                // design under `c/`): only this design's crates are its source.
                let crates = rep.workspace.join("c");
                match std::fs::read_dir(&crates) {
                    Ok(rd) => {
                        let mut n = 0;
                        for e in rd.flatten() {
                            if e.file_name().to_string_lossy().starts_with(&own) {
                                read_sources(&e.path(), &mut src);
                                n += 1;
                            }
                        }
                        LAST_CRATES.with(|c| c.set(n));
                    }
                    Err(_) => read_sources(&rep.workspace, &mut src),
                }
                // `CARC_TEST_DUMP_SRC=<dir>` keeps every design's source as `<dir>/<name>.rs`
                if let Some(dd) = std::env::var_os("CARC_TEST_DUMP_SRC") {
                    let _ = std::fs::create_dir_all(&dd);
                    let _ =
                        std::fs::write(std::path::Path::new(&dd).join(format!("{name}.rs")), &src);
                }
                *c.borrow_mut() = src;
            });
            LAST_GROUPS.with(|c| c.set(rep.groups.len()));
            carc_codegen_native::build(&rep, &target).unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let out = std::process::Command::new(&exe)
            .output()
            .unwrap_or_else(|e| panic!("{name}: run {}: {e}", exe.display()));
        LAST_ERR.with(|c| *c.borrow_mut() = String::from_utf8_lossy(&out.stderr).into_owned());
        // lane v10-tiers: `CARC_TIER_STATS=1` prints the tier switches of every run
        for l in String::from_utf8_lossy(&out.stderr).lines() {
            if l.starts_with("carc-tier:") {
                eprintln!("{name}: {l}");
            }
        }
        let text: String = String::from_utf8_lossy(&out.stdout)
            .split_inclusive('\n')
            .filter(|l| !(l.starts_with("- S i m u l a t i o n") || l.starts_with("- Verilator: ")))
            .collect();
        if out.status.code().is_none() || out.status.code() == Some(101) {
            eprintln!(
                "{name}: the model died ({:?}):\n{}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
        }
        (out.status.code().unwrap_or(-1), text)
    }
}
