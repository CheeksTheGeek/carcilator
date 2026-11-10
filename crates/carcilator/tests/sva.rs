// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Concurrent assertions (lane v3-sva): sequences, properties and named declarations checked
//! against behavioural models in the design itself. Every `tests/sva/*.sv` prints `PASS` when the
//! assertion counters equal the model's and `FAIL ...` otherwise. Each runs on the interpreter
//! oracle; with `CARC_TEST_NATIVE=1` it also runs on the native generator (slow: it builds the
//! generated crates), which must not fall back to the hybrid.
use std::process::Command;

fn run(file: &str, native: bool) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-sva-{}-{}-{}",
            file.trim_end_matches(".sv"),
            native,
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sva")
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
            "--two-state",
            "--timing",
            "-Wno-fatal",
            // `cover` directives run their action blocks only with this (V3Assert.cpp:777).
            "--coverage-user",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
        ])
        .arg(&sv)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&b.stderr).into_owned();
    assert!(b.status.success(), "build: {text}");
    assert!(
        !text.contains("using the hybrid"),
        "native codegen fell back: {text}"
    );
    // Run inside the temp dir: the model writes `coverage.dat` into its working directory.
    let r = Command::new(tmp.join("obj/Vt"))
        .current_dir(&tmp)
        .output()
        .unwrap();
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
fn delay_ranges_and_repetition_match_the_attempt_model() {
    check("range_model.sv");
}

#[test]
fn property_operators_match_their_models() {
    check("props_model.sv");
}

#[test]
fn sequence_operators_count_every_match_like_the_model() {
    check("composite_model.sv");
}

#[test]
fn named_declarations_arguments_default_clocking_and_event_iff() {
    check("named_model.sv");
}

#[test]
fn long_delays_and_runs_match_the_attempt_model() {
    check("long_model.sv");
}

#[test]
fn sequence_events_resume_waiters_once_per_matching_tick() {
    check("seq_event_model.sv");
}

#[test]
fn sequence_local_variables_read_the_value_assigned_k_ticks_ago() {
    check("local_var_model.sv");
}

#[test]
fn global_clocking_sampled_value_functions_match_the_history_model() {
    check("gclk_model.sv");
}

#[test]
fn enum_cast_assigns_members_only() {
    check("enum_cast_model.sv");
}

#[test]
fn every_attempt_is_reported_and_actions_run_in_the_reactive_region() {
    check("attempts_model.sv");
}

#[test]
fn clocking_skews_selects_and_cycle_delays() {
    check("clocking_model.sv");
}

#[test]
fn checkers_flatten_into_their_scope_with_outputs_contexts_and_free_variables() {
    check("checker_model.sv");
}

#[test]
fn global_clock_is_bound_to_the_nearest_enclosing_global_clocking_per_instance() {
    check("gclk_hier_model.sv");
}
