//! V3Begin equivalence against reference Verilator 5.053 dumps (the stage before `begin` ->
//! `begin`). The pass is not option-gated.
mod common;

use carc_passes::v3_begin::debegin_all;

macro_rules! case {
    ($name:ident, $dir:literal) => {
        #[test]
        fn $name() {
            common::equiv(
                "begin",
                $dir,
                |_| {},
                |ast, root, ctx| debegin_all(ast, root, ctx),
            );
        }
    };
}

case!(widths, "widths-def");
case!(gen_blocks, "gen_blocks-def");
case!(iface, "iface-def");
case!(case_stmts, "case-def");
case!(slice, "slice-def");
case!(unknown, "unknown-def");
case!(begin_blocks, "begin_blocks-def");
