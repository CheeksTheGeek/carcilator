// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The v2 `--binary` path: slang design -> CIR (`carc-elab`) -> `carc-opt` -> generated Rust
//! workspace (`carc-codegen-rust`) -> `cargo build --offline` -> `<Mdir>/<exeName>`.
//!
//! The generated workspace lives in `<Mdir>/<prefix>_rs2` (the frozen `--reference-port` pipeline
//! uses `<prefix>_rs`). Its target directory is a free slot under `$CARCILATOR_TARGET_DIR` when set
//! (share it between runs to keep the runtime crates built), else `<workspace>/target`.

use crate::options::Options;
use carc_util::Diag;
use std::path::{Path, PathBuf};

/// The cargo target directory for the generated workspace `ws`, and the lock file that reserves it
/// (held until the built executable is copied out). `$CARCILATOR_TARGET_DIR` names a directory
/// shared between runs to keep the runtime crates built; cargo serializes every build that uses
/// one target directory, so concurrent runs (the regression driver's `-j N`) each take the first
/// free `slot<k>` under it. Without it, `<ws>/target`.
pub(crate) fn target_dir(ws: &Path) -> (PathBuf, Option<std::fs::File>) {
    const SLOTS: u32 = 64;
    let base = match std::env::var_os("CARCILATOR_TARGET_DIR") {
        Some(t) if !t.is_empty() => PathBuf::from(t),
        _ => return (ws.join("target"), None),
    };
    if std::fs::create_dir_all(&base).is_err() {
        return (base, None);
    }
    let open = |k: u32| {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(base.join(format!("slot{k}.lock")))
            .ok()
    };
    for k in 0..SLOTS {
        if let Some(f) = open(k)
            && f.try_lock().is_ok()
        {
            return (base.join(format!("slot{k}")), Some(f));
        }
    }
    // Every slot is busy: wait for one.
    let k = std::process::id() % SLOTS;
    match open(k) {
        Some(f) if f.lock().is_ok() => (base.join(format!("slot{k}")), Some(f)),
        _ => (base, None),
    }
}

/// `--stats` counters of the elaborated design (`Design, ...` of `stats.rs`), keyed by `label`.
pub(crate) fn count_design(d: &carc_ir::Design, ops_label: &str) {
    let ops = |d: &carc_ir::Design| -> u64 {
        let in_defs = d
            .defs
            .iter()
            .flat_map(|def| def.bodies.iter())
            .map(|b| b.values.len() as u64);
        let in_pkgs = d
            .packages
            .iter()
            .flat_map(|p| p.bodies.iter())
            .map(|b| b.values.len() as u64);
        in_defs.chain(in_pkgs).sum()
    };
    crate::stats::count("Design, definitions", d.defs.len() as u64);
    crate::stats::count("Design, instances", d.insts.len() as u64);
    crate::stats::count(
        "Design, variables",
        d.defs.iter().map(|x| x.vars.len() as u64).sum(),
    );
    crate::stats::count(
        "Design, processes",
        d.defs.iter().map(|x| x.procs.len() as u64).sum(),
    );
    crate::stats::count(
        "Design, functions",
        d.defs.iter().map(|x| x.funcs.len() as u64).sum(),
    );
    crate::stats::count(
        "Design, bodies",
        d.defs.iter().map(|x| x.bodies.len() as u64).sum(),
    );
    crate::stats::count(ops_label, ops(d));
}

/// The `Optimizations, ...` counters of `carc_opt` for `--stats`.
pub(crate) fn count_opt(st: &carc_opt::Stats) {
    for (k, v) in [
        ("constants folded", st.folded),
        ("ops simplified", st.simplified),
        ("branches folded", st.branches_folded),
        ("blocks merged", st.blocks_merged),
        ("blocks removed", st.blocks_removed),
        ("common subexpressions removed", st.cse),
        ("local reads forwarded", st.forwarded),
        ("dead ops deleted", st.dead_ops),
        ("branches converted to selects", st.if_converted),
        ("dead local stores deleted", st.dead_stores),
        ("dead variable writes deleted", st.dead_var_writes),
        ("pipeline iterations", st.iterations),
    ] {
        crate::stats::count(&format!("Optimizations, {k}"), v);
    }
}

/// A crate with at least this much source (bytes) is built with rustc's parallel front end. On a
/// single 55 MB crate (VeeR-EH2 hiperf) `-Zthreads=4` took the type and
/// borrow check from 62 s to 23 s (build 122 s -> 87 s). A small crate gains nothing.
/// The limit was 16 MB, which left VeeR-EL2 and Vortex mini (15 MB crates, 34 s -> 26 s with it) and
/// every design cut into 8 MB library crates (which build as a chain: the next crate waits for the
/// front end of the one before) on the serial front end (docs/spikes/v8-build3.md).
/// `CARC_RUSTC_THREADS_MIN_MB=16` restores the old limit.
fn rustc_threads_min_bytes() -> u64 {
    std::env::var("CARC_RUSTC_THREADS_MIN_MB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(2)
        << 20
}

/// `-Zthreads` for the generated workspace `ws`: `CARC_RUSTC_THREADS=<n>` (0 or 1 = off), else the
/// CPUs this process may use, at most 8, when one crate's sources are big enough. `CARC_NO_RUSTC_THREADS=1`
/// turns it off.
fn rustc_threads(ws: &Path) -> Option<usize> {
    if std::env::var_os("CARC_NO_RUSTC_THREADS").is_some() {
        return None;
    }
    let given = std::env::var("CARC_RUSTC_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let mut n = given.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
    });
    if n < 2 {
        return None;
    }
    let mut biggest = 0u64;
    let mut crates = 0usize;
    for c in std::fs::read_dir(ws.join("c")).ok()?.flatten() {
        crates += 1;
        let Ok(rd) = std::fs::read_dir(c.path().join("src")) else {
            continue;
        };
        let bytes = rd
            .flatten()
            .filter_map(|f| f.metadata().ok())
            .map(|m| m.len())
            .sum::<u64>();
        biggest = biggest.max(bytes);
    }
    // Several crates build side by side (cargo runs one rustc per ready crate): each front end then
    // needs fewer threads, and the others only add system time (XiangShan mini, 6 CPUs, 24 crates:
    // 146 s at 6 threads, 128 s at 3; CPU 620 s against 493 s). `CARC_RUSTC_THREADS=<n>` is taken as given.
    if given.is_none() && crates > MANY_CRATES {
        n = n.min(MANY_CRATES_THREADS);
    }
    (biggest >= rustc_threads_min_bytes()).then_some(n)
}

/// A workspace with more library crates than this runs a few front-end threads per rustc.
const MANY_CRATES: usize = 4;
const MANY_CRATES_THREADS: usize = 3;

/// The `RUSTC_WORKSPACE_WRAPPER` of a self-profile step: runs rustc and, for a compilation (`--crate-name`) of a crate that takes the
/// profile, appends `$CARC_STEP_FLAGS`. The crates named in `$CARC_STEP_SKIP` are compiled as they are. `$CARC_STEP_LOG` names a file that gets one line per compilation that takes the flags (a diagnostic).
const STEP_WRAPPER: &str = "#!/bin/sh\nrustc=\"$1\"; shift\nname=; prev=\nfor a in \"$@\"; do\n  [ \"$prev\" = --crate-name ] && name=$a\n  prev=$a\ndone\ncase \"$name\" in \"\"|___) exec \"$rustc\" \"$@\";; esac\ncase \" ${CARC_STEP_SKIP-} \" in *\" $name \"*) exec \"$rustc\" \"$@\";; esac\n[ -n \"${CARC_STEP_LOG-}\" ] && echo \"$name $CARC_STEP_FLAGS :: $*\" >> \"$CARC_STEP_LOG\"\nexec \"$rustc\" \"$@\" ${CARC_STEP_FLAGS-}\n";

/// The script lives in the generated workspace, not the target directory: cargo mixes the wrapper's path into the `-C metadata` of
/// every crate (hence into its symbol names), and the instrumented and the profile build use different target directories.
fn install_step_wrapper(workspace: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let p = workspace.join("carc-step-wrapper.sh");
    if std::fs::read_to_string(&p).ok().as_deref() != Some(STEP_WRAPPER) {
        let tmp = workspace.join(format!("carc-step-wrapper.sh.{}", std::process::id()));
        std::fs::write(&tmp, STEP_WRAPPER)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp, &p)?;
    }
    wait_until_executable(&p);
    std::fs::canonicalize(&p)
}

/// A script just written can fail to `exec` with `ETXTBSY` ("Text file busy"): another thread's `fork` copied the write
/// descriptor before the child reached its own `exec`, and the file stays "open for writing" until that child execs. The window
/// is a few microseconds; run the script once (`<script> true`, which the step wrapper turns into `exec true`) until it starts.
pub(crate) fn wait_until_executable(script: &Path) {
    for _ in 0..200 {
        match std::process::Command::new(script).arg("true").status() {
            Err(e) if e.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => return,
        }
    }
}

/// The step flags reach rustc through a wrapper, which cargo's fingerprint does not see: drop the fingerprints of the packages that take
/// the profile whenever the flags of the build in `target` change (`<target>/.carc-step` holds the last ones), so that cargo rebuilds them.
fn invalidate_hot(target: &Path, workspace: &Path, plain: &[String], step: &str) {
    let marker = target.join(".carc-step");
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(step) {
        return;
    }
    let fp = target.join("release").join(".fingerprint");
    if let (Ok(crates), Ok(fps)) = (
        std::fs::read_dir(workspace.join("c")),
        std::fs::read_dir(&fp),
    ) {
        let hot: Vec<String> = crates
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !plain.contains(n))
            .collect();
        for e in fps.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some((pkg, hash)) = name.rsplit_once('-')
                && hash.len() == 16
                && hot.iter().any(|h| h == pkg)
            {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let _ = std::fs::create_dir_all(target);
    let _ = std::fs::write(&marker, step);
}

/// `cargo build` of one package of a generated workspace: the Rust equivalent of the `make`
/// Verilator runs for `--build`. `-j`/`--build-jobs` become cargo's `-j`; without either cargo
/// uses every CPU (Verilator's default of one job would serialise rustc for no reason).
/// Returns `<target>/release/<exe>`.
pub(crate) fn cargo_build(
    jobs: Option<i32>,
    workspace: &Path,
    package: &str,
    exe: &str,
    target: &Path,
) -> Result<PathBuf, String> {
    cargo_build_pgo(jobs, workspace, package, exe, target, None)
}

/// [`cargo_build`] with the rustc profile-guided-optimisation flags of one step of the build-time self-profile
/// (`selfpgo`): `Some(step)` adds `-C profile-generate=<dir>` or `-C profile-use=<file>` to the flags of the build.
pub(crate) fn cargo_build_pgo(
    jobs: Option<i32>,
    workspace: &Path,
    package: &str,
    exe: &str,
    target: &Path,
    pgo: Option<&crate::selfpgo::Step>,
) -> Result<PathBuf, String> {
    let mut cmd = std::process::Command::new("cargo");
    carc_codegen_native::apply_toolchain(&mut cmd);
    cmd.args(["build", "--offline", "--release", "-p", package])
        .arg("--manifest-path")
        .arg(workspace.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target)
        // rustc recurses on nested expressions and blocks; a generated unit nests deeper than the
        // default 8 MB thread stack allows (XiangShan: "rustc unexpectedly overflowed its stack").
        .env(
            "RUST_MIN_STACK",
            std::env::var("RUST_MIN_STACK").unwrap_or_else(|_| "1073741824".to_string()),
        );
    if let Some(j) = jobs.filter(|&j| j > 0) {
        cmd.arg("-j").arg(j.to_string());
    }
    // `CARC_CARGO_TIMINGS=1`: cargo's per-crate timing report (`<target>/cargo-timings/*.html`)
    if std::env::var_os("CARC_CARGO_TIMINGS").is_some() {
        cmd.arg("--timings");
    }
    let user_flags = std::env::var("RUSTFLAGS").unwrap_or_default();
    // the caller's flags plus the self-profile step's: the pool key (`seed`) stays the plain caller's value
    let build_flags = match pgo.map(crate::selfpgo::Step::flags) {
        Some(f) if user_flags.is_empty() => f,
        Some(f) => format!("{user_flags} {f}"),
        None => user_flags.clone(),
    };
    let threads = rustc_threads(workspace);
    // Where the step's flags go ([`invalidate_hot`] and the comment below): through the workspace wrapper to the hot generated crates,
    // whether or not the runtime comes from the pool. A build without the pool (`CARC_NO_RT_PREBUILD`, or `seed` failing under load or a
    // pruned pool) used to put them into `RUSTFLAGS`, so that the wrapper never ran: the same step then built another set of crates
    // (the cold ones too, the runtime twice) without a word, and the step log of the self-profile tests stayed empty (lane v10-flake).
    let step: Vec<String> = pgo
        .map(crate::selfpgo::Step::flags)
        .iter()
        .flat_map(|f| f.split_whitespace().map(str::to_owned))
        .collect();
    let rt_too = std::env::var_os("CARC_PGO_RT").is_some();
    let env_flags = if rt_too {
        build_flags.clone()
    } else {
        user_flags.clone()
    };
    if !rt_too {
        let plain = carc_codegen_native::pgo_plain_crates(workspace);
        invalidate_hot(target, workspace, &plain, &step.join(" "));
        if !step.is_empty() {
            match install_step_wrapper(workspace) {
                Ok(w) => {
                    cmd.env("RUSTC_WORKSPACE_WRAPPER", w)
                        .env("CARC_STEP_FLAGS", step.join(" "))
                        .env("CARC_STEP_SKIP", plain.join(" "));
                }
                Err(e) => return Err(format!("%Error: cannot write the rustc wrapper: {e}")),
            }
        }
    }
    // rustc's parallel front end (type check and borrow check of the bodies run on `n` threads)
    // needs the nightly flag; `RUSTC_BOOTSTRAP` allows it on the pinned stable.
    let prebuilt = if crate::rtpool::enabled() {
        crate::rtpool::seed(workspace, package, target, &user_flags)
    } else {
        None
    };
    if let Some(pre) = prebuilt {
        // The design-dependent flags go to the generated crates only (`rustflags` of the profile),
        // so the runtime and its dependencies build the same way for every design and come from
        // the pool (`rtpool`). `RUSTFLAGS` is the same for every design too.
        let mut member: Vec<String> = carc_codegen_native::frontend_threads_flags(threads);
        let base = carc_codegen_native::rustflags(&build_flags);
        member.extend(carc_codegen_native::unroll_flag(workspace, &base));
        member.extend(carc_codegen_native::align_flag(workspace, &base));
        // The profile step's flags (`-C profile-generate`, `-C profile-use`, `--cfg carc_xres`) must reach the hot generated crates
        // and nothing else: in `RUSTFLAGS` they reach the runtime too, whose fingerprint then differs from the pooled build's, so cargo
        // builds the runtime (17-20 CPU-seconds) once for the instrumented model and once for the profile build; the crates built at
        // opt-level 0/1 (four-state bodies, start-up code: `pgo_plain_crates`) would be built twice as well. In the profile's
        // `rustflags` they change the `-C metadata` of the crate, hence its symbol names, and the profile (keyed by those names) matches
        // nothing (measured: BlackParrot +36 % cycles). So they go through `RUSTC_WORKSPACE_WRAPPER`, which cargo hashes into neither.
        // That makes a stale artifact possible (flags the fingerprint cannot see), so the hot packages' fingerprints are dropped
        // whenever the step changes ([`invalidate_hot`]). `CARC_PGO_RT=1` puts the flags back into `RUSTFLAGS` (the old placement).
        cmd.env("RUSTC_BOOTSTRAP", "1")
            .env("RUSTFLAGS", carc_codegen_native::rustflags(&env_flags))
            .args(["-Z", "profile-rustflags"])
            .arg("--config")
            .arg(format!(
                "profile.release.rustflags={}",
                crate::rtpool::toml_array(&member)
            ))
            .arg("--config")
            .arg(format!(
                "profile.release.package.\"*\".rustflags={}",
                crate::rtpool::toml_array(&pre.rt_flags)
            ));
    } else {
        let mut flags = env_flags;
        let tf = carc_codegen_native::frontend_threads_flags(threads);
        if !tf.is_empty() {
            if !flags.is_empty() {
                flags.push(' ');
            }
            flags.push_str(&tf.join(" "));
            cmd.env("RUSTC_BOOTSTRAP", "1");
        }
        // direct calls between the generated crates (`carc_codegen_native::rustflags_for`)
        cmd.env(
            "RUSTFLAGS",
            carc_codegen_native::rustflags_for(workspace, &flags),
        );
    }
    let out = cmd
        .output()
        .map_err(|e| format!("%Error: cannot run cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo build of generated crate {package} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(target.join("release").join(exe))
}

fn fail(msg: &str) -> i32 {
    eprintln!("{msg}");
    1
}

/// True when the native generator is selected and the command line is the regression driver's
/// `-cc --exe <prefix>__main.cpp` form, or `--exe --main` (Verilator generates the main and builds
/// it through its makefile): the generated model is then built into the executable the driver's
/// `make` step would have produced (as `--interp` does). Rust equivalent of `--exe --main`: the
/// same generated-main executable `--binary` builds, installed as `<Mdir>/<prefix>`.
pub fn native_driver(opts: &Options) -> bool {
    (codegen_env().is_some() || check_file().is_some())
        && opts.exe
        && (opts.main
            || matches!(
                crate::dpi_lib::classify(opts),
                Ok(p) if p.driver.is_some() || p.tb.is_some() || p.vpi_main || p.cpp_main.is_some()
            ))
}

/// Why a `--exe` command line that the native generator is meant to build cannot be: a
/// command that produces nothing must fail, not exit 0 (the driver's `make` would then die
/// with "<prefix>.mk: No such file", far from the cause).
pub fn exe_build_error(opts: &Options) -> Option<String> {
    if !(codegen_env().is_some() || check_file().is_some())
        || !opts.exe
        || opts.main
        || opts.binary
        || native_driver(opts)
    {
        return None;
    }
    for f in &opts.cpp_files {
        if !Path::new(&crate::dpi_lib::resolve(opts, f)).exists() {
            return Some(format!("%Error: Cannot find the --exe file '{f}'"));
        }
    }
    match crate::dpi_lib::classify(opts) {
        Err(why) => Some(format!(
            "%Error: Unsupported: --exe main is not supported by the native generator: {why}"
        )),
        Ok(p) if p.driver.is_none() && p.tb.is_none() && !p.vpi_main && p.cpp_main.is_none() => {
            Some(format!(
                "%Error: Unsupported: no main() found among the --exe files {:?}; the native generator has nothing to build",
                opts.cpp_files
            ))
        }
        Ok(_) => None,
    }
}

/// `CARCILATOR_CODEGEN`: `Some(false)` for `native` (unsupported designs fall back to the
/// hybrid), `Some(true)` for `native-only` (they fail), `None` otherwise.
/// `--unroll-count` / `--unroll-stmts` bound the loops that are folded, like Verilator's unroller.
pub(crate) fn bitfold_config(opts: &Options) -> carc_codegen_native::BitFoldConfig {
    carc_codegen_native::BitFoldConfig {
        count: opts.int("unroll-count").max(0) as u64,
        stmts: opts.int("unroll-stmts").max(0) as u64,
        vars: std::env::var_os("CARC_NO_BITFOLD_VAR").is_none(),
    }
}

fn codegen_env() -> Option<bool> {
    match std::env::var("CARCILATOR_CODEGEN").as_deref() {
        Ok("native") => Some(false),
        Ok("native-only") => Some(true),
        _ => None,
    }
}

/// `CARCILATOR_NATIVE_CHECK=<file>`: instead of building, run the native generator and append
/// `<test>\t<verdict>` to the file (`OK`, or `UNSUPPORTED: <first reason>`). The test name is the
/// `obj_vlt/<test>` component of `-Mdir`. Driven by `cargo xtask native-gaps`.
fn check_file() -> Option<PathBuf> {
    std::env::var_os("CARCILATOR_NATIVE_CHECK")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn record_verdict(file: &Path, mdir: &str, verdict: &str) {
    use std::io::Write as _;
    let test = mdir
        .split_once("obj_vlt/")
        .map_or(mdir, |(_, r)| r)
        .split('/')
        .next()
        .unwrap_or(mdir);
    let line = format!("{test}\t{}\n", verdict.replace(['\n', '\t'], " "));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Verilate without building (`-cc` with no harness, `-E`, a generated main that is never built):
/// elaborate to CIR so the design's own errors are reported, then stop.
pub fn verilate_only(opts: &Options, design: &sv_lang::Design, diag: &mut Diag) -> i32 {
    diag.exit_if_errors();
    let Some(mut d) = crate::interp_run::elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    if let Some(e) = savable_error(opts, &d) {
        return fail(e);
    }
    // `V3EmitCSyms` writes the DPI header whenever the design has imports or exports; with
    // `--dpi-hdr-only` it is the only output.
    if !d.imports.is_empty() || !d.exports.is_empty() {
        let prefix = if opts.prefix.is_empty() {
            crate::default_prefix(opts)
        } else {
            opts.prefix.clone()
        };
        let mdir = Path::new(&opts.mdir);
        let text = crate::dpi_lib::dpi_header(&prefix, &d);
        if let Err(e) = std::fs::create_dir_all(mdir)
            .and_then(|()| std::fs::write(mdir.join(format!("{prefix}__Dpi.h")), text))
        {
            return fail(&format!(
                "%Error: Can't write the DPI header in {}: {e}",
                mdir.display()
            ));
        }
    }
    if opts.flag("dpi-hdr-only") {
        return 0;
    }
    crate::stats::stage("elab");
    if opts.flag("stats") {
        // Nothing is built, but the statistics report what the pipeline does with this design:
        // optimise, then plan the generated code (scheduling included) without writing it.
        count_design(&d, "Design, ops before opt");
        let st = carc_opt::optimize(&mut d, &carc_opt::Options::default());
        count_opt(&st);
        count_design(&d, "Design, ops after opt");
        crate::stats::stage("opt");
        let gopts = carc_codegen_native::GenOptions {
            crate_prefix: "n".into(),
            ..Default::default()
        };
        if let Err(e) = carc_codegen_native::check(&d, &gopts) {
            crate::stats::count("Codegen, unsupported designs", 1);
            eprintln!("%Warning: carcilator: --stats could not plan the generated code: {e}");
        }
        crate::stats::stage("sched-codegen");
    }
    0
}

/// V3Error: a savable model cannot hold class objects (V3EmitCModel / V3Class).
fn savable_error(opts: &Options, d: &carc_ir::Design) -> Option<&'static str> {
    (opts.flag("savable") && makes_class_object(d)).then_some(
        "%Error-UNSUPPORTED: Unsupported: --savable with dynamic new\n                    ... For error description see https://verilator.org/warn/UNSUPPORTED?v=latest\n%Error: Exiting due to 1 error(s)",
    )
}

/// `--build --no-verilate`: build the workspace a previous run generated, without parsing or
/// elaborating anything (Verilator re-runs `make` on the files it wrote before). The executable
/// is installed as `<Mdir>/<exe name>` again.
pub fn rebuild(opts: &Options) -> i32 {
    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let mdir = Path::new(&opts.mdir);
    let ws = mdir.join(format!(".{prefix}_rsn"));
    let toml = match std::fs::read_to_string(ws.join("c/n_top/Cargo.toml")) {
        Ok(t) => t,
        Err(_) => {
            return fail(&format!(
                "%Error: --no-verilate --build: nothing to build, {} was not generated by an earlier run",
                ws.display()
            ));
        }
    };
    let mut in_bin = false;
    let mut exe = None;
    for line in toml.lines() {
        if line.starts_with("[[bin]]") {
            in_bin = true;
        } else if line.starts_with('[') {
            in_bin = false;
        } else if in_bin && let Some(v) = line.strip_prefix("name = ") {
            exe = Some(v.trim().trim_matches('"').to_owned());
        }
    }
    let Some(exe) = exe else {
        return fail("%Error: --no-verilate --build: the generated crate has no executable");
    };
    let ws = std::fs::canonicalize(&ws).unwrap_or(ws);
    let (target, _slot) = target_dir(&ws);
    let built = match cargo_build(
        opts.build_jobs_given.then_some(opts.build_jobs),
        &ws,
        "n_top",
        &exe,
        &target,
    ) {
        Ok(p) => p,
        Err(e) => {
            return fail(&format!(
                "{e}\n%Error: carcilator: cargo build of the generated crates failed"
            ));
        }
    };
    let name = if opts.exe_name.is_empty() {
        prefix
    } else {
        opts.exe_name.clone()
    };
    let dest = mdir.join(name);
    if let Err(e) = std::fs::copy(&built, &dest) {
        return fail(&format!(
            "%Error: Can't copy {} to {}: {e}",
            built.display(),
            dest.display()
        ));
    }
    0
}

/// Native build wanted: start filling the pool of prebuilt runtimes (`rtpool`) on a thread of its
/// own while the front end, the elaboration and the generator run, so that a cold pool costs
/// nothing but CPU. Called before the front end.
pub fn prefetch_runtime(opts: &Options) {
    if codegen_env().is_none()
        || std::env::var_os("CARC_GEN_ONLY").is_some()
        || check_file().is_some()
        || opts.flag("interp")
        || opts.flag("E")
        || opts.lint_only
        || !opts.lib_create.is_empty()
        || !(opts.binary || native_driver(opts))
    {
        return;
    }
    let root = std::env::var("CARCILATOR_ROOT").map_or_else(
        |_| carc_codegen_native::GenOptions::default().crates_root,
        |r| PathBuf::from(r).join("crates"),
    );
    crate::rtpool::prefetch(&root);
}

/// Run the `--binary` flow for `design`; returns the process exit status.
pub fn main_rust(opts: &Options, design: sv_lang::Design, diag: &mut Diag) -> i32 {
    if !opts.binary && native_driver(opts) {
        let prefix = if opts.prefix.is_empty() {
            crate::default_prefix(opts)
        } else {
            opts.prefix.clone()
        };
        // The driver then runs `make -f Makefile_obj ... <prefix>`, which includes
        // `<prefix>.mk`; the executable is already the finished program.
        let mk = Path::new(&opts.mdir).join(format!("{prefix}.mk"));
        if let Err(e) = std::fs::write(&mk, format!("{prefix}:\n\t@true\n")) {
            return fail(&format!("%Error: Can't write {}: {e}", mk.display()));
        }
        let mut o = opts.clone();
        o.build = true;
        return main_rust_inner(&o, design, diag);
    }
    main_rust_inner(opts, design, diag)
}

/// Does any body of `d` construct a class object (`new`)?
fn makes_class_object(d: &carc_ir::Design) -> bool {
    let has_new = |b: &carc_ir::Body| {
        b.values
            .iter()
            .any(|vd| matches!(vd.op, carc_ir::Op::New { .. }))
    };
    d.defs.iter().any(|def| def.bodies.iter().any(has_new))
        || d.packages.iter().any(|p| p.bodies.iter().any(has_new))
        || d.classes.iter().any(|c| c.bodies.iter().any(has_new))
}

/// Mark the variables the VPI can reach `public` (`--public*`, `/*verilator public*/` comments,
/// `.vlt` entries); `public_rd` unless a read-write option or entry names them.
fn mark_public(
    d: &mut carc_ir::Design,
    spec: &[carc_front::public_spec::Entry],
    all_public: bool,
    all_rw: bool,
) {
    for def in d.defs.iter_mut() {
        let module = def.name.as_str().to_owned();
        for v in def.vars.iter_mut() {
            let is_port = matches!(v.kind, carc_ir::VarKind::Port { .. });
            let hit = |rw_only: bool| {
                spec.iter()
                    .any(|e| (!rw_only || !e.rd) && e.matches(&module, v.name.as_str(), is_port))
            };
            if all_public || hit(false) {
                v.attrs.public = true;
                v.attrs.public_rd = !(all_rw || hit(true));
            }
        }
    }
}

/// Mark the variables named `forceable` (`/*verilator forceable*/`, `.vlt` `forceable`).
fn mark_forceable(d: &mut carc_ir::Design, spec: &[carc_front::public_spec::Entry]) {
    for def in d.defs.iter_mut() {
        let module = def.name.as_str().to_owned();
        for v in def.vars.iter_mut() {
            let is_port = matches!(v.kind, carc_ir::VarKind::Port { .. });
            if spec.iter().any(|e| {
                !matches!(e.select, carc_front::public_spec::Select::All)
                    && e.matches(&module, v.name.as_str(), is_port)
            }) {
                v.attrs.forceable = true;
            }
        }
    }
}

/// The public-marking options of a run: `(all public, all read-write)`.
fn public_flags(opts: &Options) -> (bool, bool) {
    let all_public = ["public", "public-flat", "public-flat-r", "public-flat-rw"]
        .iter()
        .any(|f| opts.flag(f));
    // `--public-flat-r` alone is read-only; the others (and a `public_flat_rw` pragma) allow
    // `vpi_put_value`.
    let all_rw = ["public", "public-flat", "public-flat-rw"]
        .iter()
        .any(|f| opts.flag(f));
    (all_public, all_rw)
}

/// Return the free heap pages to the OS (glibc `malloc_trim`).
pub(crate) fn release_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        if std::env::var_os("CARC_NO_TRIM").is_none() {
            // SAFETY: plain libc call with no pointer arguments
            unsafe {
                malloc_trim(0);
            }
        }
    }
}

/// `CARC_NATIVE_LOG=1`: resident memory at a driver milestone.
fn rss_log(what: &str) {
    if std::env::var_os("CARC_NATIVE_LOG").is_none() {
        return;
    }
    let st = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let rss = st
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0)
        / 1024;
    eprintln!("carc-native: mem {what}: rss {rss} MB");
}

fn main_rust_inner(opts: &Options, design: sv_lang::Design, diag: &mut Diag) -> i32 {
    diag.exit_if_errors();
    rss_log("before elaborate");
    let elaborated = crate::interp_run::elaborate(&design, diag, opts);
    rss_log("elaborated");
    // The slang compilation (parse trees and AST, 2 GB of BlackParrot 2x2's 5 GB peak) is not read
    // again: free it before the schedule and the code generator take their memory.
    // `CARC_KEEP_FRONT=1` keeps it (A/B switch).
    if std::env::var_os("CARC_KEEP_FRONT").is_none() {
        drop(design);
    }
    rss_log("slang freed");
    // freed pages the allocator keeps still count against the process (and the cgroup): hand them back
    // (`CARC_NO_TRIM=1` = A/B switch)
    release_free_memory();
    rss_log("trimmed");
    let Some(mut d) = elaborated else {
        return 1;
    };
    diag.exit_if_errors();
    if let Some(e) = savable_error(opts, &d) {
        return fail(e);
    }
    crate::stats::stage("elab");
    count_design(&d, "Design, ops before opt");
    // `--l2-name <name>`: the scope of the top module prints as `<name>` instead of the module's
    // own name (`V3LinkLevel`: the wrapper cell takes the name).
    if !opts.l2_name.is_empty() {
        for i in 0..d.tops.len() {
            let t = d.tops[i];
            d.insts[t].name = carc_ir::Symbol::new(&opts.l2_name);
        }
    }
    // Public variables are observable too, and must be marked before the passes that drop the
    // writes nothing reads (a `public_flat_rd` array a test only reads through the VPI).
    if opts.flag("vpi") || !opts.cpp_files.is_empty() {
        let (all_public, all_rw) = public_flags(opts);
        let spec = if all_public {
            Vec::new()
        } else {
            carc_front::public_spec::collect(opts)
        };
        if all_public || !spec.is_empty() {
            mark_public(&mut d, &spec, all_public, all_rw);
        }
    }
    // Forceable variables are driven from outside: their stores must stay too.
    let forceable = carc_front::public_spec::collect_forceable(opts);
    if !forceable.is_empty() {
        mark_forceable(&mut d, &forceable);
    }
    // Traced variables are observable: dead-store elimination keeps them.
    let lrm_dump = carc_ir::design_dumps_lrm(&d);
    let traced = opts.trace
        || opts.trace_enabled_vcd
        || opts.trace_enabled_fst
        || opts.trace_enabled_saif
        || lrm_dump;
    let opt_stats = carc_opt::optimize(
        &mut d,
        &carc_opt::Options {
            trace: traced,
            ..carc_opt::Options::default()
        },
    );
    count_opt(&opt_stats);
    count_design(&d, "Design, ops after opt");
    crate::stats::stage("opt");
    // The native generator runs the bit loops (`y[a+i] = f(x[b+i])`) as word operations.
    if codegen_env().is_some() {
        let n = carc_codegen_native::fold_bit_loops(&mut d, &bitfold_config(opts));
        crate::stats::count("Codegen, bit loops folded to words", n as u64);
        // stores to array elements nothing reads are dropped only when nothing outside the model can look at them
        let n = carc_codegen_native::unroll_const_loops(
            &mut d,
            &carc_codegen_native::TraceUnrollConfig {
                observable: traced || opts.flag("vpi") || !opts.cpp_files.is_empty(),
                ..Default::default()
            },
        );
        crate::stats::count("Codegen, constant-control loops fully unrolled", n as u64);
        let n = carc_codegen_native::fold_parity(&mut d);
        crate::stats::count("Codegen, xor chains folded to masked parity", n as u64);
        // a hierarchy is folded after the native generator flattens it (ports are variables of
        // another instance until then)
        let bl = if d.insts.len() == 1 {
            carc_codegen_native::fold_bit_lanes(&mut d, traced)
        } else {
            Default::default()
        };
        crate::stats::count(
            "Codegen, bit-gather wires folded into their reader",
            bl.wires as u64,
        );
        crate::stats::count(
            "Codegen, bit-lane groups merged into words",
            bl.groups as u64,
        );
        crate::stats::count(
            "Codegen, processes removed by lane folding",
            (bl.wire_procs + bl.lane_procs) as u64,
        );
        let n = carc_codegen_native::fold_nba_latches(&mut d);
        crate::stats::count("Codegen, non-blocking latches made clocked", n as u64);
    }

    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let mdir = Path::new(&opts.mdir);
    let ws = mdir.join(format!(".{prefix}_rs2"));
    // `CARCILATOR_CODEGEN=native` selects the standalone native generator; designs it does not
    // emit yet (`Unsupported`) fall back to the hybrid with a note on stderr.
    // `CARCILATOR_CODEGEN=native-only` reports them as unsupported instead (no hybrid).
    if d.inline_c.iter().any(|c| c.rust) && codegen_env().is_none() && check_file().is_none() {
        return fail(
            "%Error: carcilator: --inline-rust needs the native generator (CARCILATOR_CODEGEN=native); the interpreter does not run Rust text",
        );
    }
    if (codegen_env().is_some() || check_file().is_some())
        && let Some(code) = native_flow(opts, &d, mdir, &ws, &prefix)
    {
        return code;
    }
    let mut gopts = carc_codegen_rust::GenOptions {
        crate_prefix: "g".into(),
        ..Default::default()
    };
    if let Ok(root) = std::env::var("CARCILATOR_ROOT") {
        gopts.crates_root = PathBuf::from(root).join("crates");
    }
    let report = match carc_codegen_rust::generate(&d, &gopts, &ws) {
        Ok(r) => r,
        Err(e) => return fail(&format!("%Error: carcilator: code generation failed: {e}")),
    };
    if !opts.build {
        return 0;
    }
    let ws_abs = std::fs::canonicalize(&ws).unwrap_or(ws);
    let report = carc_codegen_rust::GenReport {
        workspace: ws_abs.clone(),
        ..report
    };
    let (target, _slot) = target_dir(&ws_abs);
    let built = match carc_codegen_rust::build(&report, &target) {
        Ok(p) => p,
        Err(e) => {
            return fail(&format!(
                "{e}\n%Error: carcilator: cargo build of the generated crates failed"
            ));
        }
    };
    let exe_name = if opts.exe_name.is_empty() {
        prefix
    } else {
        opts.exe_name.clone()
    };
    let dest = mdir.join(exe_name);
    if let Err(e) = std::fs::copy(&built, &dest) {
        return fail(&format!(
            "%Error: Can't copy {} to {}: {e}",
            built.display(),
            dest.display()
        ));
    }
    0
}

/// The generated `testbench` for the Rust port `stem` of a hand-written C++ main
/// (`test_regress_rs`): it builds the port's `Env` (plusargs, the `-D` macros `Makefile_obj`
/// compiles the C++ with, the object directory) and runs it on the generated model type. The
/// port creates its own model(s), so the `top` the generated main hands over is unused.
fn port_testbench(opts: &Options, stem: &str, prefix: &str) -> String {
    let mut defines = std::collections::BTreeMap::new();
    defines.insert(prefix.trim_start_matches('V').to_uppercase(), String::new());
    for f in &opts.cflags_passthrough {
        for w in f.split_whitespace() {
            if let Some(m) = w.strip_prefix("-D") {
                let (k, v) = m.split_once('=').unwrap_or((m, ""));
                defines.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    let defs: Vec<_> = defines.into_iter().collect();
    let obj_dir = std::fs::canonicalize(&opts.mdir)
        .map_or_else(|_| opts.mdir.clone(), |p| p.display().to_string());
    format!(
        "fn testbench<M: test_regress_rs::Dut + 'static>(_top: &mut M) -> i32 {{\n    \
         let args: Vec<String> = std::env::args().skip(1).collect();\n    \
         let defines: std::collections::BTreeMap<String, String> = {defs:?}\n        \
         .into_iter().map(|(k, v): (&str, &str)| (k.to_owned(), v.to_owned())).collect();\n    \
         let env = test_regress_rs::Env::new(args, defines, {obj_dir:?});\n    \
         let Some(port) = test_regress_rs::lookup::<M>({stem:?}) else {{\n        \
         eprintln!(\"%Error: no Rust port of {stem}.cpp\");\n        return 1;\n    }};\n    \
         let rc = port(&env);\n    env.flush_all();\n    rc\n}}\n"
    )
}

/// The default `--protect-key` (`V3Options::protectKeyDefaulted`): `VL-KEY-` and the base64 of
/// the SHA-512 of 64 random bytes, drawn once per run.
pub fn default_protect_key() -> String {
    use sha2::{Digest, Sha512};
    let mut seed = [0u8; 64];
    getrandom::fill(&mut seed).expect("random bytes for --protect-key");
    format!("VL-KEY-{}", base64_enc(&Sha512::digest(seed)))
}

/// Standard base64 with `=` padding (`VString::base64Enc`).
fn base64_enc(b: &[u8]) -> String {
    const D: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(D[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `VIdProtectImp::protectIf` (`V3File.cpp:1071-1090`): names to keyed identifiers. The digest is
/// SHA-512 over the key then the name; the identifier is `PS` and the 24-character
/// `VHashSha512::digestSymbol24` text, shortened to the first prefix (6, 9, 12, ... characters)
/// not yet used by another name. Same algorithm and alphabet as Verilator, so equal key and name
/// give Verilator's identifier.
struct Protector {
    key: String,
    map: std::collections::BTreeMap<String, String>,
    taken: std::collections::HashSet<String>,
}

impl Protector {
    fn new(key: &str) -> Self {
        let mut p = Protector {
            key: key.to_string(),
            map: Default::default(),
            taken: Default::default(),
        };
        // `VIdProtectImp()`: names that are never protected.
        for n in ["this", "TOP", "vlInst", "vlSelf", "vlSymsp"] {
            p.map.insert(n.to_string(), n.to_string());
            p.taken.insert(n.to_string());
        }
        p
    }

    fn symbol24(&self, old: &str) -> String {
        use sha2::{Digest, Sha512};
        const DIGITS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789AB";
        let mut h = Sha512::new();
        h.update(self.key.as_bytes());
        h.update(old.as_bytes());
        let bin = h.finalize();
        let mut r = String::new();
        let mut pos = 0;
        while pos < 512 / 8 - 2 {
            let (a, b, c) = (bin[pos], bin[pos + 1], bin[pos + 2]);
            r.push(DIGITS[usize::from(a >> 2)] as char);
            r.push(DIGITS[usize::from(((a & 3) << 4) | ((b & 0xf0) >> 4))] as char);
            r.push(DIGITS[usize::from(((b & 0xf) << 2) | ((c & 0xc0) >> 6))] as char);
            r.push(DIGITS[usize::from(c & 0x3f)] as char);
            pos += 3;
            if r.len() >= 24 {
                break;
            }
        }
        r
    }

    fn protect(&mut self, old: &str) -> String {
        if old.is_empty() {
            return String::new();
        }
        if let Some(h) = self.map.get(old) {
            return h.clone();
        }
        let mut out = format!("PS{}", self.symbol24(old));
        let mut len = 6;
        while len + 3 < out.len() {
            let t = &out[..len];
            if self.taken.insert(t.to_string()) {
                out = t.to_string();
                break;
            }
            len += 3;
        }
        self.map.insert(old.to_string(), out.clone());
        out
    }
}

/// `--protect-ids`: a copy of `d` whose instance names and non-top-port variable names are
/// replaced by [`Protector`] identifiers, and the `<verilator_id_map>` text mapping each
/// identifier to its name (`VIdProtectImp::writeMapFile`). An empty `key` takes a fresh random
/// one. Departure: Verilator protects every identifier it emits; only the names VPI reaches
/// (instances and variables) are protected here.
pub(crate) fn protect_ids(d: &carc_ir::Design, key: &str) -> (carc_ir::Design, String) {
    let key = if key.is_empty() {
        default_protect_key()
    } else {
        key.to_string()
    };
    let mut pr = Protector::new(&key);
    let mut pd = d.clone();
    let top_defs: Vec<_> = pd.tops.iter().map(|&t| pd.insts[t].def).collect();
    for inst in pd.insts.iter_mut() {
        let n = pr.protect(inst.name.as_str());
        inst.name = carc_ir::Symbol::new(&n);
    }
    for (di, def) in pd.defs.iter_mut().enumerate() {
        let is_top = top_defs.iter().any(|t| carc_ir::Idx::index(*t) == di);
        for v in def.vars.iter_mut() {
            if is_top && matches!(v.kind, carc_ir::VarKind::Port { .. }) {
                continue;
            }
            let n = pr.protect(v.name.as_str());
            v.name = carc_ir::Symbol::new(&n);
        }
    }
    let mut xml = String::from(
        "<?xml version=\"1.0\" ?>\n<!-- DESCRIPTION: Verilator output: XML representation of netlist -->\n<verilator_id_map>\n",
    );
    for (old, new) in &pr.map {
        xml.push_str(&format!("<map from=\"{new}\" to=\"{old}\"/>\n"));
    }
    xml.push_str("</verilator_id_map>\n");
    (pd, xml)
}

/// The native flow. `None` means "unsupported, use the hybrid"; `Some(status)` is final.
fn native_flow(
    opts: &Options,
    d: &carc_ir::Design,
    mdir: &Path,
    ws: &Path,
    prefix: &str,
) -> Option<i32> {
    let nws = mdir.join(format!(".{prefix}_rsn"));
    // `--protect-ids` with `--vpi`: scope and variable names that VPI reaches are hashed, and the
    // hash-to-name map goes beside the executable (`<exe>__idmap.xml`).
    let protected;
    let d = if opts.flag("protect-ids") && opts.flag("vpi") {
        let (pd, xml) = protect_ids(d, opts.string("protect-key"));
        if let Err(e) = std::fs::write(mdir.join(format!("{prefix}__idmap.xml")), xml) {
            return Some(fail(&format!("%Error: Can't write idmap: {e}")));
        }
        protected = pd;
        &protected
    } else {
        d
    };
    let mut gopts = carc_codegen_native::GenOptions {
        crate_prefix: "n".into(),
        x_initial_edge: opts.flag("x-initial-edge"),
        change_init: opts.flag("legacy-change-init"),
        legacy_random_stream: opts.flag("legacy-random-stream"),
        ..Default::default()
    };
    if let Ok(root) = std::env::var("CARCILATOR_ROOT") {
        gopts.crates_root = PathBuf::from(root).join("crates");
    }
    let mut renamed: Option<carc_ir::Design> = None;
    // The model name a C++ `main` gave, plus a dot (the top instance is `top.t`).
    let mut scope_prefix = String::new();
    // The driver's generated `--exe` main toggles `clk` and steps time; the C++ is never built,
    // so the equivalent main (`carcilator_rt::driver_main`) runs on the generated model.
    let parts = match crate::dpi_lib::classify(opts) {
        Ok(p) => p,
        Err(why) => return Some(fail(&format!("%Error: carcilator: {why}"))),
    };
    let bare_main = parts.driver.is_none() && parts.cpp_main.is_none() && parts.tb.is_none();
    match parts.driver {
        Some((_, dm)) => {
            // `%m` names the instance under the model's name (`top.t`), as the interpreter does.
            let mut named = d.clone();
            // A design with no top (only packages and classes) has no instance to rename.
            if let Some(&top) = named.tops.first() {
                let n = format!("{}.{}", dm.top_name, named.insts[top].name.as_str());
                named.insts[top].name = carc_ir::Symbol::new(&n);
            }
            renamed = Some(named);
            gopts.testbench = Some(format!(
                "fn driver_main_text() -> carcilator_rt::driver_main::DriverMain {{\n    \
                 carcilator_rt::driver_main::DriverMain::parse({:?}).expect(\"driver main\")\n}}\n\
                 fn testbench_pre(ctx: &ContextRef) {{\n    \
                 let args: Vec<String> = std::env::args().skip(1).collect();\n    \
                 carcilator_rt::driver_main::apply_context(ctx, &driver_main_text(), &args);\n}}\n\
                 fn testbench<M: VerilatedModel + PortAccess>(top: &mut M) -> i32 {{\n    \
                 let dm = driver_main_text();\n    \
                 carcilator_rt::driver_main::run_driver_main(top, &dm)\n}}\n",
                dm.render()
            ));
        }
        None if parts.cpp_main.is_some() => {
            // The name the C++ `main` gives the model is the top of the hierarchical names
            // (`%m`, the waveform's top scope), as `driver_main` does with its own.
            let text = parts
                .cpp_main
                .as_deref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            if !opts.flag("vpi")
                && let name =
                    crate::dpi_lib::cxx_top_name(&text, prefix).unwrap_or_else(|| "TOP".to_owned())
                && !name.is_empty()
            {
                let mut named = d.clone();
                if let Some(&top) = named.tops.first() {
                    let n = format!("{name}.{}", named.insts[top].name.as_str());
                    named.insts[top].name = carc_ir::Symbol::new(&n);
                }
                renamed = Some(named);
                scope_prefix = format!("{name}.");
            }
            // The test's own C++ `main` drives the model through the shim (`carcilator_vpi::shim`);
            gopts.testbench = Some(
                "unsafe extern \"C\" {\n    fn carc_cxx_main(argc: i32, argv: *const *const std::ffi::c_char) -> i32;\n}\n\
                 fn testbench_pre(ctx: &ContextRef) {\n    \
                 let args: Vec<String> = std::env::args().skip(1).collect();\n    \
                 ctx.command_args(&args);\n}\n\
                 fn testbench<M: VerilatedModel + PortAccess + 'static>(top: &mut M) -> i32 {\n    \
                 carcilator_vpi::shim::run(top, carc_cxx_main)\n}\n"
                    .to_owned(),
            );
        }
        None => {
            // `--main-top-name <name>`: the generated main names the model, so `%m` is
            // `<name>.<top>` (`-` or empty: the top module's own name, the default).
            let main_name = opts.string("main-top-name");
            if opts.main && !main_name.is_empty() && main_name != "-" {
                let mut named = d.clone();
                if let Some(&top) = named.tops.first() {
                    let n = format!("{main_name}.{}", named.insts[top].name.as_str());
                    named.insts[top].name = carc_ir::Symbol::new(&n);
                }
                renamed = Some(named);
                scope_prefix = format!("{main_name}.");
            }
            if let Some(stem) = &parts.tb {
                gopts.testbench = Some(port_testbench(opts, stem, prefix));
                gopts.extra_deps.push(format!(
                    "test-regress-rs = {{ path = {:?} }}",
                    gopts
                        .crates_root
                        .join("../test_regress_rs")
                        .display()
                        .to_string()
                ));
            }
        }
    }
    // `--vpi` and `--public*` (`docs/vpi.md`): scopes register with `--vpi` alone; variables are
    // reachable only when marked public.
    // A C++ main that writes `rootp->x__VforceEn` reaches the force controls through the table.
    let forceable_main = parts.cpp_main.is_some()
        && d.defs
            .iter()
            .any(|df| df.vars.iter().any(|v| v.attrs.forceable));
    gopts.vpi = opts.flag("vpi") || forceable_main;
    gopts.vpi_nonfatal = parts.vpi_main;
    gopts.vpi_lrm = opts.flag("lrm-vpi");
    // A Rust port of a test main (`test_regress_rs`) names the model "" like the C++ it replaces.
    gopts.vpi_flat_scope = parts.cpp_main.is_some() || parts.tb.is_some();
    gopts.cxx_main = parts.cpp_main.is_some();
    let lrm_dump = carc_ir::design_dumps_lrm(d);
    if opts.trace
        || opts.trace_enabled_vcd
        || opts.trace_enabled_fst
        || opts.trace_enabled_saif
        || lrm_dump
    {
        gopts.trace = Some(carc_codegen_native::TraceOpts {
            lrm: lrm_dump,
            depth: opts.int("trace-depth").max(0) as u32,
            params: opts.flag("trace-params"),
            max_width: opts.int("trace-max-width").max(0) as u32,
            max_array: opts.int("trace-max-array").max(0) as u32,
            underscore: opts.flag("trace-underscore"),
            structs: opts.flag("trace-structs"),
            no_top: opts.flag("no-trace-top"),
            // A `--binary` main names the model `--main-top-name` (default empty: the waveform
            // has no wrapper scope); a test's own main names it itself.
            model_name: bare_main.then(|| match opts.string("main-top-name") {
                "-" => String::new(),
                n => n.to_owned(),
            }),
            // `--trace-fst` / `--trace-saif` over `--trace`/`--trace-vcd` (V3Options `traceFormat`).
            format: if opts.trace_enabled_fst {
                carc_codegen_native::TraceFormat::Fst
            } else if opts.trace_enabled_saif {
                carc_codegen_native::TraceFormat::Saif
            } else {
                carc_codegen_native::TraceFormat::Vcd
            },
        });
    }
    // `/*verilator tracing_off*/`: variables declared in an off region stay out of the waveform
    // (`carc_front::trace_spec`).
    if gopts.trace.is_some() {
        let off = carc_front::trace_spec::collect(opts);
        if !off.is_empty() {
            let mut m = renamed.take().unwrap_or_else(|| d.clone());
            for def in m.defs.iter_mut() {
                let module = def.name.as_str().to_owned();
                for v in def.vars.iter_mut() {
                    if off
                        .iter()
                        .any(|e| e.module == module && e.vars.iter().any(|n| n == v.name.as_str()))
                    {
                        v.attrs.no_trace = true;
                    }
                }
            }
            renamed = Some(m);
        }
    }
    let (all_public, all_rw) = public_flags(opts);
    // Source meta-comments and `.vlt` `public*` entries (`carc_front::public_spec`).
    // A Rust `$c` reads and writes public variables through the same table (`--inline-rust`).
    let inline_handle = d.inline_c.iter().any(|c| c.rust && !c.pure_fn);
    let spec = if (gopts.vpi || parts.cpp_main.is_some() || inline_handle) && !all_public {
        carc_front::public_spec::collect(opts)
    } else {
        Vec::new()
    };
    // A C++ `main` reaches public variables through `rootp->` (`dpi_lib::root_header`): the VPI
    // table serves them, so the model registers one without `--vpi`.
    if parts.cpp_main.is_some() && (all_public || !spec.is_empty()) {
        gopts.vpi = true;
    }
    if (gopts.vpi || inline_handle) && (all_public || !spec.is_empty()) {
        let mut m = renamed.take().unwrap_or_else(|| d.clone());
        mark_public(&mut m, &spec, all_public, all_rw);
        renamed = Some(m);
    }
    // A C++ `main` and `$c` text are compiled against the shim headers (`Verilated::`,
    // `VL_PRINTF`, `V<top>`), whose entry points live in carcilator-vpi; `--vpi` links it anyway.
    // `--inline-rust`: the `$c` text is Rust, compiled into the model with the DPI module
    // (`carc_codegen_native::inline_rust`); only C++ `$c` needs the shim and a host compiler.
    // `--rust-dep <name>=<path>`: crates the DPI module uses (carc-models: protocol models linked into the model crate)
    for (name, path) in &opts.rust_deps {
        gopts
            .extra_deps
            .push(format!("{name} = {{ path = {path:?} }}"));
    }
    let inline_mod = match carc_codegen_native::inline_rust::module(d) {
        Ok(m) => m,
        Err(e) => return Some(fail(&format!("%Error-UNSUPPORTED: carcilator: {e}"))),
    };
    let mut inline_map: Option<(Vec<carc_codegen_native::inline_rust::InlineSpan>, u32)> = None;
    let cxx_inline = d.inline_c.iter().any(|c| !c.rust);
    if !gopts.vpi && (parts.cpp_main.is_some() || cxx_inline) {
        gopts.extra_deps.push(format!(
            "carcilator-vpi = {{ path = {:?} }}",
            gopts
                .crates_root
                .join("carcilator-vpi")
                .display()
                .to_string()
        ));
        if parts.cpp_main.is_none() {
            gopts.main_tail.push_str(
                "\n#[used]\nstatic CARC_KEEP_SHIM: fn() -> usize = carcilator_vpi::force_link;\n",
            );
        }
    }
    // DPI: a Rust module (`docs/dpi.md`) is compiled into the model; otherwise the user's C/C++
    // is archived and linked, with the header files written to -Mdir as for the interpreter.
    // A `--vpi` PLI source file is linked into the model too (its `vlog_startup_routines`).
    if !d.imports.is_empty()
        || !d.exports.is_empty()
        || opts.flag("vpi")
        || parts.cpp_main.is_some()
        || !d.inline_c.is_empty()
    {
        let user_rs = crate::dpi_lib::rust_module(opts);
        if user_rs.is_some() || inline_mod.is_some() {
            let mut src = user_rs.unwrap_or_default();
            if let Some((text, spans)) = inline_mod {
                if !src.is_empty() && !src.ends_with('\n') {
                    src.push('\n');
                }
                let offset = src.lines().count() as u32;
                src.push_str(&text);
                inline_map = Some((spans, offset));
            }
            gopts.dpi_rust = Some(src);
        } else {
            let libs = match crate::dpi_lib::classify(opts) {
                Ok(p) => p.libs,
                Err(why) => return Some(fail(&format!("%Error: carcilator: {why}"))),
            };
            match crate::dpi_lib::prepare_native(
                opts,
                renamed.as_ref().unwrap_or(d),
                prefix,
                &libs,
                &scope_prefix,
            ) {
                Ok(Some(nl)) => {
                    gopts.dpi_archive = nl.archive;
                    gopts.dpi_link = nl.link;
                    gopts.dpi_cxx = nl.cxx;
                }
                Ok(None) => {}
                Err(e) => return Some(fail(&format!("{e}\n%Error: Exiting due to 1 error(s)"))),
            }
        }
    }
    // Developer knob (build-time experiments): Definitions per generated group crate.
    if let Some(n) = std::env::var("CARCILATOR_DEFS_PER_GROUP")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        gopts.defs_per_group = n;
    }
    // Developer knob: `CARCILATOR_INLINE_HIER=0` sends hierarchies straight to the event-kernel
    // emitter (to tell a flattening bug from a kernel one).
    if std::env::var("CARCILATOR_INLINE_HIER").is_ok_and(|v| v == "0") {
        gopts.inline_hier = false;
    }
    // Developer knob: ops per generated function before it is split (`GenOptions::max_ops_per_fn`).
    if let Some(n) = std::env::var("CARCILATOR_MAX_OPS_PER_FN")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        gopts.max_ops_per_fn = n;
    }
    if let Some(file) = check_file() {
        let v = match carc_codegen_native::check(renamed.as_ref().unwrap_or(d), &gopts) {
            Ok(()) => "OK".to_string(),
            Err(carc_codegen_native::GenError::Unsupported(why)) => format!("UNSUPPORTED: {why}"),
            Err(e) => format!("ERROR: {e}"),
        };
        record_verdict(&file, &opts.mdir, &v);
        return Some(0);
    }
    // the build will self-profile: an unset `CARC_TIERS` is the tiered flow (`auto`)
    crate::selfpgo::set_two_state(!opts.flag("four-state"));
    carc_codegen_native::set_tiers_default_auto(
        opts.build
            && std::env::var_os("CARC_GEN_ONLY").is_none()
            && !crate::selfpgo::switched_off(opts),
    );
    let report = match carc_codegen_native::generate(renamed.as_ref().unwrap_or(d), &gopts, &nws) {
        Ok(r) => r,
        Err(carc_codegen_native::GenError::Unsupported(why)) => {
            if codegen_env() == Some(true) || d.inline_c.iter().any(|c| c.rust) {
                return Some(fail(&format!(
                    "%Error-UNSUPPORTED: carcilator: unsupported by the native generator: {why}"
                )));
            }
            eprintln!("%Warning: carcilator: native codegen unsupported ({why}); using the hybrid");
            let _ = ws;
            return None;
        }
        Err(e) => {
            return Some(fail(&format!(
                "%Error: carcilator: code generation failed: {e}"
            )));
        }
    };
    crate::stats::count("Codegen, functions", report.functions as u64);
    crate::stats::count("Codegen, static units", report.static_units as u64);
    crate::stats::count("Codegen, static ops", report.static_ops as u64);
    crate::stats::count("Codegen, max function ops", report.max_fn_ops as u64);
    crate::stats::count("Codegen, crates", report.groups.len() as u64 + 1);
    crate::stats::stage("sched-codegen");
    // `CARC_GEN_ONLY=1`: stop after the code generator (the plan and its `CARC_NATIVE_LOG` census
    // without waiting for rustc)
    if !opts.build || std::env::var_os("CARC_GEN_ONLY").is_some() {
        return Some(0);
    }
    let ws_abs = std::fs::canonicalize(&nws).unwrap_or_else(|_| nws.clone());
    let report = carc_codegen_native::GenReport {
        workspace: ws_abs.clone(),
        ..report
    };
    carc_codegen_native::note_design_bytes(crate::selfpgo::source_bytes(&ws_abs));
    let (target, _slot) = target_dir(&ws_abs);
    // The generator's plan and emitted text are freed by now, but the allocator keeps the pages and
    // they count against the cgroup while rustc runs (Vortex huge: 20 GB idle beside a 21 GB rustc,
    // killed at 40 GB). `CARC_NO_TRIM=1` = off.
    rss_log("generated");
    release_free_memory();
    rss_log("before cargo");
    let jobs = opts.build_jobs_given.then_some(opts.build_jobs);
    // build-time self-profile (`selfpgo`): instrumented build, short training run, profile-guided build; any failure falls
    // back to the normal build below
    let profiled =
        match crate::selfpgo::plan(opts, renamed.as_ref().unwrap_or(d), &report.workspace) {
            Ok(plan) => crate::selfpgo::run(
                &plan,
                &target,
                &|t, step| {
                    cargo_build_pgo(
                        jobs,
                        &report.workspace,
                        &report.binary,
                        &report.exe,
                        t,
                        step,
                    )
                },
                &|| {
                    carc_codegen_native::generate(renamed.as_ref().unwrap_or(d), &gopts, &nws)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
                true,
            ),
            Err(Some(why)) => {
                eprintln!(
                    "%Info: carcilator: self-profile skipped ({why}); using the normal build"
                );
                None
            }
            Err(None) => None,
        };
    let built = match profiled.map_or_else(
        || {
            cargo_build(
                jobs,
                &report.workspace,
                &report.binary,
                &report.exe,
                &target,
            )
        },
        Ok,
    ) {
        Ok(p) => p,
        Err(e) => {
            let msg = match &inline_map {
                Some((spans, off)) => {
                    carc_codegen_native::inline_rust::map_diagnostics(&e.to_string(), spans, *off)
                }
                None => e.to_string(),
            };
            return Some(fail(&format!(
                "{msg}\n%Error: carcilator: cargo build of the generated crates failed"
            )));
        }
    };
    crate::stats::stage("cargo-build");
    let exe_name = if opts.exe_name.is_empty() {
        prefix.to_string()
    } else {
        opts.exe_name.clone()
    };
    let dest = mdir.join(exe_name);
    if let Err(e) = std::fs::copy(&built, &dest) {
        return Some(fail(&format!(
            "%Error: Can't copy {} to {}: {e}",
            built.display(),
            dest.display()
        )));
    }
    Some(0)
}

#[cfg(test)]
mod protect_tests {
    use super::*;

    #[test]
    fn same_key_same_id_other_key_other_id() {
        let a = Protector::new("K1").protect("alias1");
        assert_eq!(a, Protector::new("K1").protect("alias1"));
        assert_ne!(a, Protector::new("K2").protect("alias1"));
        assert!(a.starts_with("PS") && a.len() >= 6, "{a}");
        // Unrelated names do not collide.
        let mut p = Protector::new("K1");
        assert_ne!(p.protect("x"), p.protect("y"));
    }

    #[test]
    fn default_key_differs_between_calls() {
        let (a, b) = (default_protect_key(), default_protect_key());
        assert!(a.starts_with("VL-KEY-") && a.len() > 80, "{a}");
        assert_ne!(a, b);
    }

    #[test]
    fn digest_symbol_matches_verilator_selftest() {
        // V3String.cpp selfTest: SHA-512("") and ("a") with an empty key.
        assert_eq!(Protector::new("").symbol24(""), "z4PhNX7vuL3xVChQ1m2AB9Yg");
        assert_eq!(Protector::new("").symbol24("a"), "H0D8ktokFpR1CXnubPWC8tXX");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("carc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The wrapper appends the step flags to a compilation of a crate that takes the profile, leaves a skipped crate and a
    /// non-compilation call (`-vV`) alone, and logs only the first kind.
    #[test]
    fn the_step_wrapper_adds_the_flags_to_the_crates_that_take_the_profile() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch("stepwrap");
        let fake = d.join("rustc");
        std::fs::write(&fake, "#!/bin/sh\necho \"$@\"\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        wait_until_executable(&fake);
        let w = install_step_wrapper(&d).unwrap();
        let run = |args: &[&str]| {
            let o = std::process::Command::new(&w)
                .arg(&fake)
                .args(args)
                .env("CARC_STEP_FLAGS", "-C profile-use=/p --cfg x")
                .env("CARC_STEP_SKIP", "n_c1 n_c2")
                .env("CARC_STEP_LOG", d.join("log"))
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_owned()
        };
        assert_eq!(
            run(&["--crate-name", "n_top", "-C", "metadata=1"]),
            "--crate-name n_top -C metadata=1 -C profile-use=/p --cfg x"
        );
        assert_eq!(
            run(&["--crate-name", "n_c1", "-C", "metadata=2"]),
            "--crate-name n_c1 -C metadata=2"
        );
        assert_eq!(run(&["-vV"]), "-vV");
        // cargo's probe of the target (`--crate-name ___`) is not a compilation
        assert_eq!(
            run(&["-", "--crate-name", "___", "--print=file-names"]),
            "- --crate-name ___ --print=file-names"
        );
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(log.starts_with("n_top "), "{log}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Only the hot packages lose their fingerprint, and only when the step flags changed.
    #[test]
    fn a_changed_step_drops_the_fingerprints_of_the_hot_packages_only() {
        let d = scratch("stepinval");
        let (ws, target) = (d.join("ws"), d.join("t"));
        for c in ["n_c0", "n_c1", "n_top"] {
            std::fs::create_dir_all(ws.join("c").join(c)).unwrap();
        }
        let fp = target.join("release/.fingerprint");
        let names = [
            "n_top-0123456789abcdef",
            "n_c0-0123456789abcdef",
            "n_c1-0123456789abcdef",
            "carcilator-rt-0123456789abcdef",
        ];
        let make = || {
            for n in names {
                std::fs::create_dir_all(fp.join(n)).unwrap();
            }
        };
        let left = || -> Vec<bool> { names.iter().map(|n| fp.join(n).exists()).collect() };
        let plain = ["n_c1".to_owned(), "n_c0".to_owned()];
        make();
        invalidate_hot(&target, &ws, &plain, "-C profile-generate=/r");
        assert_eq!(
            left(),
            [false, true, true, true],
            "first step: only n_top is hot"
        );
        make();
        invalidate_hot(&target, &ws, &plain, "-C profile-generate=/r");
        assert_eq!(left(), [true; 4], "same step again: nothing is dropped");
        invalidate_hot(&target, &ws, &plain, "-C profile-use=/m");
        assert_eq!(left(), [false, true, true, true], "the step changed");
        make();
        invalidate_hot(&target, &ws, &[], "");
        assert_eq!(
            left(),
            [false, false, false, true],
            "the normal build after a step"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// `cargo build` of a generated crate runs with a large `RUST_MIN_STACK`: rustc recurses on
    /// nested expressions and a generated unit nests deeper than its 8 MB default allows (XiangShan:
    /// "rustc unexpectedly overflowed its stack"). A stand-in `cargo` records the variable.
    #[test]
    fn cargo_build_raises_the_rustc_stack() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("carc-cargo-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let log = tmp.join("seen");
        let fake = tmp.join("cargo");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"$RUST_MIN_STACK\" > {}\nexit 1\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        wait_until_executable(&fake);
        let path = format!(
            "{}:{}",
            tmp.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        // SAFETY: this is the only test in the crate that touches PATH.
        unsafe { std::env::set_var("PATH", path) };
        let _ = cargo_build(None, &tmp, "n_top", "n_top", &tmp);
        let seen = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&tmp);
        let n: u64 = seen.trim().parse().unwrap_or(0);
        assert!(n >= 256 << 20, "RUST_MIN_STACK seen by cargo: {seen:?}");
    }
}
