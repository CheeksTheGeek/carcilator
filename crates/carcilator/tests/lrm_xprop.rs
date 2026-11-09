// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v8-xchain: X propagation probes (`tests/lrm/xprop/*.sv`), each self-checking (one PASS/FAIL line per LRM
//! rule) with a golden written from the LRM. Built in the interpreter and in pure native code.
use std::process::Command;

fn run(file: &str, top: &str, native: bool) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lrm/xprop");
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-xprop-{file}-{native}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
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
            "-Mdir",
            "obj",
            "--top-module",
            top,
        ])
        .arg(root.join(format!("{file}.sv")))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&b.stderr).into_owned();
    assert!(b.status.success(), "build: {text}");
    assert!(
        !text.contains("using the hybrid"),
        "native fell back: {text}"
    );
    let r = Command::new(tmp.join(format!("obj/V{top}")))
        .output()
        .unwrap();
    let all = String::from_utf8_lossy(&r.stdout).into_owned() + &String::from_utf8_lossy(&r.stderr);
    let out: String = all
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

fn check(file: &str, top: &str) {
    let want = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../tests/lrm/xprop/{file}.out")),
    )
    .unwrap();
    for native in [false, true] {
        let got = run(file, top, native);
        assert_eq!(got, want, "{file} (native={native})");
    }
}

#[test]
fn operators() {
    check("ops", "xprop_ops");
}
#[test]
fn operators_wide() {
    check("wide", "xprop_wide");
}
#[test]
fn edges_ports_defaults() {
    check("edges", "xprop_edges");
}
#[test]
fn port_default() {
    check("port_default", "xprop_port_default");
}
#[test]
fn conversions_misc() {
    check("misc", "xprop_misc");
}
#[test]
fn el2_halt_chain() {
    check("el2_chain", "xprop_el2_chain");
}
