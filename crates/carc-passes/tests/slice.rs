//! V3Slice equivalence against reference Verilator 5.053 dumps (`unroll` -> `slice`).
mod common;

use carc_passes::v3_slice::slice_all;

macro_rules! slice {
    ($name:ident, $dir:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("slice", $dir, |_| {}, slice_all);
        }
    };
}

slice!(slice_plain, "slice-def");
slice!(slice_plain_o0, "slice-O0");
slice!(slice_ops, "slice_ops-def");
slice!(slice_ops_o0, "slice_ops-O0");
