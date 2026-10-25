// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Delayed equivalence against Verilator 5.053 dumps (`reorder` -> `delayed`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

const DESIGNS: [&str; 8] = [
    "nba_basic",
    "mixed",
    "sampled",
    "comb_init",
    "delayed_loop",
    "delayed_susp",
    "delayed_event",
    "delayed_whole",
];

fn run(name: &str, strict: bool) -> Result<(), String> {
    check("delayed", name, strict, &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_delayed::delayed_all(ast, root, ctx)
    })
}

#[test]
#[ignore = "needs V3Const"] // sole diff: SenTree duplicate-SenItem removal by V3Const::constifyExpensiveEdit (V3Delayed.cpp:228)
fn nba_basic() {
    run("nba_basic", false).unwrap();
}
#[test]
#[ignore = "needs V3Const"] // sole diff: SenTree duplicate-SenItem removal by V3Const::constifyExpensiveEdit (V3Delayed.cpp:228)
fn mixed() {
    run("mixed", false).unwrap();
}
#[test]
fn sampled() {
    run("sampled", false).unwrap();
}
#[test]
fn comb_init() {
    run("comb_init", false).unwrap();
}
#[test]
#[ignore = "needs V3Const"] // sole diff: SenTree duplicate-SenItem removal by V3Const::constifyExpensiveEdit (V3Delayed.cpp:228)
fn delayed_loop() {
    run("delayed_loop", false).unwrap();
}
#[test]
fn delayed_susp() {
    run("delayed_susp", false).unwrap();
}
#[test]
fn delayed_event() {
    run("delayed_event", false).unwrap();
}
#[test]
#[ignore = "needs V3Const"] // sole diff: SenTree duplicate-SenItem removal by V3Const::constifyExpensiveEdit (V3Delayed.cpp:228)
fn delayed_whole() {
    run("delayed_whole", false).unwrap();
}

#[test]
fn strict_counts() {
    for name in DESIGNS {
        strict_count("delayed", name, &mut ctx(), |ast, root, ctx| {
            carc_passes::v3_delayed::delayed_all(ast, root, ctx)
        });
    }
}
