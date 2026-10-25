// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Table equivalence against Verilator 5.053 dumps (`life` -> `table`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

fn run(name: &str, strict: bool, ctx: &mut carc_passes::Ctx) -> Result<(), String> {
    check("table", name, strict, ctx, |ast, root, ctx| {
        // Verilator.cpp:575
        if !ctx.opts.lint_only && ctx.opts.fopt("table") {
            carc_passes::v3_table::table_all(ast, root, ctx)
        }
    })
}

#[test]
fn table_case() {
    run("table_case", false, &mut ctx()).unwrap();
}

/// At -O0 the pass is skipped: the tree is unchanged.
#[test]
fn table_case_o0() {
    run("table_case_O0", true, &mut ctx_with(&["-O0"])).unwrap();
}

#[test]
fn strict_counts() {
    strict_count("table", "table_case", &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_table::table_all(ast, root, ctx)
    });
}

/// Partially-assigned outputs and a delayed assignment.
#[test]
fn table_mix() {
    run("table_mix", false, &mut ctx()).unwrap();
}

#[test]
fn table_mix_o0() {
    run("table_mix_O0", true, &mut ctx_with(&["-O0"])).unwrap();
}

#[test]
fn strict_counts_mix() {
    strict_count("table", "table_mix", &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_table::table_all(ast, root, ctx)
    });
}
