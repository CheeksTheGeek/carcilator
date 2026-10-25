// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_common::common_all;

macro_rules! common_pass_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("common", $design, false, Ctx::for_test(), common_all) {
                panic!("{e}");
            }
        }
    };
}

common_pass_test!(common_pass_wide, "wide");
common_pass_test!(common_pass_narrow, "narrow");
common_pass_test!(common_pass_cond, "cond");
common_pass_test!(common_pass_loop, "loop");
common_pass_test!(common_pass_deep, "deep");
common_pass_test!(common_pass_many, "many");
common_pass_test!(common_pass_unlike, "unlike");

#[test]
fn common_pass_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("common", d, Ctx::for_test(), common_all);
        eprintln!("strict diffs common_pass/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs common_pass total: {total}");
}
