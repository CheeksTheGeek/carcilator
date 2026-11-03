// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v8-4state: four-state defaults and cost. Each test builds a small design in the
//! interpreter (`--interp`) and in pure native generated code (`CARCILATOR_CODEGEN=native-only`),
//! and the stdout (minus `- ` report lines) must equal the expectation in both.
use std::process::Command;

static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Build `tests/sv/v8_4state/<file>` with `flags` and run it; the stdout without report lines.
fn run(file: &str, native: bool, flags: &[&str]) -> String {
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
    c.current_dir(&tmp).env("LC_ALL", "C");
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
    out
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
