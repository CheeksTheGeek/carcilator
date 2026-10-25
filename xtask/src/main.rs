// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Developer tasks: `cargo xtask ci`, `ref-verilator`, `dump-ref`, `tree-diff`, `regress`.

use std::process::{Command, ExitCode};
use xtask::{diff, emit_check, pipeline_diff, refv, regress, treediff, v2diff};

fn run(args: &[&str]) -> bool {
    eprintln!("+ cargo {}", args.join(" "));
    Command::new(env!("CARGO"))
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

fn ci() -> ExitCode {
    let steps: [&[&str]; 3] = [
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["test", "--workspace", "-q"],
    ];
    for step in steps {
        if !run(step) {
            eprintln!("CI_FAIL: cargo {}", step.join(" "));
            return ExitCode::FAILURE;
        }
    }
    println!("CI_OK");
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("ci") => ci(),
        Some("ref-verilator") => refv::ref_verilator(),
        Some("dump-ref") => refv::dump_ref(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("tree-diff") => treediff::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("emit-check") => emit_check::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("diff") => diff::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("pipeline-diff") => pipeline_diff::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("regress") => regress::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("v2-diff") => v2diff::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        other => {
            eprintln!(
                "unknown xtask {other:?}; available: ci, ref-verilator, dump-ref, tree-diff, regress, emit-check, diff, pipeline-diff, v2-diff"
            );
            ExitCode::FAILURE
        }
    }
}
