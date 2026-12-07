// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `tables_gen.rs` is what `tools/pipe/gen_tables.py` generates from the specification text today (the extract is outside git: `PIPE71_TXT`, default
//! `/mnt/ssd/carc-models-specs/pipe/pipe71.txt`; the test fails, it does not skip, when the extract is missing).
use std::process::Command;

#[test]
fn generated_tables_are_fresh() {
    let txt = std::env::var("PIPE71_TXT").unwrap_or_else(|_| "/mnt/ssd/carc-models-specs/pipe/pipe71.txt".into());
    assert!(std::path::Path::new(&txt).exists(), "specification extract {txt} is missing");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("python3")
        .arg("-I")
        .arg(root.join("tools/pipe/gen_tables.py"))
        .arg("--check")
        .arg(&txt)
        .arg(root.join("crates/pipe71/src/tables_gen.rs"))
        .output()
        .expect("python3");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
