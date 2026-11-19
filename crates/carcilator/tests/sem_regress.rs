// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Semantic regressions found by the Verilator regression (lane v2-sem). Every `tests/sem/*.sv`
//! is a self-checking design that prints `PASS` and calls `$finish`; any other output fails. Each
//! runs on the interpreter oracle; with `CARC_TEST_NATIVE=1` it also runs on the native generator
//! (slow: it builds the generated crates).
use std::process::Command;

fn run(file: &str, native: bool) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-sem-{}-{}-{}",
            file.trim_end_matches(".sv"),
            native,
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sem")
        .join(file);
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp).env("LC_ALL", "C");
    if native {
        c.env("CARCILATOR_CODEGEN", "native");
    } else {
        c.arg("--interp");
    }
    let b = c
        .args([
            "--binary",
            "--timing",
            "-Wno-fatal",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        // `%p` of an aggregate: Verilator's `'h` layout (the LRM run prints decimal, tests/lrm/c21/pattern.sv)
        .args(file.starts_with("pattern_").then_some("--verilator-compat"))
        .arg(&sv)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&b.stderr).into_owned();
    assert!(b.status.success(), "build: {text}");
    assert!(
        !text.contains("using the hybrid"),
        "native codegen fell back: {text}"
    );
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

fn check(file: &str) {
    let out = run(file, false);
    assert!(
        out.contains("PASS") && !out.contains("FAIL"),
        "interp: {out}"
    );
    if std::env::var_os("CARC_TEST_NATIVE").is_some() {
        let out = run(file, true);
        assert!(
            out.contains("PASS") && !out.contains("FAIL"),
            "native: {out}"
        );
    }
}

#[test]
fn always_comb_runs_after_the_assigns_feeding_it() {
    check("late_comb.sv");
}

#[test]
fn out_of_range_middle_dimension_read_selects_element_zero() {
    check("mda_oob.sv");
}

#[test]
fn plusargs_calls_return_int() {
    check("plusargs_int.sv");
}

#[test]
fn unsized_unknown_literal_extends_with_its_top_bit() {
    check("unsized_xz_ext.sv");
}

#[test]
fn real_to_integer_wraps_instead_of_saturating() {
    check("real_to_wide.sv");
}

#[test]
fn nested_pattern_default_reaches_the_scalars() {
    check("pattern_default_nested.sv");
}

#[test]
fn tri_port_pull_reaches_the_connected_net() {
    check("tri_port_pull.sv");
}

#[test]
fn procedural_assign_deassign_of_a_concatenation() {
    check("assign_deassign_concat.sv");
}

#[test]
fn event_control_through_a_null_class_handle_waits() {
    // Native: "named event control" is unsupported by the generator (hybrid fallback).
    let out = run("class_event_null_handle.sv", false);
    assert!(
        out.contains("PASS") && !out.contains("FAIL"),
        "interp: {out}"
    );
}

#[test]
fn class_method_static_local_is_shared() {
    check("class_static_local.sv");
}

#[test]
fn pattern_format_prints_aggregates() {
    check("pattern_aggregates.sv");
}

#[test]
fn join_any_parent_runs_before_sibling_branches() {
    // Native: `fork` is unsupported by the generator (hybrid fallback).
    let out = run("join_any_disable.sv", false);
    assert!(
        out.contains("PASS") && !out.contains("FAIL"),
        "interp: {out}"
    );
}

#[test]
fn comb_array_elems_stay_sensitive() {
    check("comb_array_elems.sv");
}

#[test]
fn string_element_select_reads_a_byte() {
    check("string_index.sv");
}

#[test]
fn wait_over_class_properties_inside_a_method() {
    check("class_wait_prop.sv");
}

#[test]
fn class_specialization_named_only_in_a_method_body() {
    check("class_spec_in_body.sv");
}

#[test]
fn foreach_over_a_string_and_string_element_assignment() {
    check("string_foreach_putc.sv");
}

#[test]
fn per_object_rng_srandom_get_and_set_randstate() {
    check("class_randstate.sv");
}

#[test]
fn process_srandom_get_and_set_randstate_replay_urandom() {
    check("process_randstate.sv");
}

#[test]
fn sort_and_rsort_with_a_key_expression() {
    check("sort_with.sv");
}

#[test]
fn inside_over_string_values() {
    check("string_inside.sv");
}

#[test]
fn unique_and_unique_index_with_a_key_expression() {
    check("unique_with.sv");
}

#[test]
fn coverage_database_routines_report_no_coverage() {
    check("coverage_routines.sv");
}

#[test]
fn extern_constructor_is_the_class_constructor() {
    check("class_extern_ctor.sv");
}

#[test]
fn constrained_randomization() {
    check("rand_solver.sv");
}

#[test]
fn random_stability_of_objects() {
    check("rand_stability.sv");
}

#[test]
fn dynamic_streaming_operators() {
    check("stream_dynamic.sv");
}

#[test]
fn randomization_of_dynamic_arrays_and_queues() {
    check("rand_dynarray.sv");
}

#[test]
fn class_constructs_uvm_needs() {
    check("class_uvm_fixes.sv");
}

#[test]
fn covergroup_handle_and_wide_arguments_are_read_at_sample_time() {
    check("covergroup_handle_arg.sv");
}

#[test]
fn procedural_assign_overrides_procedural_writes_until_deassign() {
    check("assign_overrides_proc.sv");
}

#[test]
fn clocking_input_sample_precedes_users_of_the_same_event() {
    check("clocking_sample_order.sv");
}

#[test]
fn associative_array_literal_default_is_read_for_missing_keys() {
    check("assoc_default_literal.sv");
}

#[test]
fn rand_join_ratio_prioritises_short_or_long_sequences() {
    check("rand_join_ratio.sv");
}

#[test]
fn cross_retain_auto_bins_option_removes_automatic_bins() {
    check("cross_retain_auto_bins.sv");
}
