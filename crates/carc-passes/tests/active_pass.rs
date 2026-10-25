// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Active port against reference Verilator dumps: run
//! `V3Active::splitAll` on the `const` dump and diff with the `active` dump.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, v3_active};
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
    let after = stage(&dir, "active", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        v3_active::active_all(ast, root, ctx)
    })
}

fn ok(fix: &str) {
    if let Err(e) = run(fix, false) {
        panic!("{e}");
    }
}

/// The input and output dumps differ, so the equivalence test cannot pass vacuously.
fn assert_dumps_differ(fix: &str) {
    let after = stage(fixture(fix), "active", 0);
    let before = prev_stage(&after);
    let count = |p: &Path| {
        std::fs::read_to_string(p)
            .unwrap()
            .matches("ACTIVE ")
            .count()
    };
    assert_eq!(count(&before), 0);
    assert!(count(&after) > 0, "{fix}: reference created no actives");
}

/// Clocked/comb/latch/initial/final processes land in the right actives; equal sensitivity
/// lists share one active; `<=` in a combinational process becomes `=`.
#[test]
fn active_sorts_processes() {
    assert_dumps_differ("active");
    ok("active");
}

/// Change-only sensitivity lists (comb vs clocked), unique-if latch rules, `<=` in `final`.
#[test]
fn active_change_lists_and_unique_if() {
    assert_dumps_differ("active2");
    ok("active2");
}

/// Latch rules and `FINALDLY`, with Verilator's text. `unique if` without else and the nested
/// full branches must not warn; `unique0 if` must.
#[test]
fn active_latch_and_finaldly() {
    let dir = fixture("active2");
    let after = stage(&dir, "active", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    check_pass(
        &before,
        &after,
        &DiffOptions::default(),
        &mut ctx,
        v3_active::active_all,
    )
    .unwrap();
    let out = ctx.diag.take_output();
    assert!(out.contains("Latch inferred for signal 'u'"), "{out}");
    assert!(
        out.contains("Non-blocking assignment '<=' in final block"),
        "{out}"
    );
    for quiet in ['x', 'y', 'z', 'v', 'p'] {
        assert!(
            !out.contains(&format!("Latch inferred for signal '{quiet}'")),
            "{out}"
        );
    }
}

/// The three warnings of the fixture, in reference order, with Verilator's text.
#[test]
fn active_warnings() {
    let dir = fixture("active");
    let after = stage(&dir, "active", 0);
    let before = prev_stage(&after);
    let mut ctx = Ctx::for_test();
    check_pass(
        &before,
        &after,
        &DiffOptions::default(),
        &mut ctx,
        v3_active::active_all,
    )
    .unwrap();
    let out = ctx.diag.take_output();
    for want in [
        "Latch inferred for signal 'c1' (not all control paths of combinational always assign a value)",
        "No latches detected in always_latch block",
        "Non-blocking assignment '<=' in combinational logic process",
        "... This will be executed as a blocking assignment '='!",
        "... Suggest use of always_latch for intentional latches",
    ] {
        assert!(out.contains(want), "missing {want:?} in:\n{out}");
    }
    assert!(!out.contains("signal 'l1'"), "{out}");
    assert_eq!(ctx.diag.warn_count(), 3, "{out}");
}

/// Strict diffs (userN, pointer identity, ...); reports how many differ.
#[test]
fn active_strict_report() {
    let mut bad = Vec::new();
    let mut total = 0;
    for fx in ["active", "active2"] {
        total += 1;
        if let Err(m) = run(fx, true) {
            bad.push(format!("{fx}: {m}"));
        }
    }
    eprintln!("strict: {} of {} differ", bad.len(), total);
    assert!(bad.is_empty(), "strict diffs:\n{}", bad.join("\n"));
}
