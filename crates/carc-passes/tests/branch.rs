// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_branch::branch_all;

macro_rules! branch_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("branch", $design, false, Ctx::for_test(), branch_all) {
                panic!("{e}");
            }
        }
    };
}

branch_test!(branch_wide, "wide");
branch_test!(branch_narrow, "narrow");
branch_test!(branch_cond, "cond");
branch_test!(branch_loop, "loop");
branch_test!(branch_deep, "deep");
branch_test!(branch_many, "many");
branch_test!(branch_unlike, "unlike");

#[test]
fn branch_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("branch", d, Ctx::for_test(), branch_all);
        eprintln!("strict diffs branch/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs branch total: {total}");
}
