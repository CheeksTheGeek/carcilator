// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Equivalence tests for the V3Inline port against reference Verilator dumps: run
//! `V3Inline::inlineAll` on the `linkdot` dump and diff with the `inline` dump.

use std::path::{Path, PathBuf};

use carc_passes::{Ctx, v3_inline};
use carc_passtest::{DiffOptions, check_pass, stage};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .join("dump")
}

fn run(fix: &str, strict: bool) -> (Ctx, Result<(), String>) {
    let dir = fixture(fix);
    let before = stage(&dir, "linkdot", 0);
    let after = stage(&dir, "inline", 0);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    let r = check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        v3_inline::inline_all(ast, root, ctx)
    });
    (ctx, r)
}

/// The input and output dumps differ, so the equivalence test cannot pass vacuously.
fn assert_dumps_differ(fix: &str) {
    let dir = fixture(fix);
    let count = |p: PathBuf| {
        std::fs::read_to_string(p)
            .unwrap()
            .matches(" MODULE ")
            .count()
    };
    assert!(
        count(stage(&dir, "linkdot", 0)) > count(stage(&dir, "inline", 0)),
        "{fix}: reference did not inline"
    );
}

/// `mid` is inlined into the root (cloned for the first instance, original for the last),
/// `leaf` below it, and the `no_inline_module` pragma module is kept.
#[test]
fn inline_hierarchy_and_pragma() {
    assert_dumps_differ("inline");
    let (_, r) = run("inline", false);
    if let Err(e) = r {
        panic!("{e}");
    }
}

/// `inline_module` pragma on a module with two instances, a `public_module` module that is
/// kept, and an `inout` port of an inlined module (INOUT WIRE becomes TRIWIRE).
#[test]
fn inline_pragma_public_inout() {
    assert_dumps_differ("inline2");
    let (ctx, r) = run("inline2", false);
    if let Err(e) = r {
        panic!("{e}");
    }
    assert!(
        ctx.diag
            .stats
            .get_stat_sum("Optimizations, Inlined instances")
            >= 3.0
    );
}

/// The pass reports the number of inlined instances.
#[test]
fn inline_stat() {
    let (ctx, r) = run("inline", false);
    r.unwrap();
    assert_eq!(
        ctx.diag
            .stats
            .get_stat_sum("Optimizations, Inlined instances"),
        4.0
    );
}

/// Strict diffs (userN, pointer identity, ...); reports how many differ.
#[test]
fn inline_strict_report() {
    let mut bad = Vec::new();
    let mut total = 0;
    for fx in ["inline", "inline2"] {
        total += 1;
        if let (_, Err(m)) = run(fx, true) {
            bad.push(format!("{fx}: {m}"));
        }
    }
    eprintln!("strict: {} of {} differ", bad.len(), total);
    assert!(bad.is_empty(), "strict diffs:\n{}", bad.join("\n"));
}
