// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Designs the interpreter runs but the native generator once refused (lane v4-parity): native
//! output equals the interpreter's, with no fallback to the hybrid.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-parity");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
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
    carc_ir::verify(&d).expect("verifies");
    d
}

fn same(name: &str, src: &str) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    got.1
}

#[test]
fn no_top_package_and_class() {
    same(
        "no_top_pkg",
        "package foo; class bar #(type T = int); endclass endpackage\n;\nimport foo::bar;\n",
    );
}

#[test]
fn no_top_udp_only() {
    same(
        "no_top_udp",
        "primitive p(output id_2, input id_1); table 1 : 0; 0 : 1; endtable endprimitive\n",
    );
}

#[test]
fn no_top_root_variable() {
    same("no_top_var", "logic root_var;\n");
}
