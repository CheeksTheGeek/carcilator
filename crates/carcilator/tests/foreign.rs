// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Foreign modules (`docs/design/foreign.md`): modules whose bodies are Rust types of a `--rust-dep` crate (`tests/foreign/toy`),
//! built once per instance with their parameters, name and the run's plusargs, a clocked one evaluated on its clock edge with its
//! outputs applied like NBAs, a combinational one whenever an input changes; X reaches the model; `$finish` and printing go through
//! the simulator.
use std::process::Command;

fn build(tag: &str, extra: &[&str]) -> std::path::PathBuf {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foreign");
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-foreign-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let toy = format!("toy={}", here.join("toy").display());
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env("CARC_NO_SELF_PROFILE", "1")
        .args([
            "--binary",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
            "--rust-dep",
            &toy,
        ])
        .args(extra)
        .arg(here.join("t.sv"))
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    tmp
}

fn run(dir: &std::path::Path, args: &[&str]) -> String {
    let r = Command::new("timeout")
        .arg("30")
        .arg(dir.join("obj/Vt"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    String::from_utf8_lossy(&r.stdout).into_owned()
}

#[test]
fn clocked_and_combinational_rust_models_run_like_rtl() {
    let dir = build("4s", &[]);
    let out = run(&dir, &["+CTR_START=2"]);
    let _ = std::fs::remove_dir_all(&dir);
    let want = "10 q1=x q2=x s=x\n20 q1=2 q2=2 s=4\n30 q1=3 q2=5 s=8\n40 q1=4 q2=8 s=12\n50 q1=5 q2=11 s=16\n60 q1=6 q2=14 s=20\n70 q1=7 q2=17 s=24\nthree:t.c2 reached 20 at 75\n";
    // `en` is X at the first edge (four-state): the model sees it and drives X; its `$finish` ends the run at 75
    assert!(out.starts_with(want), "{out}");
    assert!(out.contains("$finish at 75"), "{out}");
}

#[test]
fn two_state_models_see_two_state_inputs() {
    let dir = build("2s", &["--two-state"]);
    let out = run(&dir, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.starts_with("10 q1=0 q2=0 s=0\n20 q1=0 q2=0 s=0\n30 q1=1 q2=3 s=4\n"),
        "{out}"
    );
    assert!(out.contains("three:t.c2 reached 21 at 85"), "{out}");
}

#[test]
fn the_interpreter_refuses_a_foreign_module() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foreign");
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-foreign-{}-interp", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let r = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .args(["--interp", "--top-module", "t"])
        .arg(here.join("t.sv"))
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr).into_owned() + &String::from_utf8_lossy(&r.stdout);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(err.contains("runs only in a native model"), "{err}");
}

/// A foreign module's Rust code can read plusargs (here `+CTR_START`) that no SV call shows: the build-time self-profile must not
/// train such a design without `--self-profile-args` (a model that needs a plusarg stopped at once; reported by carc-models).
#[test]
fn self_profile_does_not_train_a_foreign_design_without_its_arguments() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/foreign");
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-foreign-{}-selfprof", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let toy = format!("toy={}", here.join("toy").display());
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&tmp)
        .env("CARCILATOR_CODEGEN", "native")
        .env_remove("CARC_NO_SELF_PROFILE")
        .env("CARC_SELF_PROFILE_MIN_BYTES", "1")
        .args([
            "--binary",
            "--build",
            "--prefix",
            "Vt",
            "-Mdir",
            "obj",
            "--top-module",
            "t",
            "--rust-dep",
            &toy,
        ])
        .arg(here.join("t.sv"))
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(b.status.success(), "{log}");
    assert!(
        log.contains("self-profile skipped (the testbench reads plusargs"),
        "{log}"
    );
}
