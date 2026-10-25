// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Split port against reference Verilator dumps: run
//! `V3Reorder::reorderAll` on the `deadAllScoped` dump and diff with the `reorder` dump.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, v3_reorder};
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
    let after = stage(&dir, "reorder", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        v3_reorder::reorder_all(ast, root, ctx)
    })
}

fn ok(fix: &str) {
    if let Err(e) = run(fix, false) {
        panic!("{e}");
    }
}

/// The input and output dumps differ, so the equivalence test cannot pass vacuously.
fn assert_dumps_differ(fix: &str) {
    let after = stage(fixture(fix), "reorder", 0);
    let before = prev_stage(&after);
    let body = |p: &Path| {
        // statement order only: drop the header line (it holds the node-id range)
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .skip(1)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_ne!(
        body(&before),
        body(&after),
        "{fix}: reference did not reorder"
    );
}

/// `b <= a; c <= b` inside an `if` swaps (no shadow for b), likewise the else chain.
#[test]
fn reorder_nba_chain_in_if() {
    assert_dumps_differ("reorder");
    ok("reorder");
}

/// A pair already in good order stays; impure statements stay ordered among themselves.
#[test]
fn reorder_leave_alone_and_impure() {
    assert_dumps_differ("reorder2");
    ok("reorder2");
}

/// Strict diffs (userN, pointer identity, ...); reports how many differ.
#[test]
fn reorder_strict_report() {
    let mut bad = Vec::new();
    let mut total = 0;
    for fx in ["reorder", "reorder2"] {
        total += 1;
        if let Err(m) = run(fx, true) {
            bad.push(format!("{fx}: {m}"));
        }
    }
    eprintln!("strict: {} of {} differ", bad.len(), total);
    assert!(bad.is_empty(), "strict diffs:\n{}", bad.join("\n"));
}
