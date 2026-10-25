// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Subst equivalence tests: stage 086_const_cpp -> 087_subst (reference's own 086 dump as input).
//!
//! The `premit`, `expand`, `wide` and `funcopt` designs are ignored: their wide-word expressions
//! make the reference's `simplify()` / CFunc-level constify fold the substituted trees
//! (`0 | x`, `x & 0`, `x & 32'hffffffff`, ...), which needs V3Const (identity placeholder here).
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_subst::subst_all;

fn ctx() -> Ctx {
    Ctx::for_test()
}

macro_rules! subst_ignored {
    ($name:ident, $design:expr) => {
        #[test]
        #[ignore = "needs V3Const"]
        fn $name() {
            if let Err(e) = common::run("subst", $design, false, ctx(), subst_all) {
                panic!("{e}");
            }
        }
    };
}
macro_rules! subst_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("subst", $design, false, ctx(), subst_all) {
                panic!("{e}");
            }
        }
    };
}
subst_test!(subst_narrow, "narrow");
subst_test!(subst_cond, "cond");
subst_test!(subst_loop, "loop");
subst_test!(subst_deep, "deep");
subst_test!(subst_many, "many");
subst_test!(subst_unlike, "unlike");
subst_test!(subst_reloop, "reloop");
subst_test!(subst_descope, "descope");
subst_ignored!(subst_premit, "premit");
subst_ignored!(subst_expand, "expand");
subst_ignored!(subst_wide, "wide");
subst_ignored!(subst_funcopt, "funcopt");

const DESIGNS: [&str; 12] = [
    "narrow", "cond", "loop", "deep", "many", "unlike", "reloop", "descope", "premit", "expand",
    "wide", "funcopt",
];

#[test]
fn subst_strict_report() {
    let mut total = 0;
    for d in DESIGNS {
        let n = common::strict_count("subst", d, ctx(), subst_all);
        eprintln!("strict diffs subst/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs subst total: {total}");
}
