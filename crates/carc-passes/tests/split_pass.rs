// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Split port against reference Verilator dumps: run
//! `V3Split::splitAll` on the `deadDtypesScoped` dump and diff with the `split` dump.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, v3_split};
use carc_passtest::{DiffOptions, check_pass, stage};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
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

fn run(fix: &str, strict: bool) -> Result<(), String> {
    let dir = fixture(fix);
    let after = stage(&dir, "split", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        v3_split::split_all(ast, root, ctx)
    })
}

fn ok(fix: &str) {
    if let Err(e) = run(fix, false) {
        panic!("{e}");
    }
}

/// The input and output dumps differ, so the equivalence test cannot pass vacuously.
fn assert_dumps_differ(fix: &str) {
    let after = stage(fixture(fix), "split", 0);
    let before = prev_stage(&after);
    let count = |p: &Path| {
        std::fs::read_to_string(p)
            .unwrap()
            .matches("ALWAYS ")
            .count()
    };
    assert!(
        count(&after) > count(&before),
        "{fix}: reference did not split"
    );
}

/// Reset tree split per variable, independent statements, `$display` kept with its group.
#[test]
fn split_reset_tree_independent_impure() {
    assert_dumps_differ("split");
    ok("split");
}

/// Blocking-write dependency, `if` on a block input and `if` on a block-written variable.
#[test]
fn split_blocking_and_free_if() {
    assert_dumps_differ("split2");
    ok("split2");
}

/// The pass reports the number of extra blocks.
#[test]
fn split_stat() {
    let dir = fixture("split");
    let after = stage(&dir, "split", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    check_pass(
        &before,
        &after,
        &DiffOptions::default(),
        &mut ctx,
        v3_split::split_all,
    )
    .unwrap();
    assert_eq!(
        ctx.diag.stats.get_stat_sum("Optimizations, Split always"),
        4.0
    );
}

/// Strict diffs (userN, pointer identity, ...); reports how many differ.
#[test]
fn split_strict_report() {
    let mut bad = Vec::new();
    let mut total = 0;
    for fx in ["split", "split2"] {
        total += 1;
        if let Err(m) = run(fx, true) {
            bad.push(format!("{fx}: {m}"));
        }
    }
    eprintln!("strict: {} of {} differ", bad.len(), total);
    assert!(bad.is_empty(), "strict diffs:\n{}", bad.join("\n"));
}
