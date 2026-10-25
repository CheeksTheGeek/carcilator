// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tests for `xtask tree-diff`. Fixtures are real `--dump-tree` output of the
//! reference Verilator (see `docs/reference-dumps.md`): the `.ids.tree` files
//! were made with `--dump-tree-addrids`, the `.hex.tree` files without it, so
//! the pairs describe the same design but differ in every address.

use std::path::PathBuf;
use xtask::treediff::{Options, diff_texts, parse_tree};

fn fixture(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn treediff_ignores_addresses() {
    for design in ["counter", "hier"] {
        let ids = fixture(&format!("{design}_widthcommit.ids.tree"));
        let hex = fixture(&format!("{design}_widthcommit.hex.tree"));
        assert!(ids != hex);
        let r = diff_texts(&ids, &hex, &Options::default()).unwrap();
        assert_eq!(r.total, 0, "{design}: {:?}", r.shown);
        let strict = Options {
            strict: true,
            ..Options::default()
        };
        let r = diff_texts(&ids, &hex, &strict).unwrap();
        assert_eq!(r.total, 0, "{design} strict: {:?}", r.shown);
    }
}

#[test]
fn parses_expected_shape() {
    let t = parse_tree(&fixture("counter_widthcommit.ids.tree")).unwrap();
    assert_eq!(t.kind(t.root()), "NETLIST");
    let module = t.children(t.root())[0];
    assert_eq!(t.kind(module.1), "MODULE");
    assert_eq!(t.name(module.1), "counter");
    // `VAR clk` is the first child on op1 of the module.
    let var = t.children(module.1)[0];
    assert_eq!((var.0, t.kind(var.1), t.name(var.1)), (1, "VAR", "clk"));
    assert_eq!(t.dtype_summary(var.1), Some("(G/w1)"));
}

#[test]
fn detects_width_change() {
    let a = fixture("counter_widthcommit.ids.tree");
    // Widen one expression: `ADD ... (G/w4)` becomes w5.
    let b = a.replacen(
        "ADD (OP) {e9ay} @dt=(MN)@(G/w4)",
        "ADD (OP) {e9ay} @dt=(MN)@(G/w5)",
        1,
    );
    assert!(a != b);
    let r = diff_texts(&a, &b, &Options::default()).unwrap();
    assert_eq!(r.total, 1, "{:?}", r.shown);
    let d = &r.shown[0];
    assert!(d.path.contains("ADD"), "path {}", d.path);
    assert!(d.message.contains("(G/w4)") && d.message.contains("(G/w5)"));
}

#[test]
fn detects_kind_and_shape_change() {
    let a = fixture("counter_widthcommit.ids.tree");
    let b = a.replacen("ADD (RO)", "SUB (RO)", 1);
    let r = diff_texts(&a, &b, &Options::default()).unwrap();
    assert_eq!(r.total, 1, "{:?}", r.shown);
    assert!(r.shown[0].message.contains("kind"));

    // Drop a whole child line: the parent reports a structure difference.
    let drop = "    1:1:2:2:3:1:2: VARREF (BQ) {e6ax}";
    let lines: Vec<&str> = a.lines().filter(|l| !l.starts_with(drop)).collect();
    assert_eq!(lines.len() + 1, a.lines().count());
    let c = lines.join("\n");
    let r = diff_texts(&a, &c, &Options::default()).unwrap();
    assert_eq!(r.total, 1, "{:?}", r.shown);
    assert!(r.shown[0].message.contains("children"));
}

#[test]
fn temp_names_are_normalised() {
    let a = "h\n     NETLIST (B) {a0aa}  $root\n    1: VAR (C) {a1aa} @dt=(D)@(w1)  __Vtemp_17  VAR\n    3: BASICDTYPE (D) {a1aa} @dt=this@(w1)  logic kwd=logic\n";
    let b = a.replace("__Vtemp_17", "__Vtemp_9");
    assert_eq!(
        diff_texts(a, &b, &Options::default()).unwrap().total,
        0,
        "temp names differ only by number"
    );
    let c = a.replace("__Vtemp_17", "realname");
    assert_eq!(diff_texts(a, &c, &Options::default()).unwrap().total, 1);
}

#[test]
fn max_diffs_caps_output_not_count() {
    let a = fixture("hier_widthcommit.ids.tree");
    let b = a.replace("(G/w4)", "(G/w6)");
    let opts = Options {
        max_diffs: 2,
        ..Options::default()
    };
    let r = diff_texts(&a, &b, &opts).unwrap();
    assert!(r.total > 2);
    assert_eq!(r.shown.len(), 2);
}

#[test]
fn identical_files_via_cli_exit_zero() {
    let bin = env!("CARGO_BIN_EXE_xtask");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let ids = dir.join("hier_widthcommit.ids.tree");
    let hex = dir.join("hier_widthcommit.hex.tree");
    let ok = std::process::Command::new(bin)
        .arg("tree-diff")
        .arg(&ids)
        .arg(&hex)
        .status()
        .unwrap();
    assert!(ok.success());
    let other = dir.join("counter_widthcommit.ids.tree");
    let bad = std::process::Command::new(bin)
        .arg("tree-diff")
        .arg(&ids)
        .arg(&other)
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stdout).contains("differ"));
}

#[test]
fn output_dir_paths_are_normalised() {
    let a = "h\n     NETLIST (B) {a0aa}  $root\n    2: CFILE (C) {a0aa}  /tmp/one/Vtop.cpp\n";
    let b = a.replace("/tmp/one/", "/dev/shm/two/");
    assert_eq!(diff_texts(a, &b, &Options::default()).unwrap().total, 0);
}
