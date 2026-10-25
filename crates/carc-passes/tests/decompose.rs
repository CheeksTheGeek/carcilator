// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Decompose equivalence against Verilator 5.053 dumps (`active` -> `decompose`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

fn pass(ast: &mut carc_ast::Ast, root: carc_ast::NodeId, ctx: &mut carc_passes::Ctx) {
    carc_passes::v3_decompose::decompose_all(ast, root, ctx)
}

fn run(name: &str, strict: bool, ctx: &mut carc_passes::Ctx) -> Result<(), String> {
    check("decompose", name, strict, ctx, |ast, root, ctx| {
        // Verilator.cpp:398 (`fDecompose()`)
        if !ctx.opts.lint_only
            && (ctx.opts.fopt("decompose-packed") || ctx.opts.fopt("decompose-unpacked"))
        {
            pass(ast, root, ctx)
        }
    })
}

/// Constant-index unpacked array split into per-element variables.
#[test]
fn decompose_arr() {
    run("decompose_arr", true, &mut ctx()).unwrap();
}

/// Copy between two packed structs, splitting propagated across the copy.
#[test]
fn decompose_struct() {
    run("decompose_struct", true, &mut ctx()).unwrap();
}

/// Unpacked struct array assigned in always_ff (NBAs to members of elements).
#[test]
fn decompose_ustruct() {
    run("decompose_ustruct", true, &mut ctx()).unwrap();
}

/// At -O0 the pass is skipped: the tree is unchanged.
#[test]
fn decompose_ustruct_o0() {
    run("decompose_ustruct_O0", true, &mut ctx_with(&["-O0"])).unwrap();
}

#[test]
fn strict_counts() {
    for name in [
        "decompose_arr",
        "decompose_struct",
        "decompose_ustruct",
        "decompose_mix",
    ] {
        strict_count("decompose", name, &mut ctx(), pass);
    }
}

/// Packed 2D array, unpacked array copy, variable-indexed read keeping an array whole.
#[test]
fn decompose_mix() {
    run("decompose_mix", true, &mut ctx()).unwrap();
}
