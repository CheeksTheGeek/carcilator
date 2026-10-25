// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_funcopt::func_opt_all;

macro_rules! funcopt_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("funcopt", $design, false, Ctx::for_test(), func_opt_all) {
                panic!("{e}");
            }
        }
    };
}

funcopt_test!(funcopt_wide, "wide");
funcopt_test!(funcopt_narrow, "narrow");
funcopt_test!(funcopt_cond, "cond");
funcopt_test!(funcopt_loop, "loop");
funcopt_test!(funcopt_deep, "deep");
funcopt_test!(funcopt_many, "many");
funcopt_test!(funcopt_unlike, "unlike");

// Concatenation-heavy design (balance + split), then the option-gated variants.
funcopt_test!(funcopt_concat, "funcopt");

fn ctx_with(args: &[&str]) -> Ctx {
    let mut ctx = Ctx::for_test();
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    ctx.opts = carc_options::options::Options::parse(&v).expect("options");
    ctx
}

#[test]
fn funcopt_no_balance_cat() {
    let ctx = ctx_with(&["-fno-func-opt-balance-cat"]);
    if let Err(e) = common::run("funcopt", "nobal", false, ctx, func_opt_all) {
        panic!("{e}");
    }
}

#[test]
fn funcopt_no_split_cat() {
    let ctx = ctx_with(&["-fno-func-opt-split-cat"]);
    if let Err(e) = common::run("funcopt", "nosplit", false, ctx, func_opt_all) {
        panic!("{e}");
    }
}

#[test]
fn funcopt_o0() {
    let ctx = ctx_with(&["-O0"]);
    if let Err(e) = common::run("funcopt", "o0", false, ctx, func_opt_all) {
        panic!("{e}");
    }
}

#[test]
fn funcopt_strict_report() {
    let mut total = 0;
    for d in [
        "wide", "narrow", "cond", "loop", "deep", "many", "unlike", "funcopt",
    ] {
        let n = common::strict_count("funcopt", d, Ctx::for_test(), func_opt_all);
        eprintln!("strict diffs funcopt/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs funcopt total: {total}");
}
