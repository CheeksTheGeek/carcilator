// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator command-line entry point.
//!
//! Mirrors the option handling at the top of `Verilator.cpp`'s `main`:
//! early-exit text (`--version`, `--getenv`) goes to stdout with status 0,
//! option errors go to stderr with status 1. Then the design is compiled with
//! slang (parse, elaborate, lint). Code generation is not wired up yet, so any
//! mode other than `--lint-only` stops with `%Error-CARC-UNSUPPORTED` and status 1
//! rather than pretending to succeed.

use carc_util::Diag;
use carcilator::options::Options;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match Options::parse(&args) {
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

    let mut diag = Diag::new();
    let _design = carc_front::compile(&opts, &mut diag);
    // Verilator.cpp: V3Error::abortIfWarnings() after the front end (exits 1).
    diag.abort_if_warnings();

    if !opts.lint_only {
        eprintln!(
            "%Error-CARC-UNSUPPORTED: carcilator: code generation is not implemented yet; only --lint-only runs"
        );
        std::process::exit(1);
    }
}
