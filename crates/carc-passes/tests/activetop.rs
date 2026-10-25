// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3ActiveTop equivalence against Verilator 5.053 dumps (`delayed` -> `activetop`).
#[path = "lower_common/mod.rs"]
mod common;
use common::*;

fn run(name: &str, strict: bool) -> Result<(), String> {
    check("activetop", name, strict, &mut ctx(), |ast, root, ctx| {
        carc_passes::v3_active_top::active_top_all(ast, root, ctx)
    })
}

#[test]
fn nba_basic() {
    run("nba_basic", false).unwrap();
}

#[test]
fn mixed() {
    run("mixed", false).unwrap();
}

#[test]
fn sampled() {
    run("sampled", false).unwrap();
}

#[test]
fn localize() {
    run("localize", false).unwrap();
}

#[test]
fn comb_init() {
    run("comb_init", false).unwrap();
}

#[test]
fn strict_counts() {
    for name in ["nba_basic", "mixed", "sampled", "localize", "comb_init"] {
        strict_count("activetop", name, &mut ctx(), |ast, root, ctx| {
            carc_passes::v3_active_top::active_top_all(ast, root, ctx)
        });
    }
}
