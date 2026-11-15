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
use carcilator::{binary, default_prefix, depfile, makejson, stats};

/// Write the `--stats` file after a successful run, then exit with `code`.
fn finish(opts: &Options, args: &[String], code: i32) -> ! {
    if code == 0 {
        let prefix = if opts.prefix.is_empty() {
            default_prefix(opts)
        } else {
            opts.prefix.clone()
        };
        if let Err(e) = stats::write(opts, args, &prefix)
            .and_then(|()| makejson::write(opts, &prefix))
            .and_then(|()| depfile::write(opts, &prefix))
        {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    std::process::exit(code)
}

fn main() {
    stats::init();
    // The elaboration, analysis and scheduling passes run per definition on rayon workers, whose
    // default 2 MiB stack is far smaller than the main thread's: a deep (but iteratively
    // lowered) shape must not depend on which thread a definition lands on. Virtual memory only.
    let _ = rayon::ThreadPoolBuilder::new()
        .stack_size(256 << 20)
        .build_global();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--carc-lib-build") {
        std::process::exit(carcilator::libcreate::lib_build_main(&args));
    }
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
    // `--generate-key`: print a fresh `--protect-key` and stop (`V3Options.cpp:1593`).
    if opts.flag("generate-key") {
        println!("{}", carcilator::rust_run::default_protect_key());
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

    // `--no-verilate`: no parsing, elaboration or generation (`V3Options::m_verilate`); with
    // `--build` the files an earlier run wrote are built again.
    if !opts.flag("verilate") {
        let code = if opts.build {
            carcilator::rust_run::rebuild(&opts)
        } else {
            0
        };
        std::process::exit(code);
    }

    let mut diag = Diag::new();
    // `-E`: the preprocessed text only (Verilator does not parse or elaborate either).
    if opts.flag("E") {
        let ok = carc_front::preprocess_only(&opts, &mut diag);
        diag.abort_if_warnings();
        finish(&opts, &args, if ok { 0 } else { 1 });
    }
    carcilator::rust_run::prefetch_runtime(&opts);
    let design = carc_front::compile_with_filter(
        &opts,
        &mut diag,
        Some(&mut carc_lint::hook),
        Some(&mut carc_lint::filter),
    );
    // Verilator.cpp: V3Error::abortIfWarnings() after the front end (exits 1).
    diag.abort_if_warnings();
    stats::stage("front");
    if opts.flag("stats") {
        stats::count("Input, Verilog files given", opts.files.len() as u64);
        let bytes: u64 = opts
            .files
            .iter()
            .filter_map(|f| std::fs::metadata(f).ok())
            .map(|m| m.len())
            .sum();
        stats::count("Input, Verilog bytes read", bytes);
    }

    if opts.lint_only {
        // FSM coverage warnings come from elaboration (`V3FsmDetect`), which a lint run reaches.
        // The tri-state restrictions of V3Tristate (`carc_elab::tricheck`) need only the syntax.
        if let Some(design) = &design {
            if opts.flag("coverage-fsm") {
                let _ = carcilator::interp_run::elaborate(design, &mut diag, &opts);
            } else {
                carc_elab::lint_tristate(design, &mut diag, opts.flag("lrm-strength"));
            }
            diag.abort_if_warnings();
        }
        finish(&opts, &args, 0);
    }
    if !opts.lib_create.is_empty() {
        let Some(design) = design else {
            diag.exit_if_errors();
            std::process::exit(1);
        };
        let code = carcilator::libcreate::run(&opts, &design, &mut diag);
        finish(&opts, &args, code);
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
        let mut code = carcilator::rust_run::verilate_only(&opts, &design, &mut diag);
        // Verilation succeeded but a `--exe` build that was asked for cannot happen: say so
        // (after elaboration, so a design error is reported as itself).
        if code == 0
            && let Some(msg) = carcilator::rust_run::exe_build_error(&opts)
        {
            eprintln!("{msg}");
            code = 1;
        }
        finish(&opts, &args, code);
    }
    if !opts.flag("reference-port") && std::env::var_os("CARCILATOR_REFERENCE_PORT").is_none() {
        // The v2 path: slang -> CIR -> carc-opt -> generated Rust workspace -> cargo build.
        let Some(design) = design else {
            diag.exit_if_errors();
            std::process::exit(1);
        };
        let code = carcilator::rust_run::main_rust(&opts, design, &mut diag);
        finish(&opts, &args, code);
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
