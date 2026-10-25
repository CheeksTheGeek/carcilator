//! Scoped V3LinkDot equivalence against reference Verilator 5.053 dumps (`scope` -> second `linkdot`).
mod common;

use carc_passes::v3_link_dot_scoped::link_dot_scope;

macro_rules! linkdot {
    ($name:ident, $dir:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("linkdot_scoped", $dir, |_| {}, link_dot_scope);
        }
    };
}

linkdot!(begin_blocks, "begin_blocks-def");
linkdot!(case_plain, "case-def");
linkdot!(case_tbl, "case_tbl-def");
linkdot!(gen_blocks, "gen_blocks-def");
linkdot!(iface, "iface-def");
linkdot!(name_misc, "name_misc-def");
linkdot!(name_misc_noinl, "name_misc-noinl");
linkdot!(slice_plain, "slice-def");
linkdot!(slice_ops, "slice_ops-def");
linkdot!(unknown, "unknown-def");
linkdot!(unknown_sel, "unknown_sel-def");
linkdot!(widths, "widths-def");
