//! V3Unknown equivalence against reference Verilator 5.053 dumps (`lift_expr` -> `unknown`).
//! `V3Const::constifyEdit` is embedded in the Sel/ArraySel bounds guards and in `===`/`==?`; the
//! placeholder V3Const is the identity, so designs whose reference output depends on a folded
//! condition are `#[ignore = "needs V3Const"]`.
mod common;

use carc_passes::v3_unknown::unknown_all;

macro_rules! case {
    ($name:ident, $dir:literal, $xassign:literal $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv(
                "unknown",
                $dir,
                |ctx| ctx.opts.x_assign = $xassign.to_string(),
                |ast, root, ctx| unknown_all(ast, root, ctx),
            );
        }
    };
}

case!(unknown_def, "unknown-def", "fast");
case!(unknown_xu, "unknown-xu", "unique");
case!(sel_def, "unknown_sel-def", "fast");
case!(sel_xu, "unknown_sel-xu", "unique");
