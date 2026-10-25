//! V3Name equivalence against reference Verilator 5.053 dumps (`task` -> `name`).
mod common;

use carc_passes::v3_name::name_all;

macro_rules! name {
    ($name:ident, $dir:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("name", $dir, |_| {}, name_all);
        }
    };
}

name!(name_case, "case-def");
name!(name_case_o0, "case-O0");
name!(name_case_tbl, "case_tbl-def");
name!(name_widths, "widths-def");
name!(name_gen_blocks, "gen_blocks-def");
name!(name_iface, "iface-def");
name!(name_begin_blocks, "begin_blocks-def");
name!(name_unknown, "unknown-def");
name!(name_slice, "slice-def");
name!(name_misc, "name_misc-def");
name!(name_misc_noinline, "name_misc-noinl");
