// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator command-line entry point.
//!
//! Mirrors the option handling at the top of `Verilator.cpp`'s `main`:
//! early-exit text (`--version`, `--getenv`) goes to stdout with status 0,
//! option errors go to stderr with status 1. Then the design is compiled with
//! slang (parse, elaborate, lint). `--lint-only` stops there. `--binary` continues with the
//! conversion pipeline (see [`carcilator::pipeline`]), emits a Rust crate under `--Mdir`, builds it
//! with cargo and installs the executable as `<Mdir>/<prefix>`. Any other mode stops with
//! `%Error-CARC-UNSUPPORTED` and status 1 rather than pretending to succeed.

use carc_ast::Ast;
use carc_passes::{Ctx, Globals};
use carc_util::Diag;
use carcilator::options::Options;
use carcilator::pipeline::Pipeline;
use carcilator::{binary, default_prefix};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--interp-run") {
        std::process::exit(carcilator::interp_run::main_run(&args));
    }
    let mut opts = match Options::parse(&args) {
        Ok(opts) => opts,
        Err(text) => {
            eprintln!("{text}");
            std::process::exit(1);
        }
    };
    for w in &opts.warnings {
        eprintln!("{w}");
    }
    if let Some(text) = &opts.early_exit {
        print!("{text}");
        return;
    }

    // Verilator creates the output directory while parsing options.
    let mdir = std::path::PathBuf::from(&opts.mdir);
    if opts.binary
        && let Err(e) = std::fs::create_dir_all(&mdir)
    {
        eprintln!("%Error: Can't create directory {}: {e}", mdir.display());
        std::process::exit(1);
    }

    let mut diag = Diag::new();
    let design = carc_front::compile_with_filter(
        &opts,
        &mut diag,
        Some(&mut carc_lint::hook),
        Some(&mut carc_lint::filter),
    );
    // Verilator.cpp: V3Error::abortIfWarnings() after the front end (exits 1).
    diag.abort_if_warnings();

    if opts.lint_only {
        // FSM coverage warnings come from elaboration (`V3FsmDetect`), which a lint run reaches.
        // The tri-state restrictions of V3Tristate are found there too (`carc_elab::tricheck`);
        // only a design that mentions a tri-state construct pays for the elaboration.
        if let Some(design) = &design
            && (opts.flag("coverage-fsm") || carc_elab::mentions_tristate(design))
        {
            let _ = carcilator::interp_run::elaborate(design, &mut diag, &opts);
            diag.abort_if_warnings();
        }
        return;
    }
    if opts.flag("interp") {
        let Some(design) = design else {
            diag.exit_if_errors();
            std::process::exit(1);
        };
        std::process::exit(carcilator::interp_run::main_interp(
            &opts, &args, &design, &mut diag,
        ));
    }
    if !opts.binary && !carcilator::rust_run::native_driver(&opts) {
        // Verilation only (`-cc`/`-sc` without a harness to build, `-E`, ...): the design is
        // elaborated and checked, nothing is generated or run.
        let Some(design) = design else {
            diag.exit_if_errors();
            std::process::exit(1);
        };
        std::process::exit(carcilator::rust_run::verilate_only(
            &opts, &design, &mut diag,
        ));
    }
    if !opts.flag("reference-port") && std::env::var_os("CARCILATOR_REFERENCE_PORT").is_none() {
        // The v2 path: slang -> CIR -> carc-opt -> generated Rust workspace -> cargo build.
        let Some(design) = design else {
            diag.exit_if_errors();
            std::process::exit(1);
        };
        std::process::exit(carcilator::rust_run::main_rust(&opts, &design, &mut diag));
    }
    diag.exit_if_errors();
    let Some(design) = design else {
        std::process::exit(1);
    };

    if opts.prefix.is_empty() {
        opts.prefix = default_prefix(&opts);
    }
    if opts.mod_prefix.is_empty() {
        opts.mod_prefix = opts.prefix.clone();
    }

    let mut ast = Ast::new();
    let netlist = carc_front::build_netlist(&design, &mut ast, &mut diag);
    diag.exit_if_errors();

    let ctx = Ctx {
        globals: Globals::default(),
        opts: opts.clone(),
        diag,
    };
    let mut pipe = Pipeline::new(ast, netlist, ctx, &mdir, &opts.prefix);
    pipe.process();
    pipe.dump_final();
    pipe.ctx.diag.exit_if_errors();

    binary::emit_and_build(&pipe.ast, pipe.netlist, &pipe.ctx);
}
