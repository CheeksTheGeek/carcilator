// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR to a standalone Rust model (design-v2 section 3.3): per-Definition state structs with
//! native fields, one function per process, and a generated `V<top>` implementing
//! `carcilator_rt::VerilatedModel`. Unlike `carc-codegen-rust` (the interim hybrid) the output
//! has no `carc-interp` dependency and embeds no IR.
//!
//! Every construct the generator cannot yet emit makes [`generate`] return
//! [`GenError::Unsupported`] with the reason, so callers can fall back to the hybrid instead of
//! silently producing something different.

use carc_ir::Design;
use std::path::{Path, PathBuf};

/// Generation options.
#[derive(Clone, Debug)]
pub struct GenOptions {
    /// Prefix of every generated crate name (unique per design in a shared `out_dir`).
    pub crate_prefix: String,
    /// Definitions per group crate.
    pub defs_per_group: usize,
    /// Ops per generated function before it is split.
    pub max_ops_per_fn: usize,
    /// Directory holding the `carc-*`/`carcilator-*` workspace crates.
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
    /// The cargo workspace root.
    pub workspace: PathBuf,
    /// Package (and binary) name of the top crate.
    pub binary: String,
    /// Group crate package names.
    pub groups: Vec<String>,
    /// Number of generated functions.
    pub functions: usize,
    /// Files whose content changed on disk.
    pub files_written: usize,
}

/// Why generation failed.
#[derive(Debug)]
pub enum GenError {
    /// The design uses a construct the native generator does not emit yet.
    Unsupported(String),
    /// Writing the workspace failed.
    Io(std::io::Error),
}

impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GenError::Unsupported(s) => write!(f, "unsupported by the native generator: {s}"),
            GenError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GenError {}

impl From<std::io::Error> for GenError {
    fn from(e: std::io::Error) -> Self {
        GenError::Io(e)
    }
}

/// Generate a cargo workspace for `design` under `out_dir`.
///
/// # Errors
/// [`GenError::Unsupported`] when the design needs a construct not emitted natively yet.
pub fn generate(
    _design: &Design,
    _opts: &GenOptions,
    _out_dir: &Path,
) -> Result<GenReport, GenError> {
    Err(GenError::Unsupported(
        "native generator not implemented".into(),
    ))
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
    Ok(target_dir.join(PROFILE).join(&report.binary))
}
