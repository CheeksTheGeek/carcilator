// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The v2 `--binary` path: slang design -> CIR (`carc-elab`) -> `carc-opt` -> generated Rust
//! workspace (`carc-codegen-rust`) -> `cargo build --offline` -> `<Mdir>/<exeName>`.
//!
//! The generated workspace lives in `<Mdir>/<prefix>_rs2` (the frozen `--reference-port` pipeline
//! uses `<prefix>_rs`). Its target directory is `$CARCILATOR_TARGET_DIR` when set (share it
//! between runs to keep the runtime crates built), else `<workspace>/target`.

use crate::options::Options;
use carc_util::Diag;
use std::path::{Path, PathBuf};

fn fail(msg: &str) -> i32 {
    eprintln!("{msg}");
    1
}

/// Run the `--binary` flow for `design`; returns the process exit status.
pub fn main_rust(opts: &Options, design: &sv_lang::Design, diag: &mut Diag) -> i32 {
    diag.exit_if_errors();
    let Some(mut d) = crate::interp_run::elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    let _ = carc_opt::optimize(&mut d, &carc_opt::Options::default());

    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let mdir = Path::new(&opts.mdir);
    let ws = mdir.join(format!("{prefix}_rs2"));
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
    let target = match std::env::var_os("CARCILATOR_TARGET_DIR") {
        Some(t) if !t.is_empty() => PathBuf::from(t),
        _ => ws_abs.join("target"),
    };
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
