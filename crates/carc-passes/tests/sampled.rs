// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Sampled equivalence against Verilator 5.053 dumps (`activetop` -> `sampled`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

fn run(name: &str, strict: bool) -> Result<(), String> {
    check("sampled", name, strict, &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_sampled::sampled_all(ast, root, ctx)
    })
}

#[test]
fn sampled() {
    run("sampled", false).unwrap();
}

#[test]
fn strict_counts() {
    strict_count("sampled", "sampled", &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_sampled::sampled_all(ast, root, ctx)
    });
}
