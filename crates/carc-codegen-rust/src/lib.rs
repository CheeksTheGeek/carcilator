// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR to Rust code generator.

use carc_ir::Design;
use std::io;
use std::path::{Path, PathBuf};

/// Generator options.
#[derive(Clone, Debug)]
pub struct GenOptions {
    /// Prefix for generated crate names (keeps several designs in one cargo workspace apart).
    pub crate_prefix: String,
}

impl Default for GenOptions {
    fn default() -> Self {
        GenOptions {
            crate_prefix: "gen".into(),
        }
    }
}

/// What `generate` wrote.
#[derive(Clone, Debug)]
pub struct GenReport {
    /// Workspace root (contains `Cargo.toml`).
    pub workspace: PathBuf,
    /// Name of the binary produced by `cargo build`.
    pub binary: String,
}

/// Write a cargo workspace for `design` into `out_dir`.
pub fn generate(design: &Design, opts: &GenOptions, out_dir: &Path) -> io::Result<GenReport> {
    let _ = (design, opts, out_dir);
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "carc-codegen-rust: not implemented",
    ))
}
