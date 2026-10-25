// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared helpers for the late-pass equivalence tests.
#![allow(dead_code)]

use std::path::PathBuf;

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;
use carc_passtest::{DiffOptions, check_pass};

/// `tests/fixtures/<pass>/<design>/{before,after}.tree`.
pub fn fixture(pass: &str, design: &str) -> (PathBuf, PathBuf) {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(pass)
        .join(design);
    (d.join("before.tree"), d.join("after.tree"))
}

/// Run `pass` on the fixture and diff (non-strict unless `strict`).
pub fn run(
    pass_dir: &str,
    design: &str,
    strict: bool,
    mut ctx: Ctx,
    pass: impl FnOnce(&mut Ast, NodeId, &mut Ctx),
) -> Result<(), String> {
    let (before, after) = fixture(pass_dir, design);
    let opts = DiffOptions {
        strict,
        ..DiffOptions::default()
    };
    check_pass(before, after, &opts, &mut ctx, pass)
}

/// Number of strict-mode differences (0 when strict-equivalent); informational.
pub fn strict_count(
    pass_dir: &str,
    design: &str,
    ctx: Ctx,
    pass: impl FnOnce(&mut Ast, NodeId, &mut Ctx),
) -> usize {
    match run(pass_dir, design, true, ctx, pass) {
        Ok(()) => 0,
        Err(e) => e
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(usize::MAX),
    }
}
