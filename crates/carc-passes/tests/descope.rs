// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_passes::Ctx;
use carc_passes::v3_descope::descope_all;

macro_rules! descope_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run("descope", $design, false, Ctx::for_test(), descope_all) {
                panic!("{e}");
            }
        }
    };
}

descope_test!(descope_wide, "wide");
descope_test!(descope_narrow, "narrow");
descope_test!(descope_cond, "cond");
descope_test!(descope_loop, "loop");
descope_test!(descope_deep, "deep");
descope_test!(descope_many, "many");
descope_test!(descope_unlike, "unlike");
// Several scopes of one module, public functions (wrappers), non-singleton self pointers.
descope_test!(descope_public_multi, "descope");

#[test]
fn descope_strict_report() {
    let mut total = 0;
    for d in [
        "wide", "narrow", "cond", "loop", "deep", "many", "unlike", "descope",
    ] {
        let n = common::strict_count("descope", d, Ctx::for_test(), descope_all);
        eprintln!("strict diffs descope/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs descope total: {total}");
}
