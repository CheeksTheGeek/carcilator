// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v8-4state: four-state defaults and cost. Each test builds a small design in the
//! interpreter (`--interp`) and in pure native generated code (`CARCILATOR_CODEGEN=native-only`),
//! and the stdout (minus `- ` report lines) must equal the expectation in both.
use std::process::Command;

static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Build `tests/sv/v8_4state/<file>` with `flags` and run it; the stdout without report lines.
fn run(file: &str, native: bool, flags: &[&str]) -> String {
    run_env(file, native, flags, &[]).0
}

/// [`run`] with extra environment; also the build's stderr.
fn run_env(file: &str, native: bool, flags: &[&str], env: &[(&str, &str)]) -> (String, String) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-v8-4state-{}-{}-{}-{}",
            file.trim_end_matches(".sv"),
            native,
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sv = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv/v8_4state")
        .join(file);
    let mut c = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    c.current_dir(&tmp)
        .env("LC_ALL", "C")
        .envs(env.iter().copied());
    if native {
        c.env("CARCILATOR_CODEGEN", "native-only");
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
        .args(flags)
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
    let out: String = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    let _ = std::fs::remove_dir_all(&tmp);
    (out, text)
}

/// Interpreter and native agree with `want`.
fn check(file: &str, flags: &[&str], want: &str) {
    assert_eq!(run(file, false, flags), want, "interp {file}");
    assert_eq!(run(file, true, flags), want, "native {file}");
}

#[test]
fn side_effecting_call_with_constant_arguments_is_not_folded() {
    check("sidefx_const_call.sv", &[], "g1 5\ng1 7\ng1 10\nq=11\n");
}

const X_INITIAL_FOUR: &str = "a=x i=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx r=xxxx b=0 j=0 w=z w2=zz t1=1 arr0=xxxx\nps=xxxx us.f=xx us.g=0\nsl=x al=x dl=x\nnoret=xxxx loc=x\nblk bl=x bs=x\n";

#[test]
fn four_state_variables_start_as_x() {
    check("x_initial.sv", &["--four-state"], X_INITIAL_FOUR);
}

#[test]
fn x_initial_zero_keeps_verilators_default() {
    let zero = "a=0 i=00000000000000000000000000000000 r=0000 b=0 j=0 w=z w2=zz t1=1 arr0=0000\nps=0000 us.f=00 us.g=0\nsl=0 al=0 dl=0\nnoret=xxxx loc=x\nblk bl=0 bs=0\n";
    check("x_initial.sv", &["--four-state", "--x-initial", "0"], zero);
}

#[test]
fn change_event_does_not_fire_at_time_zero_without_a_change() {
    let want = "t=1: ch=0 ps=0 ng=0 cb=0\nt=2: ch=1 ps=1 ng=0 cb=1\n";
    check("change_time0.sv", &[], want);
    check("change_time0.sv", &["--four-state"], want);
}

#[test]
fn change_event_fires_for_a_change_made_at_time_zero() {
    check(
        "change_time0_real.sv",
        &[],
        "n=1 same=0 m=1\nn=1 same=1 m=2\n",
    );
}

#[test]
fn x_initial_edge_fires_each_sensitivity_once_at_time_zero() {
    check(
        "change_time0.sv",
        &["--x-initial-edge"],
        "t=1: ch=1 ps=1 ng=1 cb=1\nt=2: ch=2 ps=2 ng=1 cb=2\n",
    );
}

/// The note `CARC_XFREE_WHY` makes the driver print: elided or kept (with the reason).
fn xfree_note(file: &str, native: bool, off: bool) -> (String, String) {
    let env: &[(&str, &str)] = if off {
        &[("CARC_XFREE_WHY", "1"), ("CARC_XFREE", "0")]
    } else {
        &[("CARC_XFREE_WHY", "1")]
    };
    let (out, err) = run_env(file, native, &["--four-state"], env);
    (out, err)
}

#[test]
fn x_free_design_runs_as_two_state_with_the_same_output() {
    for native in [false, true] {
        let (on, note) = xfree_note("xfree_pos.sv", native, false);
        assert!(
            note.contains("four-state elided"),
            "native={native}: {note}"
        );
        let (off, note) = xfree_note("xfree_pos.sv", native, true);
        assert!(
            !note.contains("four-state elided"),
            "native={native}: {note}"
        );
        assert_eq!(on, off, "native={native}");
        assert!(on.starts_with("a="), "{on}");
    }
}

#[test]
fn design_that_can_hold_x_keeps_its_planes() {
    for (file, why, want) in [
        ("xfree_x_read.sv", "still X", "w=xxxx\nw=0011\n"),
        ("xfree_div.sv", "division", "q=xxxx\nq=1001\nq=0100\n"),
        ("xfree_negedge.sv", "negedge", "n=2\n"),
    ] {
        for native in [false, true] {
            let (out, note) = xfree_note(file, native, false);
            assert!(
                note.contains("four-state kept") && note.contains(why),
                "{file} native={native}: {note}"
            );
            assert_eq!(out, want, "{file} native={native}");
        }
    }
}

#[test]
fn unknown_left_operand_of_logical_and_or_evaluates_the_right_operand() {
    check(
        "logic_unknown_lhs.sv",
        &["--four-state"],
        "x\n0\nr=0\nx\n1\nr=x\n1\nz\nr=x\n0\nr=0\nx\n1\nr=1\nz\n0\nr=x\n1\nr=1\n",
    );
}

#[test]
fn unknown_condition_of_conditional_operator_evaluates_both_arms() {
    check(
        "cond_unknown_arms.sv",
        &["--four-state"],
        "f1100 f1010 r=1xx0\nf0110 f0110 r=0110\nf0001 r=0001\nf1110 r=1110\n",
    );
}

#[test]
fn combinational_always_on_change_still_runs_at_time_zero() {
    // Verilator master (#8911) keeps this: V3Active makes the process combinational.
    check(
        "change_comb_time0.sv",
        &["--two-state"],
        "y=4 n=0 z=0 m=4\n",
    );
}
