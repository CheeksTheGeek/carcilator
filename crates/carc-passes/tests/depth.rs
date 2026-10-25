// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_options::options::Options;
use carc_passes::Ctx;
use carc_passes::v3_depth::depth_all;

fn ctx_limit4() -> Ctx {
    let mut ctx = Ctx::for_test();
    ctx.opts =
        Options::parse(&["--comp-limit-parens".to_string(), "4".to_string()]).expect("options");
    ctx
}

macro_rules! depth_test {
    ($name:ident, $design:expr, $ctx:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("depth", $design, false, $ctx, depth_all) {
                panic!("{e}");
            }
        }
    };
}

depth_test!(depth_wide, "wide", Ctx::for_test());
depth_test!(depth_cond, "cond", Ctx::for_test());
depth_test!(depth_deep, "deep", Ctx::for_test());
depth_test!(depth_many, "many", Ctx::for_test());
depth_test!(depth_deep_limit4, "deepp", ctx_limit4());

#[test]
fn depth_strict_report() {
    let mut total = 0;
    for d in ["wide", "cond", "deep", "many"] {
        let n = common::strict_count("depth", d, Ctx::for_test(), depth_all);
        eprintln!("strict diffs depth/{d}: {n}");
        total += n;
    }
    let n = common::strict_count("depth", "deepp", ctx_limit4(), depth_all);
    eprintln!("strict diffs depth/deepp: {n}");
    eprintln!("strict diffs depth total: {}", total + n);
}
