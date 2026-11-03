// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Wire substitution (`gate.rs`, `carc_opt::gate`): the native result with the pass equals the
//! interpreter and the native result without it, and the pass removes units.
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::Mutex;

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

fn run_with(d: &carc_ir::Design, name: &str, gate: bool) -> ((i32, String), usize) {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: serialised by ENV; no other thread of this test binary reads the variable meanwhile.
    unsafe {
        std::env::remove_var("CARC_NO_GATE");
        if gate {
            std::env::set_var("CARC_GATE", "1");
        } else {
            std::env::remove_var("CARC_GATE");
        }
    }
    let r = run_generated(d, name);
    let n = last_static_units();
    unsafe { std::env::remove_var("CARC_GATE") };
    (r, n)
}

#[test]
fn single_driver_wires_are_substituted_exactly() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/gate_wires.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let (off, units_off) = run_with(&d, "gate_off", false);
    let (on, units_on) = run_with(&d, "gate_on", true);
    assert_eq!(
        want, off,
        "native without the pass differs from the interpreter"
    );
    assert_eq!(
        want, on,
        "native with the pass differs from the interpreter"
    );
    assert!(units_off > 0 && units_on > 0, "static path taken");
    // c1, c2, k, s, t, big, unused go; sel, ev, ini, fb (read by a reader that writes its
    // input is not the case here, fb stays only if costly) stay
    assert!(
        units_on + 6 <= units_off,
        "units {units_off} -> {units_on}: the pass must remove at least 6"
    );
}
