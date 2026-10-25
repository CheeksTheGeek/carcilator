// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! End-to-end: every design in `tests/e2e/` verilated by the reference Verilator and by
//! `carcilator --reference-port --binary` must run to identical stdout and exit status.

use std::path::Path;
use std::process::ExitCode;

#[test]
fn e2e_designs_match_reference() {
    if !xtask::refv::ref_bin().exists() || std::env::var_os("CARGO_TARGET_DIR").is_none() {
        eprintln!("skipped: reference Verilator or CARGO_TARGET_DIR missing");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/e2e");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("tests/e2e")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sv"))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no e2e designs");
    let code = xtask::diff::main(&files);
    assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::SUCCESS));
}

#[test]
fn pipeline_diff_runs_on_hello() {
    if !xtask::refv::ref_bin().exists() || std::env::var_os("CARGO_TARGET_DIR").is_none() {
        eprintln!("skipped: reference Verilator or CARGO_TARGET_DIR missing");
        return;
    }
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/e2e/hello.sv");
    // The v1 front-end still lacks pre-registered dtypes and the const-pool scope, so the
    // trees are not identical; the driver must nevertheless run and report.
    let _ = xtask::pipeline_diff::main(&[f.to_string_lossy().into_owned()]);
}
