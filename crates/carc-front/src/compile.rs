// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Compile the design with slang's driver.
//!
//! Include semantics follow Verilator (recon/06 `--relative-includes`): an include name
//! resolves against the current directory first and then the `-I` directories; only with
//! `--relative-includes` is the including file's directory searched first. slang's default
//! is the opposite (file-relative first), so unless the flag is given slang's local lookup
//! is disabled (`--disable-local-includes`) and `.` is searched first.

use std::path::Path;

use carc_options::options::Options;
use carc_util::{Code, Diag, FileLineId, Severity};
use sv_lang::Driver;

use crate::diag_router::DiagRouter;
use crate::routing_table;

/// slang `--std` value for a Verilator `--language` name.
fn slang_std(language: &str) -> &'static str {
    match language {
        "1364-1995" | "1364-2001" | "1364-2005" => "1364-2005",
        "1800-2005" | "1800-2009" | "1800-2012" | "1800-2017" => "1800-2017",
        _ => "1800-2023",
    }
}

/// The slang argument vector (without a program name) for `opts`.
pub fn driver_args(opts: &Options, diag: &Diag) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |s: &str| a.push(s.to_string());

    push("--std");
    push(slang_std(&opts.default_language));

    if !opts.relative_includes {
        push("--disable-local-includes");
    }
    // Verilator searches the current directory before any -I directory.
    push("-I");
    push(".");
    for d in &opts.incdirs {
        push("-I");
        push(d);
        // Verilator also looks for `module x` in files `x.<ext>` of every include directory.
        push("-y");
        push(d);
    }
    for d in &opts.incdir_fallbacks {
        push("-I");
        push(d);
    }
    for ext in &opts.lib_exts {
        push("-Y");
        push(ext);
    }
    for f in &opts.libraries {
        push("-v");
        push(f);
    }
    for (name, value) in &opts.defines {
        push("-D");
        if value.is_empty() {
            push(name);
        } else {
            push(&format!("{name}={value}"));
        }
    }
    for name in &opts.undefines {
        push("-U");
        push(name);
    }
    if !opts.top_module.is_empty() {
        push("--top");
        push(&opts.top_module);
    }
    for (name, value) in &opts.params {
        push("-G");
        push(&format!("{name}={value}"));
    }

    // slang only issues most lint diagnostics when asked; ask for each one whose
    // Verilator code is enabled, and let `Diag` decide what prints.
    let mut seen = std::collections::BTreeSet::new();
    for r in routing_table::ROUTES {
        if let Some(opt) = r.slang.option_name()
            && !diag.warn_is_off(r.code)
            && seen.insert(opt)
        {
            push(&format!("-W{opt}"));
        }
    }

    for f in &opts.files {
        push(f);
    }
    a
}

/// Apply the parsed `-W*` options to `diag`, in Verilator's order: the global
/// lint/style switches, then per-code `-Wno-X`/`-Wwarn-X`, then `-Werror-X`.
pub fn apply_warning_options(opts: &Options, diag: &mut Diag) {
    diag.set_warn_fatal(opts.warn_fatal);
    diag.set_context(opts.context);
    if let Some(off) = opts.lint_off {
        diag.set_warn_enabled(Code::I_LINT, !off);
    }
    if let Some(off) = opts.style_off {
        diag.set_warn_enabled(Code::I_STYLE, !off);
    }
    for name in &opts.warn_off {
        diag.set_warn_enabled(Code::from_name(name), false);
    }
    for name in &opts.warn_on {
        diag.set_warn_enabled(Code::from_name(name), true);
    }
    for name in &opts.werror {
        diag.set_pretend_error(Code::from_name(name), true);
    }
}

/// Compile `opts.files` with slang and route every diagnostic into `diag`.
///
/// Returns `None` when nothing could be compiled (no input files, a missing file,
/// rejected arguments, or slang's freeze failing); the reason is already in `diag`.
/// A design with source errors still comes back as `Some`: callers check
/// `diag.error_count()` / `diag.exit_if_errors()` (design: slang errors exit 1).
pub fn compile(opts: &Options, diag: &mut Diag) -> Option<sv_lang::Design> {
    apply_warning_options(opts, diag);
    if opts.files.is_empty() {
        // Verilator: V3Options.cpp:1177
        diag.emit(
            Severity::Fatal,
            None,
            FileLineId::NONE,
            "verilator: No input Verilog file specified on command line, \
             see 'verilator --help' for more information",
        );
        return None;
    }
    let mut missing = false;
    for f in &opts.files {
        if !Path::new(f).is_file() {
            // Verilator: V3PreProc.cpp:865 `V3PreProcImp::openFile`
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("File not found: {f}"),
            );
            missing = true;
        }
    }
    if missing {
        return None;
    }

    register_input_names(&opts.files);
    let args = driver_args(opts, diag);
    let mut driver = match Driver::from_args(args) {
        Ok(d) => d,
        Err(e) => {
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang rejected the command line: {e}"),
            );
            return None;
        }
    };
    let design = match driver.compile() {
        Ok(d) => d,
        Err(e) => {
            diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang elaboration failed: {e}"),
            );
            return None;
        }
    };
    DiagRouter::route(&design, diag);
    // Lints that come from slang's analysis pass (unused/undriven nets, latches,
    // multi-driven variables) are not in `Design::diagnostics()`; run the
    // analysis on the frozen design and route its diagnostics too. Skipped
    // when the design already has errors, as slang's own driver does.
    if diag.error_count() == 0 {
        match design.analyze(sv_lang::AnalysisFlags::CHECK_UNUSED, 0) {
            Ok(analysis) => DiagRouter::route_items(analysis.diagnostics().items(), diag),
            Err(e) => diag.emit(
                Severity::Error,
                None,
                FileLineId::NONE,
                &format!("slang analysis failed: {e}"),
            ),
        }
    }
    Some(design)
}

/// Absolute input file names, keyed by the cwd-relative spelling slang reports for them.
static INPUT_NAMES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Lexically normalise `p` (drops `.` and resolves `..`).
fn normalize(p: &Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// slang reports a file given by absolute path relative to the cwd (`../../x.sv`), while
/// Verilator prints the name exactly as given: remember the absolute spellings.
fn register_input_names(files: &[String]) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let mut names = INPUT_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    for f in files {
        let p = Path::new(f);
        if p.is_absolute() {
            let mut rel = std::path::PathBuf::new();
            let (a, b) = (normalize(p), normalize(&cwd));
            let ac: Vec<_> = a.components().collect();
            let bc: Vec<_> = b.components().collect();
            let common = ac.iter().zip(&bc).take_while(|(x, y)| x == y).count();
            for _ in common..bc.len() {
                rel.push("..");
            }
            for c in &ac[common..] {
                rel.push(c.as_os_str());
            }
            names.push((rel.to_string_lossy().into_owned(), f.clone()));
        }
    }
}

/// The spelling Verilator would print for slang's `file`.
pub fn display_name(file: &str) -> String {
    let names = INPUT_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    names
        .iter()
        .find(|(rel, _)| rel == file)
        .map_or_else(|| file.to_string(), |(_, abs)| abs.clone())
}
