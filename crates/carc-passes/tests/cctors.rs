// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_cctors::cctors_all;

macro_rules! cctors_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("cctors", $design, false, Ctx::for_test(), cctors_all) {
                panic!("{e}");
            }
        }
    };
}

cctors_test!(cctors_wide, "wide");
cctors_test!(cctors_narrow, "narrow");
cctors_test!(cctors_cond, "cond");
cctors_test!(cctors_loop, "loop");
cctors_test!(cctors_deep, "deep");
cctors_test!(cctors_many, "many");
cctors_test!(cctors_unlike, "unlike");

#[test]
fn cctors_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("cctors", d, Ctx::for_test(), cctors_all);
        eprintln!("strict diffs cctors/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs cctors total: {total}");
}
