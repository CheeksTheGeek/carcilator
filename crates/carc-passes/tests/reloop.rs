// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_reloop::reloop_all;

macro_rules! reloop_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("reloop", $design, false, Ctx::for_test(), reloop_all) {
                panic!("{e}");
            }
        }
    };
}

reloop_test!(reloop_wide, "wide");
reloop_test!(reloop_narrow, "narrow");
reloop_test!(reloop_cond, "cond");
reloop_test!(reloop_loop, "loop");
reloop_test!(reloop_deep, "deep");
reloop_test!(reloop_many, "many");
reloop_test!(reloop_unlike, "unlike");
reloop_test!(reloop_reloop, "reloop");

#[test]
fn reloop_strict_report() {
    let mut total = 0;
    for d in [
        "wide", "narrow", "cond", "loop", "deep", "many", "unlike", "reloop",
    ] {
        let n = common::strict_count("reloop", d, Ctx::for_test(), reloop_all);
        eprintln!("strict diffs reloop/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs reloop total: {total}");
}
