// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `unique case` violation reports are glitch-immune (LRM 12.5.3.1): flushed when the process re-runs,
//! reported when the time step ends (lane v8-works). Each
//! test compares the native run with the interpreter and asserts that no unit is forced dynamic.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_file(path: &std::path::Path) -> carc_ir::Design {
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

/// Run `tests/sv/<name>.sv` natively and in the interpreter: same output, nothing forced dynamic.
fn static_equals_interp(name: &str, min_static: usize) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(format!("{name}.sv"));
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: units were forced dynamic by the generator"
    );
    assert!(
        last_static_units() >= min_static,
        "{name}: {} static units",
        last_static_units()
    );
    got.1
}

/// 12.4.2.2: the report of a check inside a function belongs to the calling process; the one that
/// glitches loses it, the one that keeps the overlap reports it (once).
#[test]
fn unique_if_in_a_function_is_reported_per_calling_process() {
    let out = static_equals_interp("unique_func", 0);
    assert_eq!(
        out.matches("if statement has no true condition").count()
            + out.matches("more than one true condition").count(),
        1,
        "{out}"
    );
    assert!(out.contains("more than one true condition"), "{out}");
}
