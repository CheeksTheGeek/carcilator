// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The eight SystemVerilog designs of `carc-emit/tests/designs`: slang -> CIR -> optimise ->
//! generated Rust must print what the interpreter prints, and what the reference Verilator printed
//! (`carc-elab/tests/golden/<name>.out`, captured by its `regen_ref.sh`).
mod common;
use common::*;
use std::path::PathBuf;

fn designs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../carc-emit/tests/designs")
}

fn elaborate(name: &str) -> carc_ir::Design {
    let path = designs_dir().join(format!("{name}.sv"));
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

fn check(name: &str) {
    let d = elaborate(name);
    rust_equals_interp(&d, name);
    let dir = format!("{}/", designs_dir().canonicalize().unwrap().display());
    let (code, out) = run_generated(&d, name);
    assert_eq!(code, 0, "{name}: exit status");
    let norm = |s: &str| {
        s.replace(&dir, "")
            .replace(&format!("{}/", designs_dir().display()), "")
    };
    let gold = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../carc-elab/tests/golden")
            .join(format!("{name}.out")),
    )
    .expect("golden");
    assert_eq!(
        norm(&out),
        gold,
        "{name}: differs from the reference Verilator"
    );
}

#[test]
fn rust_equals_interp_eight_designs() {
    for n in [
        "counter",
        "alu",
        "wide_shift",
        "hier",
        "arrays_nba",
        "pipeline3",
        "fsm",
        "display_all",
    ] {
        check(n);
    }
}
