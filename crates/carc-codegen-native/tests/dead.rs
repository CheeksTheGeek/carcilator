// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dead-logic elimination (`carc_schedule::dead`, docs/skipping.md trick 2) in generated code:
//! the output equals the interpreter's, and the logic nothing observes is not in the static
//! schedule (`CARC_NO_DEAD=1` keeps it: the A/B switch).
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::Mutex;

/// `CARC_NO_DEAD` is process-wide: the tests of this file take turns.
static ENV: Mutex<()> = Mutex::new(());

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

#[test]
fn unobserved_logic_is_not_in_the_static_schedule() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/dead_logic.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // SAFETY: serialised by ENV; no other thread of this binary reads the variable meanwhile.
    unsafe { std::env::remove_var("CARC_NO_DEAD") };
    let got = run_generated(&d, "dead_on");
    let on = last_static_units();
    unsafe { std::env::set_var("CARC_NO_DEAD", "1") };
    let got_off = run_generated(&d, "dead_off");
    let off = last_static_units();
    unsafe { std::env::remove_var("CARC_NO_DEAD") };
    assert_eq!(
        want, got,
        "native (dead logic removed) differs from the interpreter"
    );
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(on > 0 && off > 0, "static path taken: {on} {off}");
    // unused1..3, the unread child outputs (copy of the clock, dead_y) and their connections
    assert!(
        on + 4 <= off,
        "dead logic still in the schedule: {on} static units with the pass, {off} without"
    );
}
