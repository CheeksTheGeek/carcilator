//! V3Inst equivalence against reference Verilator 5.053 dumps (`deadDtypes` -> `inst`).
//! The pass is not option-gated. `pinReconnectSimple` calls `V3Const::constifyEdit` on the
//! pin expression only when it has to build a temporary.
mod common;

use carc_passes::v3_inst::inst_all;

macro_rules! case {
    ($name:ident, $dir:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("inst", $dir, |_| {}, |ast, root, ctx| inst_all(ast, root, ctx));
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
