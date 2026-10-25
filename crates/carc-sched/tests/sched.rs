// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Sched equivalence: `activetop` dump -> `sched` dump, and `sched` -> `clock`.

use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass, next_stage, stage};
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sched")
        .join(name)
        .join("dump")
}

fn run_sched(name: &str, strict: bool) -> Result<(), String> {
    let d = dir(name);
    let before = stage(&d, "activetop", 0);
    let after = stage(&d, "sched", 0);
    assert_eq!(next_stage(&before), after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        carc_sched::v3_sched::schedule(ast, root, ctx)
    })
}

macro_rules! sched_test {
    ($f:ident, $n:literal) => {
        #[test]
        #[ignore = "needs V3Graph"]
        fn $f() {
            if let Err(e) = run_sched($n, false) {
                panic!("{e}");
            }
        }
    };
}

fn run_clock(name: &str, strict: bool) -> Result<(), String> {
    let d = dir(name);
    let before = stage(&d, "sched", 0);
    let after = stage(&d, "clock", 0);
    assert_eq!(next_stage(&before), after);
    let mut ctx = Ctx::for_test();
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(&before, &after, &opts, &mut ctx, |ast, root, ctx| {
        carc_sched::v3_clock::clock_all(ast, root, ctx)
    })
}

macro_rules! clock_test {
    ($f:ident, $n:literal) => {
        #[test]
        fn $f() {
            if let Err(e) = run_clock($n, false) {
                panic!("{e}");
            }
        }
    };
}

sched_test!(sched_counter, "counter");
sched_test!(sched_ico, "ico");
sched_test!(sched_multiclk, "multiclk");
sched_test!(sched_comb_loop, "loop");
sched_test!(sched_blocknba, "blocknba");

clock_test!(clock_counter, "counter");
clock_test!(clock_ico, "ico");
clock_test!(clock_multiclk, "multiclk");
clock_test!(clock_comb_loop, "loop");
clock_test!(clock_blocknba, "blocknba");

#[test]
fn clock_strict_all() {
    let mut failed = Vec::new();
    for n in ["counter", "ico", "multiclk", "loop", "blocknba"] {
        if let Err(e) = run_clock(n, true) {
            failed.push(format!("{n}: {}", e.lines().next().unwrap_or("")));
        }
    }
    assert!(failed.is_empty(), "strict clock diffs: {failed:?}");
}
