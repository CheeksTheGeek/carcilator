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

/// Which wires the pass may fold: `Default` (nothing for a design this small), `Off` (`CARC_NO_GATE`), `Copy`
/// (`CARC_GATE=copy`: whole-variable copies and constants), `Big` (`CARC_GATE=big`: the default of a design whose
/// state exceeds the L1d) or `Full` (`CARC_GATE=1`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gate {
    Default,
    Off,
    Copy,
    Big,
    /// `CARC_GATE=big` with `CARC_GATE_BIGSINGLE=1`: a wire with one read site takes any expression (before v9-eh1c).
    BigSingle,
    Full,
}

fn run_with(d: &carc_ir::Design, name: &str, gate: Gate) -> ((i32, String), usize) {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: serialised by ENV; no other thread of this test binary reads the variable meanwhile.
    unsafe {
        std::env::remove_var("CARC_NO_GATE");
        std::env::remove_var("CARC_GATE");
        std::env::remove_var("CARC_GATE_BIGSINGLE");
        match gate {
            Gate::Default => {}
            Gate::Off => std::env::set_var("CARC_NO_GATE", "1"),
            Gate::Copy => std::env::set_var("CARC_GATE", "copy"),
            Gate::Big => std::env::set_var("CARC_GATE", "big"),
            Gate::BigSingle => {
                std::env::set_var("CARC_GATE", "big");
                std::env::set_var("CARC_GATE_BIGSINGLE", "1");
            }
            Gate::Full => std::env::set_var("CARC_GATE", "1"),
        }
    }
    let r = run_generated(d, name);
    let n = last_static_units();
    unsafe {
        std::env::remove_var("CARC_NO_GATE");
        std::env::remove_var("CARC_GATE");
        std::env::remove_var("CARC_GATE_BIGSINGLE");
    }
    (r, n)
}

#[test]
fn single_driver_wires_are_substituted_exactly() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/gate_wires.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let (off, units_off) = run_with(&d, "gate_off", Gate::Off);
    let (on, units_on) = run_with(&d, "gate_on", Gate::Full);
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

/// The modes (v8-vx3): copy mode folds the copies and the constant only, big mode also wires with one read site,
/// the full pass the most; every one equals the interpreter. A design this small keeps the pass off by default
/// (its state fits the L1d, folding only moves work).
#[test]
fn the_modes_fold_nested_amounts_and_the_default_is_off_for_a_small_state() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/gate_wires.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let (off, units_off) = run_with(&d, "gate_c_off", Gate::Off);
    let (def, units_def) = run_with(&d, "gate_c_def", Gate::Default);
    let (copy, units_copy) = run_with(&d, "gate_c_copy", Gate::Copy);
    let (big, units_big) = run_with(&d, "gate_c_big", Gate::Big);
    let (bigs, units_bigs) = run_with(&d, "gate_c_bigs", Gate::BigSingle);
    let (_, units_full) = run_with(&d, "gate_c_full", Gate::Full);
    for (n, r) in [
        ("off", &off),
        ("default", &def),
        ("copy", &copy),
        ("big", &big),
        ("big-single", &bigs),
    ] {
        assert_eq!(
            &want, r,
            "native with gate mode {n} differs from the interpreter"
        );
    }
    assert_eq!(
        units_def, units_off,
        "a small state keeps the pass off by default"
    );
    // c1 and c2 go in copy mode
    assert!(
        units_copy + 2 <= units_off,
        "copy mode: {units_off} -> {units_copy}"
    );
    // v9-eh1c: big mode keeps a wire with one read site and arithmetic (`big`, `t`): the reader would wake on every
    // input of the expression; `CARC_GATE_BIGSINGLE=1` folds it as before
    assert!(
        units_big <= units_copy,
        "big mode folds at least the copies: {units_copy} -> {units_big}"
    );
    assert!(
        units_bigs + 1 <= units_big,
        "the old one-site folding removes more units: big {units_big}, big-single {units_bigs}"
    );
    assert!(
        units_full <= units_bigs,
        "full {units_full} vs big-single {units_bigs}"
    );
}
