//! V3LinkLevel wrapTop equivalence against reference Verilator 5.053 dumps
//! (`widthcommit` -> `wraptop`). The pass is not option-gated.
mod common;

use carc_passes::v3_link_level::wrap_top;

macro_rules! case {
    ($name:ident, $dir:literal) => {
        #[test]
        fn $name() {
            common::equiv(
                "wraptop",
                $dir,
                |_| {},
                |ast, root, ctx| wrap_top(ast, root, ctx),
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
