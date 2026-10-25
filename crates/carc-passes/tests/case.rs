//! V3Case equivalence against reference Verilator 5.053 dumps (`deadDtypesScoped` -> `case`).
//! Default optimization (case table/decoder/tree on) and `-O0` (generic if/else trees only).
mod common;

use carc_passes::Ctx;
use carc_passes::v3_case::case_all;

fn o0(ctx: &mut Ctx) {
    ctx.opts = carc_passes::Options::parse(&["-O0".to_string()]).expect("-O0");
}

macro_rules! case {
    ($name:ident, $dir:literal, $setup:expr $(, $ign:literal)?) => {
        #[test]
        $(#[ignore = $ign])?
        fn $name() {
            common::equiv("case", $dir, $setup, |ast, root, ctx| case_all(ast, root, ctx));
        }
    };
}

case!(case_def, "case-def", |_| {});
case!(case_o0, "case-O0", o0);
case!(case_tbl_def, "case_tbl-def", |_| {});
case!(case_tbl_o0, "case_tbl-O0", o0);
