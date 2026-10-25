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
    // `CARCILATOR_CODEGEN=native` selects the standalone native generator; designs it does not
    // emit yet (`Unsupported`) fall back to the hybrid with a note on stderr.
    if std::env::var("CARCILATOR_CODEGEN").is_ok_and(|v| v == "native")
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

/// The native flow. `None` means "unsupported, use the hybrid"; `Some(status)` is final.
fn native_flow(
    opts: &Options,
    d: &carc_ir::Design,
    mdir: &Path,
    ws: &Path,
    prefix: &str,
) -> Option<i32> {
    let nws = mdir.join(format!("{prefix}_rsn"));
    let mut gopts = carc_codegen_native::GenOptions {
        crate_prefix: "n".into(),
        ..Default::default()
    };
    if let Ok(root) = std::env::var("CARCILATOR_ROOT") {
        gopts.crates_root = PathBuf::from(root).join("crates");
    }
    // Developer knob (build-time experiments): Definitions per generated group crate.
    if let Some(n) = std::env::var("CARCILATOR_DEFS_PER_GROUP")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        gopts.defs_per_group = n;
    }
    let report = match carc_codegen_native::generate(d, &gopts, &nws) {
        Ok(r) => r,
        Err(carc_codegen_native::GenError::Unsupported(why)) => {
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
    if !opts.build {
        return Some(0);
    }
    let ws_abs = std::fs::canonicalize(&nws).unwrap_or(nws);
    let report = carc_codegen_native::GenReport {
        workspace: ws_abs.clone(),
        ..report
    };
    let target = match std::env::var_os("CARCILATOR_TARGET_DIR") {
        Some(t) if !t.is_empty() => PathBuf::from(t),
        _ => ws_abs.join("target"),
    };
    let built = match carc_codegen_native::build(&report, &target) {
        Ok(p) => p,
        Err(e) => {
            return Some(fail(&format!(
                "{e}\n%Error: carcilator: cargo build of the generated crates failed"
            )));
        }
    };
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
