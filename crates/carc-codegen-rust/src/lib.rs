// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR to Rust: writes a cargo workspace that builds a simulator binary for one design.
//!
//! # Output layout
//!
//! ```text
//! out_dir/Cargo.toml          workspace root (members = ["c/*"]), release profile, copied Cargo.lock
//! out_dir/c/<p>_g<k>/         one library crate per *group* of Definitions/packages/classes
//! out_dir/c/<p>_top/          the binary: embedded design blob + `main`
//! ```
//!
//! Several designs can share one `out_dir` (different `crate_prefix`), so a test can build many
//! designs in one cargo invocation and one target directory.
//!
//! # What is compiled
//!
//! The generated code replaces the *execution of op sequences*; the dynamic event schedule
//! (regions, threads, waiters, NBA/timed queues) is `carc-interp`'s scheduler, reused through the
//! `carc_interp::native` hook (see its module docs). That makes "semantically equal to the
//! interpreter" true by construction for everything the generated code delegates, and keeps the
//! schedule in one place for `carc-sched`'s static schedule to replace later.
//!
//! * Each Definition (or package/class) body is cut into *segments* (see `carc_interp::native`):
//!   a function per run of ops ending at a call or at `max_ops_per_fn`.
//! * One function body per Definition, shared by all its instances: instance state is the frame
//!   the scheduler passes in, never a flat per-design struct.
//! * Groups are chosen by a hash of the Definition *name*, so editing a Definition's body dirties
//!   only its group crate plus the top crate (which embeds the design blob). Adding or removing a
//!   Definition changes the group count only when it crosses a multiple of `defs_per_group`.
//! * Two- versus four-state is read from each value's CIR type; there is no global switch.
//!
//! Verilator code read for the structure: `V3EmitCModel.cpp` (model class, `eval`/`eval_step`),
//! `V3EmitCMain.cpp` (the `--binary` main), `V3EmitCFunc.cpp` (function bodies split by
//! `--output-split-cfuncs`). Departure: Verilator emits one flat C++ class per module instance
//! graph; here instance state lives in scheduler frames and cells.

mod emit;
mod native;

use carc_ir::Design;
use std::path::{Path, PathBuf};

/// Generation options.
#[derive(Clone, Debug)]
pub struct GenOptions {
    /// Prefix of every generated crate name (must be unique per design in a shared `out_dir`).
    pub crate_prefix: String,
    /// Definitions (packages, classes) per group crate; spike S1 measured 10-30 as the sweet spot.
    pub defs_per_group: usize,
    /// Ops per generated function before it is split (target 1000-5000, hard cap 20000).
    pub max_ops_per_fn: usize,
    /// Directory holding the `carc-*` workspace crates the generated crates depend on.
    pub crates_root: PathBuf,
}

impl Default for GenOptions {
    fn default() -> Self {
        Self {
            crate_prefix: "gen".into(),
            defs_per_group: 20,
            max_ops_per_fn: 3000,
            crates_root: Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        }
    }
}

/// What `generate` produced.
#[derive(Clone, Debug, Default)]
pub struct GenReport {
    /// The cargo workspace root (`out_dir`).
    pub workspace: PathBuf,
    /// Package (and binary) name of the top crate.
    pub binary: String,
    /// File name of the executable: unique per workspace, so builds sharing a cargo target
    /// directory do not overwrite each other's `target/release/<bin>`.
    pub exe: String,
    /// Group crate package names.
    pub groups: Vec<String>,
    /// Number of generated functions.
    pub functions: usize,
    /// Ops emitted as native Rust.
    pub native_ops: usize,
    /// Ops delegated to the interpreter's implementation.
    pub delegated_ops: usize,
    /// Files whose content changed on disk (the rest were left untouched, keeping cargo caches).
    pub files_written: usize,
}

/// Generate a cargo workspace for `design` under `out_dir`.
///
/// # Errors
/// I/O errors, or a design that cannot be serialised.
pub fn generate(design: &Design, opts: &GenOptions, out_dir: &Path) -> std::io::Result<GenReport> {
    emit::generate(design, opts, out_dir)
}

/// Cargo profile used by [`build`].
pub const PROFILE: &str = "release";

/// `cargo build --offline` the generated binary into `target_dir`; returns the executable path.
///
/// # Errors
/// If cargo fails (its stderr is the error message).
pub fn build(report: &GenReport, target_dir: &Path) -> std::io::Result<PathBuf> {
    let out = std::process::Command::new("cargo")
        .args(["build", "--offline", "--release", "-p", &report.binary])
        .arg("--manifest-path")
        .arg(report.workspace.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target_dir)
        .output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(format!(
            "cargo build of generated crate {} failed:\n{}",
            report.binary,
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(target_dir.join(PROFILE).join(&report.exe))
}
