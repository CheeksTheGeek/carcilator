// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Localize equivalence against Verilator 5.053 dumps (`deadAllScoped` -> `localize`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

fn run(name: &str, strict: bool, ctx: &mut carc_passes::Ctx) -> Result<(), String> {
    check("localize", name, strict, ctx, |ast, root, ctx| {
        // Verilator.cpp:518
        if ctx.opts.fopt("localize") {
            carc_passes::v3_localize::localize_all(ast, root, ctx)
        }
    })
}

#[test]
fn localize() {
    run("localize", false, &mut ctx()).unwrap();
}

/// At -O0 the pass is skipped: the tree is unchanged.
#[test]
fn localize_o0() {
    run("localize_O0", true, &mut ctx_with(&["-O0"])).unwrap();
}

#[test]
fn strict_counts() {
    strict_count("localize", "localize", &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_localize::localize_all(ast, root, ctx)
    });
}
