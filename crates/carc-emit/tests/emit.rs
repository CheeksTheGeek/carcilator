// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! carc-emit tests: golden files for the counter design and a real build-and-run of the
//! emitted crate (from the committed final tree, so no reference Verilator is needed).

use std::path::{Path, PathBuf};
use std::process::Command;

use carc_emit::{EmitOptions, emit_crate_files, emit_crate_report};
use carc_util::FileLineTable;

fn fixture() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Vtb_990_final.tree");
    std::fs::read_to_string(p).expect("fixture tree")
}

fn opts(rt: &str) -> EmitOptions {
    EmitOptions {
        top_name: "tb".into(),
        source_file: "tb.sv".into(),
        runtime_path: rt.into(),
        ..EmitOptions::default()
    }
}

fn load() -> (carc_ast::Ast, carc_ast::NodeId, FileLineTable) {
    let mut files = FileLineTable::new();
    let (ast, nl) = carc_ast::load::load_tree(&fixture(), &mut files).expect("load tree");
    (ast, nl, files)
}

#[test]
fn counter_matches_golden() {
    let (ast, nl, files) = load();
    let em = emit_crate_files(&ast, nl, &files, &opts("RUNTIME"));
    assert!(
        em.unsupported.is_empty(),
        "unsupported: {:?}",
        em.unsupported
    );
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/counter");
    let bless = std::env::var_os("UPDATE_GOLDEN").is_some();
    for (rel, text) in &em.files {
        let p = golden.join(rel);
        if bless {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
        } else {
            let want =
                std::fs::read_to_string(&p).unwrap_or_else(|_| panic!("missing golden {rel}"));
            assert_eq!(
                &want, text,
                "golden mismatch for {rel} (UPDATE_GOLDEN=1 to bless)"
            );
        }
    }
}

#[test]
fn emission_is_deterministic() {
    let (ast, nl, files) = load();
    let a = emit_crate_files(&ast, nl, &files, &opts("RUNTIME"));
    let b = emit_crate_files(&ast, nl, &files, &opts("RUNTIME"));
    assert_eq!(a.files, b.files);
}

#[test]
fn emitted_crate_builds() {
    let (ast, nl, files) = load();
    let tmp = PathBuf::from(std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()))
        .join(format!("carc-emit-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let rt = concat!(env!("CARGO_MANIFEST_DIR"), "/../carcilator-rt");
    let unsup = emit_crate_report(&ast, nl, &files, &opts(rt), &tmp.join("crate")).unwrap();
    assert!(unsup.is_empty(), "unsupported: {unsup:?}");
    let target = tmp.join("target");
    let st = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--release"])
        .current_dir(tmp.join("crate"))
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .unwrap();
    assert!(st.success(), "emitted crate failed to build");
    let out = Command::new(target.join("release/vtb")).output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("cnt=10"), "stdout: {text}");
    assert!(text.contains("tb.sv:14: Verilog $finish"), "stdout: {text}");
    assert!(text.contains("$finish at 112ps"), "stdout: {text}");
    let _ = std::fs::remove_dir_all(&tmp);
}
