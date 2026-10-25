// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_cast::cast_all;

macro_rules! cast_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("cast", $design, false, Ctx::for_test(), cast_all) {
                panic!("{e}");
            }
        }
    };
}

cast_test!(cast_wide, "wide");
cast_test!(cast_narrow, "narrow");
cast_test!(cast_cond, "cond");
cast_test!(cast_loop, "loop");
cast_test!(cast_deep, "deep");
cast_test!(cast_many, "many");
cast_test!(cast_unlike, "unlike");

#[test]
fn cast_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("cast", d, Ctx::for_test(), cast_all);
        eprintln!("strict diffs cast/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs cast total: {total}");
}
