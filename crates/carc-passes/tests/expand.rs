// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Expand equivalence tests: stage 084_premit -> 085_expand.
//!
//! `*_nce` fixtures were produced with `-fno-const-eager`, so the whole-CFunc constify at the end
//! of `visit(AstCFunc*)` is not part of the reference. The remaining inner
//! `V3Const::constifyEditCpp` calls (newWordGrabShift, tryFold, expandLhs `orp`, shift amounts)
//! are the identity placeholder until lane p4-const lands, so some folds of the reference are
//! missing from our output. Two kinds of test result:
//!
//! * `expand_<d>[_nce]`: every difference must lie inside the V3Const-sensitive trigger
//!   functions (`_eval_stl`, `_eval_ico`, `_eval_triggers_vec__*`, which every design has: they
//!   assign a constant bit of the trigger vector, and the reference folds `(x << 0) & mask`).
//!   All user logic must be bit-identical to the reference. Any difference elsewhere fails.
//! * `expand_<d>[_nce]_exact` for `wide` and `funcopt`: strict full-tree equality, ignored
//!   because the reference additionally folds constants inside user functions.
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_expand::expand_all;

fn ctx_with(args: &[&str]) -> Ctx {
    let mut ctx = Ctx::for_test();
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    ctx.opts = carc_options::options::Options::parse(&v).expect("options");
    ctx
}

/// Functions whose Expand output depends on a V3Const fold of the reference.
const CONST_SENSITIVE: [&str; 3] = [
    "CFUNC _eval_stl[",
    "CFUNC _eval_ico[",
    "CFUNC _eval_triggers_vec__",
];

fn run_filtered(design: &str, args: &[&str]) {
    let Err(e) = common::run("expand", design, false, ctx_with(args), expand_all) else {
        return;
    };
    let bad: Vec<&str> = e
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty() && !CONST_SENSITIVE.iter().any(|c| l.contains(c)))
        .collect();
    assert!(
        bad.is_empty(),
        "differences outside V3Const-sensitive functions:\n{}",
        bad.join("\n")
    );
}

macro_rules! expand_test {
    ($name:ident, $design:expr, $args:expr) => {
        #[test]
        fn $name() {
            run_filtered($design, $args);
        }
    };
}
macro_rules! expand_exact {
    ($name:ident, $design:expr, $args:expr) => {
        #[test]
        #[ignore = "needs V3Const"]
        fn $name() {
            if let Err(e) = common::run("expand", $design, false, ctx_with($args), expand_all) {
                panic!("{e}");
            }
        }
    };
}
expand_test!(expand_narrow, "narrow", &[]);
expand_test!(expand_narrow_nce, "narrow_nce", &["-fno-const-eager"]);
expand_test!(expand_cond, "cond", &[]);
expand_test!(expand_cond_nce, "cond_nce", &["-fno-const-eager"]);
expand_test!(expand_loop, "loop", &[]);
expand_test!(expand_loop_nce, "loop_nce", &["-fno-const-eager"]);
expand_test!(expand_deep, "deep", &[]);
expand_test!(expand_deep_nce, "deep_nce", &["-fno-const-eager"]);
expand_test!(expand_many, "many", &[]);
expand_test!(expand_many_nce, "many_nce", &["-fno-const-eager"]);
expand_test!(expand_unlike, "unlike", &[]);
expand_test!(expand_unlike_nce, "unlike_nce", &["-fno-const-eager"]);
expand_test!(expand_reloop, "reloop", &[]);
expand_test!(expand_reloop_nce, "reloop_nce", &["-fno-const-eager"]);
expand_test!(expand_descope, "descope", &[]);
expand_test!(expand_descope_nce, "descope_nce", &["-fno-const-eager"]);
expand_test!(expand_premit, "premit", &[]);
expand_test!(expand_premit_nce, "premit_nce", &["-fno-const-eager"]);
expand_test!(expand_expand, "expand", &[]);
expand_test!(expand_expand_nce, "expand_nce", &["-fno-const-eager"]);
expand_exact!(expand_wide_exact, "wide", &[]);
expand_exact!(expand_wide_nce_exact, "wide_nce", &["-fno-const-eager"]);
expand_exact!(expand_funcopt_exact, "funcopt", &[]);
expand_exact!(
    expand_funcopt_nce_exact,
    "funcopt_nce",
    &["-fno-const-eager"]
);

const DESIGNS: [&str; 24] = [
    "narrow",
    "narrow_nce",
    "cond",
    "cond_nce",
    "loop",
    "loop_nce",
    "deep",
    "deep_nce",
    "many",
    "many_nce",
    "unlike",
    "unlike_nce",
    "reloop",
    "reloop_nce",
    "descope",
    "descope_nce",
    "premit",
    "premit_nce",
    "expand",
    "expand_nce",
    "wide",
    "wide_nce",
    "funcopt",
    "funcopt_nce",
];

#[test]
fn expand_strict_report() {
    let mut total = 0;
    for d in DESIGNS {
        let args: &[&str] = if d.ends_with("_nce") {
            &["-fno-const-eager"]
        } else {
            &[]
        };
        let n = common::strict_count("expand", d, ctx_with(args), expand_all);
        eprintln!("strict diffs expand/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs expand total: {total}");
}
