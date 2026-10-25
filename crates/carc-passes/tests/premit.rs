// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_premit::premit_all;

macro_rules! premit_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("premit", $design, false, Ctx::for_test(), premit_all) {
                panic!("{e}");
            }
        }
    };
}

premit_test!(premit_wide, "wide");
premit_test!(premit_narrow, "narrow");
premit_test!(premit_cond, "cond");
premit_test!(premit_loop, "loop");
premit_test!(premit_deep, "deep");
premit_test!(premit_many, "many");
premit_test!(premit_unlike, "unlike");
premit_test!(premit_funcopt, "funcopt");
premit_test!(premit_reloop, "reloop");
premit_test!(premit_public_multi, "descope");
// -O0 (no V3Const before/after): stage 068_deadAll -> 069_premit of the funcopt design.
premit_test!(premit_o0, "o0");
premit_test!(premit_specific, "premit");

fn ctx_with(args: &[&str]) -> Ctx {
    let mut ctx = Ctx::for_test();
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    ctx.opts = carc_options::options::Options::parse(&v).expect("options");
    ctx
}

#[test]
fn premit_autoflush() {
    if let Err(e) = common::run(
        "premit",
        "autoflush",
        false,
        ctx_with(&["--autoflush"]),
        premit_all,
    ) {
        panic!("{e}");
    }
}

const DESIGNS: [&str; 12] = [
    "wide",
    "narrow",
    "cond",
    "loop",
    "deep",
    "many",
    "unlike",
    "funcopt",
    "reloop",
    "descope",
    "premit",
    "autoflush",
];

#[test]
fn premit_strict_report() {
    let mut total = 0;
    for d in DESIGNS {
        let ctx = if d == "autoflush" {
            ctx_with(&["--autoflush"])
        } else {
            Ctx::for_test()
        };
        let n = common::strict_count("premit", d, ctx, premit_all);
        eprintln!("strict diffs premit/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs premit total: {total}");
}
