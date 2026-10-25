//! V3Scope equivalence against reference Verilator 5.053 dumps (`const` -> `scope`).
//! The pass is not option-gated (`--vpi` only adds CellInlineScope records).
mod common;

use carc_passes::v3_scope::scope_all;

macro_rules! case {
    ($name:ident, $dir:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("scope", $dir, |_| {}, |ast, root, ctx| scope_all(ast, root, ctx));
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
