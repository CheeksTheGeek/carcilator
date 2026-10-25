// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The back end of `--binary`: emit the Rust crate, build it with cargo and install the
//! executable where Verilator puts its own (`<Mdir>/<exeName>`, `exeName` = `-o` or the prefix).

use std::path::{Path, PathBuf};
use std::process::Command;

use carc_ast::{Ast, NodeId};
use carc_emit::{EmitOptions, emit_crate_files};
use carc_passes::Ctx;

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1);
}

/// Directory of the `carcilator-rt` crate the emitted crate depends on.
fn runtime_path() -> String {
    let root = std::env::var("CARCILATOR_ROOT")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../..").to_string());
    format!("{root}/crates/carcilator-rt")
}

/// Emit `<Mdir>/<prefix>_rs`, run `cargo build --release` on it and copy the executable.
pub fn emit_and_build(ast: &Ast, netlist: NodeId, ctx: &Ctx) {
    let opts = &ctx.opts;
    let mdir = Path::new(&opts.mdir);
    let top = ast.netlist_data(netlist).resolved_top_module_name.clone();
    let eopts = EmitOptions {
        top_name: top.clone(),
        source_file: opts.files.first().cloned().unwrap_or_default(),
        output_split: usize::try_from(opts.int("output-split"))
            .unwrap_or(0)
            .max(1),
        binary: true,
        runtime_path: runtime_path(),
    };
    let em = emit_crate_files(ast, netlist, &ctx.diag.files, &eopts);
    if !em.unsupported.is_empty() {
        eprintln!(
            "%Error-CARC-UNSUPPORTED: emit not implemented for: {}",
            em.unsupported.join("; ")
        );
        std::process::exit(1);
    }
    let crate_dir = mdir.join(format!("{}_rs", opts.prefix));
    for (rel, text) in &em.files {
        let p = crate_dir.join(rel);
        if let Some(d) = p.parent()
            && let Err(e) = std::fs::create_dir_all(d)
        {
            fail(&format!("%Error: Can't create {}: {e}", d.display()));
        }
        if let Err(e) = std::fs::write(&p, text) {
            fail(&format!("%Error: Can't write {}: {e}", p.display()));
        }
    }
    if !opts.build {
        return;
    }

    let crate_dir = std::fs::canonicalize(&crate_dir).unwrap_or(crate_dir);
    let target: PathBuf = match std::env::var_os("CARCILATOR_TARGET_DIR") {
        Some(t) if !t.is_empty() => PathBuf::from(t),
        _ => crate_dir.join("target"),
    };
    let out = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--release", "--offline", "--quiet"])
        .current_dir(&crate_dir)
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .unwrap_or_else(|e| fail(&format!("%Error: cannot run cargo: {e}")));
    if !out.status.success() {
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
        fail("%Error: carcilator: cargo build of the emitted crate failed");
    }
    let built = target.join("release").join(format!("v{top}"));
    let exe_name = if opts.exe_name.is_empty() {
        opts.prefix.clone()
    } else {
        opts.exe_name.clone()
    };
    let dest = mdir.join(exe_name);
    let built = std::fs::canonicalize(&built).unwrap_or(built);
    if let Err(e) = std::fs::copy(&built, &dest) {
        fail(&format!(
            "%Error: Can't copy {} to {}: {e}",
            built.display(),
            dest.display()
        ));
    }
}
