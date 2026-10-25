// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `build_netlist` against the Verilator post-`widthCommit` reference trees.
//!
//! The goldens in `tests/fixtures/*_widthcommit.tree` are Verilator's own dump after
//! `V3Width`; the comparison ignores attributes, links, locations and uniquing order
//! inside the `TYPETABLE`.

use std::fs;

use carc_ast::Ast;
use carc_front::{build_netlist, compile};
use carc_options::options::Options;
use carc_treediff::{Options as DiffOptions, diff_texts};
use carc_util::Diag;

fn fixture(rel: &str) -> String {
    format!("{}/tests/fixtures/{rel}", env!("CARGO_MANIFEST_DIR"))
}

fn build_dump(name: &str) -> String {
    let argv = vec![fixture(&format!("{name}.sv"))];
    let opts = Options::parse(&argv).unwrap_or_else(|e| panic!("option parse failed: {e}"));
    let mut diag = Diag::new_buffered();
    let design = compile(&opts, &mut diag).expect("slang compile");
    let mut ast = Ast::new();
    let root = build_netlist(&design, &mut ast, &mut diag);
    let out = diag.take_output();
    assert!(
        !out.contains("UNSUPPORTED"),
        "unexpected unsupported construct:\n{out}"
    );
    ast.dump_tree_file(root, &diag.files)
}

fn check(name: &str) {
    let golden = fs::read_to_string(fixture(&format!("{name}_widthcommit.tree"))).unwrap();
    let mine = build_dump(name);
    let opts = DiffOptions {
        skip_typetable: true,
        ..Default::default()
    };
    let report = diff_texts(&golden, &mine, &opts).unwrap_or_else(|e| panic!("{e}\n{mine}"));
    if report.total != 0 {
        let shown: Vec<String> = report.shown.iter().map(|d| d.to_string()).collect();
        panic!(
            "{name}: {} differences\n{}\n--- carcilator tree ---\n{mine}",
            report.total,
            shown.join("\n")
        );
    }
}

#[test]
fn build_counter_matches_reference_tree() {
    check("counter");
}

#[test]
fn build_alu_matches_reference_tree() {
    check("alu");
}

#[test]
fn build_hier_matches_reference_tree() {
    check("hier");
}

#[test]
fn build_widths_matches_reference_tree() {
    check("widths");
}

fn build_text(name: &str) -> (String, String) {
    let argv = vec![fixture(&format!("{name}.sv"))];
    let opts = Options::parse(&argv).unwrap_or_else(|e| panic!("option parse failed: {e}"));
    let mut diag = Diag::new_buffered();
    let design = compile(&opts, &mut diag).expect("slang compile");
    let mut ast = Ast::new();
    let root = build_netlist(&design, &mut ast, &mut diag);
    let out = diag.take_output();
    (ast.dump_tree_file(root, &diag.files), out)
}

#[test]
fn build_packed_struct_packed_array_and_two_level_unpacked() {
    let (tree, out) = build_text("dtypes");
    assert!(!out.contains("UNSUPPORTED"), "{out}\n{tree}");
    assert!(tree.contains("STRUCTDTYPE"), "{tree}");
    assert!(tree.contains("MEMBERDTYPE"), "{tree}");
    assert!(tree.contains("PACKARRAYDTYPE"), "{tree}");
    assert_eq!(tree.matches("UNPACKARRAYDTYPE").count(), 2, "{tree}");
}

#[test]
fn build_reports_unsupported_and_continues() {
    let (tree, out) = build_text("unsupp");
    assert!(
        out.contains("%Error-UNSUPPORTED:") && out.contains("Unsupported in carcilator M1: "),
        "{out}"
    );
    assert!(
        tree.contains("ASSIGNW"),
        "build must continue past the error:\n{tree}"
    );
}
