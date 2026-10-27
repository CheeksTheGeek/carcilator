// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The eight acceptance designs, elaborated to CIR and run in the interpreter, print exactly what
//! the reference Verilator prints.

use std::path::Path;
use std::process::ExitCode;

#[test]
fn v2diff_eight_designs_interp() {
    if !xtask::refv::ref_bin().exists() || std::env::var_os("CARGO_TARGET_DIR").is_none() {
        eprintln!("skipped: reference Verilator or CARGO_TARGET_DIR missing");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/carc-emit/tests/designs");
    let names = [
        "counter",
        "alu",
        "wide_shift",
        "hier",
        "arrays_nba",
        "pipeline3",
        "fsm",
        "display_all",
    ];
    let mut args: Vec<String> = names
        .iter()
        .map(|n| dir.join(format!("{n}.sv")).to_string_lossy().into_owned())
        .collect();
    args.extend(["--mode".to_string(), "interp".to_string()]);
    let code = xtask::v2diff::main(&args);
    assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::SUCCESS));
}

/// A design the interpreter path cannot handle must be reported as a failure, not a pass.
#[test]
fn v2diff_reports_a_mismatch() {
    let Some(base) = std::env::var_os("CARGO_TARGET_DIR") else {
        eprintln!("skipped: CARGO_TARGET_DIR missing");
        return;
    };
    if !xtask::refv::ref_bin().exists() {
        eprintln!("skipped: reference Verilator missing");
        return;
    }
    let dir = Path::new(&base).join("xtask-v2diff-fixture");
    std::fs::create_dir_all(&dir).unwrap();
    // Valid SystemVerilog that the interpreter path reports as unsupported (a covergroup).
    // Replace the construct when it becomes supported, or the test stops testing anything.
    let f = dir.join("unsup.sv");
    std::fs::write(
        &f,
        "module tb;\n  covergroup cg;\n    coverpoint 1'b0;\n  endgroup\n  initial begin\n    cg c = new;\n    c.sample();\n    $display(\"hi\");\n    $finish;\n  end\nendmodule\n",
    )
    .unwrap();
    let args = vec![
        f.to_string_lossy().into_owned(),
        "--mode".to_string(),
        "interp".to_string(),
    ];
    let code = xtask::v2diff::main(&args);
    assert_ne!(format!("{code:?}"), format!("{:?}", ExitCode::SUCCESS));
}
