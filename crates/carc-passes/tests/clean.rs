// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_clean::clean_all;

macro_rules! clean_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("clean", $design, false, Ctx::for_test(), clean_all) {
                panic!("{e}");
            }
        }
    };
}

clean_test!(clean_wide, "wide");
clean_test!(clean_narrow, "narrow");
clean_test!(clean_cond, "cond");
clean_test!(clean_loop, "loop");
clean_test!(clean_deep, "deep");
clean_test!(clean_many, "many");
clean_test!(clean_unlike, "unlike");
clean_test!(clean_funcopt, "funcopt");
clean_test!(clean_reloop, "reloop");
clean_test!(clean_public_multi, "descope");
// -O0 (no V3Const before/after): stage 068_deadAll -> 069_clean of the funcopt design.
clean_test!(clean_o0, "o0");

const DESIGNS: [&str; 10] = [
    "wide", "narrow", "cond", "loop", "deep", "many", "unlike", "funcopt", "reloop", "descope",
];

#[test]
fn clean_strict_report() {
    let mut total = 0;
    for d in DESIGNS {
        let n = common::strict_count("clean", d, Ctx::for_test(), clean_all);
        eprintln!("strict diffs clean/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs clean total: {total}");
}
