// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator command-line entry point.
//!
//! Mirrors the option handling at the top of `Verilator.cpp`'s `main`:
//! early-exit text (`--version`, `--getenv`) goes to stdout with status 0,
//! option errors go to stderr with status 1.

use carcilator::options::Options;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match Options::parse(&args) {
        Ok(opts) => {
            for w in &opts.warnings {
                eprintln!("{w}");
            }
            if let Some(text) = &opts.early_exit {
                print!("{text}");
            }
        }
        Err(text) => {
            eprintln!("{text}");
            std::process::exit(1);
        }
    }
}
