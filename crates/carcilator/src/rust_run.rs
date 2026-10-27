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
fn target_dir(ws: &Path) -> (PathBuf, Option<std::fs::File>) {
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

fn fail(msg: &str) -> i32 {
    eprintln!("{msg}");
    1
}

/// True when the native generator is selected and the command line is the regression driver's
/// `-cc --exe <prefix>__main.cpp` form: the generated model is then built into the executable
/// the driver's `make` step would have produced (as `--interp` does).
pub fn native_driver(opts: &Options) -> bool {
    (std::env::var("CARCILATOR_CODEGEN").is_ok_and(|v| v == "native") || check_file().is_some())
        && opts.exe
        && matches!(crate::interp_run::recognise_driver_main(opts), Ok(Some(_)))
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

/// Run the `--binary` flow for `design`; returns the process exit status.
pub fn main_rust(opts: &Options, design: &sv_lang::Design, diag: &mut Diag) -> i32 {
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

fn main_rust_inner(opts: &Options, design: &sv_lang::Design, diag: &mut Diag) -> i32 {
    diag.exit_if_errors();
    let Some(mut d) = crate::interp_run::elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    // Traced variables are observable: dead-store elimination keeps them.
    let traced =
        opts.trace || opts.trace_enabled_vcd || opts.trace_enabled_fst || opts.trace_enabled_saif;
    let _ = carc_opt::optimize(
        &mut d,
        &carc_opt::Options {
            trace: traced,
            ..carc_opt::Options::default()
        },
    );

    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let mdir = Path::new(&opts.mdir);
    let ws = mdir.join(format!("{prefix}_rs2"));
    // `CARCILATOR_CODEGEN=native` selects the standalone native generator; designs it does not
    // emit yet (`Unsupported`) fall back to the hybrid with a note on stderr.
    if (std::env::var("CARCILATOR_CODEGEN").is_ok_and(|v| v == "native") || check_file().is_some())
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
    let mut renamed: Option<carc_ir::Design> = None;
    // The driver's generated `--exe` main toggles `clk` and steps time; the C++ is never built,
    // so the equivalent main (`carcilator_rt::driver_main`) runs on the generated model.
    match crate::interp_run::recognise_driver_main(opts) {
        Ok(Some((_, dm))) => {
            // `%m` names the instance under the model's name (`top.t`), as the interpreter does.
            let mut named = d.clone();
            // A design with no top (only packages and classes) has no instance to rename.
            if let Some(&top) = named.tops.first() {
                let n = format!("{}.{}", dm.top_name, named.insts[top].name.as_str());
                named.insts[top].name = carc_ir::Symbol::new(&n);
            }
            renamed = Some(named);
            gopts.testbench = Some(format!(
                "fn testbench<M: VerilatedModel + PortAccess>(top: &mut M) -> i32 {{\n    \
                 let dm = carcilator_rt::driver_main::DriverMain::parse({:?}).expect(\"driver main\");\n    \
                 let args: Vec<String> = std::env::args().skip(1).collect();\n    \
                 let ctx = top.context().clone();\n    \
                 carcilator_rt::driver_main::apply_context(&ctx, &dm, &args);\n    \
                 carcilator_rt::driver_main::run_driver_main(top, &dm)\n}}\n",
                dm.render()
            ));
        }
        Ok(None) => {}
        Err(why) => return Some(fail(&format!("%Error: carcilator: {why}"))),
    }
    // `--vpi` and `--public*` (`docs/vpi.md`): scopes register with `--vpi` alone; variables are
    // reachable only when marked public.
    gopts.vpi = opts.flag("vpi");
    if opts.trace || opts.trace_enabled_vcd || opts.trace_enabled_fst || opts.trace_enabled_saif {
        gopts.trace = Some(carc_codegen_native::TraceOpts {
            depth: opts.int("trace-depth").max(0) as u32,
            params: opts.flag("trace-params"),
            max_width: opts.int("trace-max-width").max(0) as u32,
            max_array: opts.int("trace-max-array").max(0) as u32,
            underscore: opts.flag("trace-underscore"),
            structs: opts.flag("trace-structs"),
        });
    }
    if gopts.vpi
        && ["public", "public-flat", "public-flat-r", "public-flat-rw"]
            .iter()
            .any(|f| opts.flag(f))
    {
        let mut m = renamed.take().unwrap_or_else(|| d.clone());
        for def in m.defs.iter_mut() {
            for v in def.vars.iter_mut() {
                if !matches!(v.kind, carc_ir::VarKind::Param { .. }) {
                    v.attrs.public = true;
                }
            }
        }
        renamed = Some(m);
    }
    // DPI: a Rust module (`docs/dpi.md`) is compiled into the model; otherwise the user's C/C++
    // is archived and linked, with the header files written to -Mdir as for the interpreter.
    // A `--vpi` PLI source file is linked into the model too (its `vlog_startup_routines`).
    if !d.imports.is_empty() || !d.exports.is_empty() || opts.flag("vpi") {
        if let Some(src) = crate::dpi_lib::rust_module(opts) {
            gopts.dpi_rust = Some(src);
        } else {
            let libs = match crate::dpi_lib::classify(opts) {
                Ok(p) => p.libs,
                Err(why) => return Some(fail(&format!("%Error: carcilator: {why}"))),
            };
            match crate::dpi_lib::prepare_native(opts, d, prefix, &libs) {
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
    if let Some(file) = check_file() {
        let v = match carc_codegen_native::check(renamed.as_ref().unwrap_or(d), &gopts) {
            Ok(()) => "OK".to_string(),
            Err(carc_codegen_native::GenError::Unsupported(why)) => format!("UNSUPPORTED: {why}"),
            Err(e) => format!("ERROR: {e}"),
        };
        record_verdict(&file, &opts.mdir, &v);
        return Some(0);
    }
    let report = match carc_codegen_native::generate(renamed.as_ref().unwrap_or(d), &gopts, &nws) {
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
    let (target, _slot) = target_dir(&ws_abs);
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
