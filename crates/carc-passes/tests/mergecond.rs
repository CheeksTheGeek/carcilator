// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3MergeCond equivalence tests: stage 089_deadAll -> 090_merge_cond (reference's own 089 dump as input).
//! The `merge` design exercises merging, code motion, reduced 1-bit forms, nested ifs and fences.
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_merge_cond::merge_all;

fn ctx() -> Ctx {
    Ctx::for_test()
}

macro_rules! mc_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("mergecond", $design, false, ctx(), merge_all) {
                panic!("{e}");
            }
        }
    };
}
mc_test!(mc_narrow, "narrow");
mc_test!(mc_cond, "cond");
mc_test!(mc_loop, "loop");
mc_test!(mc_deep, "deep");
mc_test!(mc_many, "many");
mc_test!(mc_unlike, "unlike");
mc_test!(mc_reloop, "reloop");
mc_test!(mc_descope, "descope");
mc_test!(mc_premit, "premit");
mc_test!(mc_expand, "expand");
mc_test!(mc_wide, "wide");
mc_test!(mc_funcopt, "funcopt");
mc_test!(mc_merge, "merge");

/// The `merge` design must actually reach the merge path (not only code motion).
#[test]
fn mc_merge_stats() {
    let r = common::run("mergecond", "merge", false, ctx(), |ast, nl, ctx| {
        merge_all(ast, nl, ctx);
        let merges = ctx
            .diag
            .stats
            .entries()
            .iter()
            .find(|s| s.name == "Optimizations, MergeCond merges")
            .map_or(0.0, |s| s.value);
        assert!(merges > 0.0, "no merges performed");
    });
    if let Err(e) = r {
        panic!("{e}");
    }
}

const DESIGNS: [&str; 13] = [
    "narrow", "cond", "loop", "deep", "many", "unlike", "reloop", "descope", "premit", "expand",
    "wide", "funcopt", "merge",
];

#[test]
fn mergecond_strict_report() {
    let mut total = 0;
    for d in DESIGNS {
        let n = common::strict_count("mergecond", d, ctx(), merge_all);
        eprintln!("strict diffs mergecond/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs mergecond total: {total}");
}
