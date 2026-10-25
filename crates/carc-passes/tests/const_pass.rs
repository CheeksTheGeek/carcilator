// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Const port against reference Verilator dumps.
//!
//! Each `const` stage occurrence in a fixture's `dump/` directory is one call of
//! a `V3Const::constify*` entry point (Verilator.cpp:264 Live, :282 Lint, :322
//! All; `const_cpp` is `constifyCpp`).  Dumps are taken at `-O` default unless
//! the fixture directory name says otherwise.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, VWidthMinUsage, v3_const};
use carc_passtest::{DiffOptions, check_pass, stage};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/const")
        .join(name)
        .join("dump")
}

/// The dump written immediately before `path` in pipeline order.
fn prev_stage(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap();
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "tree"))
        .collect();
    all.sort();
    let i = all.iter().position(|p| p == path).unwrap();
    all[i - 1].clone()
}

#[derive(Clone, Copy)]
enum Entry {
    Live,
    Lint,
    All,
    Cpp,
}

/// Run occurrence `n` of `const` (or of `const_cpp` for `Entry::Cpp`).
fn run(fix: &str, entry: Entry, n: usize, strict: bool) -> Result<(), String> {
    let dir = fixture(fix);
    let after = match entry {
        Entry::Cpp => stage(&dir, "const_cpp", n),
        _ => stage(&dir, "const", n),
    };
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    // v3Global state at the call site (Verilator.cpp:223/296/311/543).
    ctx.globals.assert_dtypes_resolved = true;
    ctx.globals.width_min_usage = VWidthMinUsage::MatchesWidth;
    ctx.globals.statics_lifted = n >= 2 || matches!(entry, Entry::Cpp);
    ctx.globals.const_remove_xs = n >= 2 || matches!(entry, Entry::Cpp);
    if matches!(entry, Entry::Cpp) {
        ctx.globals.width_min_usage = VWidthMinUsage::VerilogWidth;
    }
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| match entry {
        Entry::Live => v3_const::constify_all_live(ast, root, ctx),
        Entry::Lint => v3_const::constify_all_lint(ast, root, ctx),
        Entry::All => v3_const::constify_all(ast, root, ctx),
        Entry::Cpp => v3_const::constify_cpp(ast, root, ctx),
    })
}

fn entry_of(n: usize) -> Entry {
    match n {
        0 => Entry::Live,
        1 => Entry::Lint,
        _ => Entry::All,
    }
}

#[test]
fn arith_const_stages() {
    let mut fails = Vec::new();
    for n in 0..11 {
        if let Err(e) = run("arith", entry_of(n), n, false) {
            fails.push(format!("const #{n}: {e}"));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
