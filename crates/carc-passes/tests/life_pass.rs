// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Life port against reference Verilator dumps.
//!
//! `V3Life::lifeAll` runs twice in the reference pipeline (Verilator.cpp:319 after bitblast,
//! Verilator.cpp:608 after V3Sched/clock); each test runs it on the dump written just
//! before and diffs with the dump the reference wrote after it.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, v3_life};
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

fn run(fix: &str, n: usize, strict: bool) -> Result<(), String> {
    let dir = fixture(fix);
    let after = stage(&dir, "life", n);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        v3_life::life_all(ast, root, ctx)
    })
}

fn ok(fix: &str, n: usize) {
    if let Err(e) = run(fix, n, false) {
        panic!("{e}");
    }
}

/// Dead assign before the `if`/`else` that sets on both branches, overwritten assign,
/// constant propagation into a plain copy.
#[test]
fn life_first() {
    ok("life2", 0);
}

#[test]
fn life_second() {
    ok("life2", 1);
}

/// The propagated constant feeds `u + 1`, which the reference folds with V3Const.
#[test]
#[ignore = "needs V3Const"]
fn life_first_constprop_fold() {
    ok("life", 0);
}

#[test]
fn life_second_constprop_fold_design() {
    ok("life", 1);
}

/// Strict diffs (userN, pointer identity, ...); reports how many differ.
#[test]
fn life_strict_report() {
    let mut bad = Vec::new();
    let mut total = 0;
    for (fx, n) in [("life2", 0), ("life2", 1), ("life", 1)] {
        total += 1;
        if let Err(m) = run(fx, n, true) {
            bad.push(format!("{fx} life#{n}: {m}"));
        }
    }
    eprintln!("strict: {} of {} differ", bad.len(), total);
    assert!(bad.is_empty(), "strict diffs:\n{}", bad.join("\n"));
}
