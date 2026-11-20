// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C aggregate arguments (LRM 35.5.6, H.7.8) and interpreter open arrays: the probes of
//! `tests/lrm/c35/dpi_comp*.sv` and `dpi_open2.sv` run in the interpreter and in native generated
//! code; every `PASS` line of the golden must appear and no `FAIL` may.
use std::path::{Path, PathBuf};
use std::process::Command;

fn c35() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lrm/c35")
}

fn run(name: &str, native: bool) -> String {
    let tmp = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-dpiagg-{name}-{native}-{}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp).args([
        "--binary",
        "--four-state",
        "--prefix",
        "Vt",
        "-Mdir",
        "obj",
        "--top-module",
        "t",
    ]);
    if native {
        cmd.env("CARCILATOR_CODEGEN", "native-only");
    } else {
        cmd.arg("--interp");
    }
    let b = cmd
        .arg(c35().join(format!("{name}.sv")))
        .arg(c35().join(format!("{name}.c")))
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

fn check(name: &str) {
    let want = std::fs::read_to_string(c35().join(format!("{name}.exp"))).unwrap();
    for native in [false, true] {
        let out = run(name, native);
        assert!(!out.contains("FAIL"), "{name} native={native}:\n{out}");
        for line in want.lines() {
            assert!(
                out.lines().any(|l| l == line),
                "{name} native={native}: missing `{line}` in\n{out}"
            );
        }
    }
}

#[test]
fn unpacked_struct_and_fixed_array_arguments() {
    check("dpi_comp");
}

#[test]
fn aggregate_layout_padding_nesting_ranges_and_four_state_members() {
    check("dpi_comp2");
}

#[test]
fn open_array_arguments_in_both_engines() {
    check("dpi_open2");
}
