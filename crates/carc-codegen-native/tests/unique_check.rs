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

/// No-match and overlap reports of unique/unique0/priority if and case, the static (always_comb)
/// and the dynamic (`always @(a)`) path alike; native equals the interpreter. Red first: the `if`
/// forms reported nothing and the case overlap was not checked.
#[test]
fn unique_if_and_case_overlap_and_no_match_are_reported() {
    let out = static_equals_interp("unique_check", 0);
    let n = |m: &str| out.matches(m).count();
    // a takes 0..7 once each. no true condition: line 6 for a in {0,3..7} (6), line 10 for {0,4}
    // (2), line 18 for all but 5 and 6 (6); overlap: lines 10 and 14 at 3 and 7 (4 in all); case
    // overlap at a=2 (line 22) and a=3 (line 29); case no-match: line 22 for {0,3,5,6,7}
    assert_eq!(n("if statement has no true condition"), 14, "{out}");
    assert_eq!(
        n("if statement has more than one true condition"),
        4,
        "{out}"
    );
    assert_eq!(
        n("case statement has more than one matching item"),
        2,
        "{out}"
    );
    assert_eq!(
        n("case statement has no matching item and no default"),
        5,
        "{out}"
    );
}
