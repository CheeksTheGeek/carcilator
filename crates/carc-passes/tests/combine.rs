// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#[path = "late_common/mod.rs"]
mod common;

use carc_ast::{Ast, NodeId, NodeKind};
use carc_passes::Ctx;
use carc_passes::late_util::op_named;
use carc_passes::v3_combine::combine_all;

/// `AstCFunc::keepIfEmpty` is not printed by the tree dump, so it is lost when the dump is
/// read back. V3Sched sets it on its (possibly empty) `_eval_*` / trigger stubs, which the
/// reference keeps; no fixture here has a function Verilator deletes as empty (CFUNC counts
/// only drop through combining), so restore the flag on every function before running.
fn combine_with_keep(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut ids = Vec::new();
    let mut m = op_named(ast, netlist, "modulesp");
    while let Some(mp) = m {
        let mut st = op_named(ast, mp, "stmtsp");
        while let Some(sp) = st {
            if ast.kind(sp) == NodeKind::CFunc {
                ids.push(sp);
            }
            st = ast.next(sp);
        }
        m = ast.next(mp);
    }
    for i in ids {
        ast.c_func_data_mut(i).keep_if_empty = true;
    }
    combine_all(ast, netlist, ctx);
}

macro_rules! combine_test {
    ($name:ident, $design:expr) => {
        #[test]
        fn $name() {
            if let Err(e) = common::run(
                "combine",
                $design,
                false,
                Ctx::for_test(),
                combine_with_keep,
            ) {
                panic!("{e}");
            }
        }
    };
}

combine_test!(combine_wide, "wide");
combine_test!(combine_narrow, "narrow");
combine_test!(combine_cond, "cond");
combine_test!(combine_loop, "loop");
combine_test!(combine_deep, "deep");
combine_test!(combine_many, "many");
combine_test!(combine_unlike, "unlike");

#[test]
fn combine_strict_report() {
    let mut total = 0;
    for d in ["wide", "narrow", "cond", "loop", "deep", "many", "unlike"] {
        let n = common::strict_count("combine", d, Ctx::for_test(), combine_with_keep);
        eprintln!("strict diffs combine/{d}: {n}");
        total += n;
    }
    eprintln!("strict diffs combine total: {total}");
}
