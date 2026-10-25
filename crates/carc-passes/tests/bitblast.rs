// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3BitBlast equivalence against Verilator 5.053 dumps (`decompose` -> `bitblast`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

/// Variables of the designs marked `/* verilator split_var */` (not recoverable from dumps).
const SPLIT: &[&str] = &[
    "bitblast__DOT__x",
    "bitblast_auto__DOT__x",
    "bitblast_auto__DOT__w",
    "bitblast_auto__DOT__q",
];

fn pass(ast: &mut carc_ast::Ast, root: carc_ast::NodeId, ctx: &mut carc_passes::Ctx) {
    mark_split_var(ast, root, SPLIT);
    carc_passes::v3_bitblast::bitblast_all(ast, root, ctx)
}

fn run(name: &str, strict: bool, ctx: &mut carc_passes::Ctx) -> Result<(), String> {
    check("bitblast", name, strict, ctx, |ast, root, ctx| {
        // Verilator.cpp:401
        if ctx.opts.fopt("bitblast") {
            pass(ast, root, ctx)
        }
    })
}

#[test]
fn bitblast() {
    run("bitblast", false, &mut ctx()).unwrap();
}

/// Auto-split, whole-write expansion through a temporary and a direct constant select,
/// non-blocking fragments.
#[test]
fn bitblast_auto() {
    run("bitblast_auto", false, &mut ctx()).unwrap();
}

/// At -O0 the pass is skipped: the tree is unchanged.
#[test]
fn bitblast_o0() {
    run("bitblast_O0", true, &mut ctx_with(&["-O0"])).unwrap();
}

#[test]
fn strict_counts() {
    for name in ["bitblast", "bitblast_auto"] {
        strict_count("bitblast", name, &mut ctx(), pass);
    }
}
