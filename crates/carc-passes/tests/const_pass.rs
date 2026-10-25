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
    check_pass(
        &before,
        &after,
        &opts,
        &mut ctx,
        |ast, root, ctx| match entry {
            Entry::Live => v3_const::constify_all_live(ast, root, ctx),
            Entry::Lint => v3_const::constify_all_lint(ast, root, ctx),
            Entry::All => v3_const::constify_all(ast, root, ctx),
            Entry::Cpp => v3_const::constify_cpp(ast, root, ctx),
        },
    )
}

fn entry_of(n: usize) -> Entry {
    match n {
        0 => Entry::Live,
        1 => Entry::Lint,
        _ => Entry::All,
    }
}

/// Number of `<kind>` stage dumps in a fixture.
fn count_stages(fix: &str, kind: &str) -> usize {
    let suffix = format!("_{kind}.tree");
    std::fs::read_dir(fixture(fix))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(&suffix))
        .count()
}

/// Run every `const` and `const_cpp` occurrence of a fixture; collect failures.
fn run_all(fix: &str, strict: bool) -> Vec<String> {
    let mut fails = Vec::new();
    for n in 0..count_stages(fix, "const") {
        if let Err(e) = run(fix, entry_of(n), n, strict) {
            fails.push(format!("{fix} const #{n}: {e}"));
        }
    }
    for n in 0..count_stages(fix, "const_cpp") {
        if let Err(e) = run(fix, Entry::Cpp, n, strict) {
            fails.push(format!("{fix} const_cpp #{n}: {e}"));
        }
    }
    fails
}

macro_rules! fixture_tests {
    ($($name:ident => $fix:literal),* $(,)?) => {$(
        #[test]
        fn $name() {
            let fails = run_all($fix, false);
            assert!(fails.is_empty(), "{}", fails.join("\n"));
        }
    )*};
}

fixture_tests! {
    arith_const_stages => "arith",
    width_const_stages => "width",
    width_o0_const_stages => "width_O0",
    bitop_const_stages => "bitop",
    bitop_o0_const_stages => "bitop_O0",
    ctrl_const_stages => "ctrl",
    ctrl_o0_const_stages => "ctrl_O0",
    concat_const_stages => "concat",
    params_const_stages => "params",
    ops_const_stages => "ops",
    ops_o0_const_stages => "ops_O0",
}

macro_rules! strict_tests {
    ($($name:ident => $fix:literal $(, $ign:literal)?),* $(,)?) => {$(
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            let fails = run_all($fix, true);
            assert!(fails.is_empty(), "{}", fails.join("\n"));
        }
    )*};
}

strict_tests! {
    arith_const_stages_strict => "arith",
    width_const_stages_strict => "width",
    width_o0_const_stages_strict => "width_O0",
    bitop_const_stages_strict => "bitop",
    bitop_o0_const_stages_strict => "bitop_O0",
    ctrl_const_stages_strict => "ctrl",
    ctrl_o0_const_stages_strict => "ctrl_O0",
    concat_const_stages_strict => "concat",
    ops_const_stages_strict => "ops",
    ops_o0_const_stages_strict => "ops_O0",
    params_const_stages_strict => "params", "carc-ast loader/dumper: BASICDTYPE integer2state prints as kwd=integer (not V3Const; 3 stages)",
}
