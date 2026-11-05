// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! OpenTitan generator gaps (lane v8-gaps2): shapes that forced units onto the event kernel. Each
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

/// A register read-data mux: `unique case (1'b1)` over the bits of a 150-bit `logic` vector. The
/// vector is read as a two-state wide value re-typed four-state for the case comparison; its bits
/// are selected from the limbs (red first: "four-state value in the static path").
#[test]
fn reg_rdata_case_over_wide_hit_vector_is_static() {
    let out = static_equals_interp("reg_rdata_wide_hit", 3);
    assert!(out.contains("ffffffff"), "{out}");
}

/// Non-blocking writes to a run-time part of an element of an array of wide elements, in a loop,
/// clipped at the element's edge (red first: "non-blocking write to a dynamic part of an array
/// element").
#[test]
fn nba_to_dynamic_part_of_wide_array_element_is_static() {
    static_equals_interp("nba_dyn_part_wide", 1);
}

/// `case` and `inside` over a 320-bit state (lc_ctrl `dec_lc_state`, `next_lc_state` shape): wide
/// equality and range conditions in the static path (red first: "value of width 320 in the static
/// path" and "wide operation Inside").
#[test]
fn case_and_inside_over_wide_values_are_static() {
    let out = static_equals_interp("wide_case_inside", 3);
    assert!(out.contains(" 1 "), "{out}");
}

/// A parameter array of 357-bit packed structs read with a run-time index, whole and by field
/// (kmac `AppCfg`): a `const` table of limb arrays (red first: "is not a native field (cause:
/// parameter)").
#[test]
fn parameter_array_of_wide_structs_is_static() {
    let out = static_equals_interp("param_array_wide", 2);
    assert!(out.contains("cafe0001"), "{out}");
}

/// A conditional between two unpacked arrays of 256-bit elements goes through a local array of wide
/// elements (aes_cipher_core `key_full_d`): red first "local unpacked array of this element type".
#[test]
fn local_array_of_wide_elements_is_static() {
    static_equals_interp("local_array_wide", 3);
}

/// HardFloat `lowMaskHiLo`: `(c >>> in) >> k` over a signed vector of 257 bits and of 65 bits, `c` built by two
/// part-select assignments (red first: "shift of unsupported operands", 8 BlackParrot units forced dynamic),
/// and a direct wide signed `>>>` with a run-time amount.
#[test]
fn wide_signed_arithmetic_shift_is_static() {
    let out = static_equals_interp("bp_lowmask_ashr", 3);
    assert!(out.lines().count() > 3, "{out}");
}

/// `$countones` / `$onehot` / `$onehot0` of a narrow and a wide two-state value in an `always_ff` assertion (red
/// first: "system task CountOnes in a native process", 18 BlackParrot clocked units forced dynamic).
#[test]
fn countones_in_a_clocked_assertion_is_static() {
    let out = static_equals_interp("bp_countones_assert", 2);
    assert!(out.contains("1 1"), "{out}");
}
