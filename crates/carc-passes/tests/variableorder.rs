// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_variableorder::order_all;

macro_rules! variableorder_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("variableorder", $design, false, Ctx::for_test(), order_all)
            {
                panic!("{e}");
            }
        }
    };
}

variableorder_test!(variableorder_wide, "wide");
variableorder_test!(variableorder_narrow, "narrow");
variableorder_test!(variableorder_cond, "cond");
variableorder_test!(variableorder_loop, "loop");
variableorder_test!(variableorder_deep, "deep");
variableorder_test!(variableorder_many, "many");
variableorder_test!(variableorder_unlike, "unlike");

#[test]
fn variableorder_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("variableorder", d, Ctx::for_test(), order_all);
        eprintln!("strict diffs variableorder/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs variableorder total: {total}");
}
